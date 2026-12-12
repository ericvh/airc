"""Observe public Git heads independently of the privileged publisher."""

import os
import re
import subprocess

from runtime import coding, container, locked, mount, require, worker

URL = "https://github.com/hugoferreira/airc.git"
SHA = "[0-9a-f]{40}"


class Unavailable(RuntimeError):
    """Temporary public repository read failure."""


class Mirror:
    def __init__(self, root, *, active=None):
        self.active = active
        self.path = root / ".public.git"
        self.path.mkdir(mode=0o700, exist_ok=True)
        self.lock = root / ".fetch"
        with locked(self.lock, wait=True, active=self.active):
            if not (self.path / "HEAD").exists():
                self.git("init", "-q", "--bare")

    def git(self, *args, binary=False):
        env = dict(
            os.environ,
            GIT_TERMINAL_PROMPT="0",
            GIT_CONFIG_GLOBAL=os.devnull,
            GIT_CONFIG_NOSYSTEM="1",
        )
        result = subprocess.run(
            ["git", "-C", str(self.path), *args],
            capture_output=True,
            timeout=90,
            env=env,
            check=False,
        )
        require(result.returncode == 0, "Public Git read failed")
        return result.stdout if binary else result.stdout.decode().strip()

    def observe(self, branch="master"):
        require(re.fullmatch("[a-zA-Z0-9][a-zA-Z0-9._/-]*", branch), "Invalid branch")
        ref = "refs/heads/" + branch
        self.git("check-ref-format", ref)
        with locked(self.lock, wait=True, active=self.active):
            try:
                self.git("fetch", "-q", "--no-tags", URL, "+" + ref + ":" + ref)
            except (RuntimeError, subprocess.TimeoutExpired):
                raise Unavailable("Public Git unavailable") from None
            tip = self.git("rev-parse", ref)
            require(re.fullmatch(SHA, tip), "Invalid head")
            return tip

    def branches(self):
        with locked(self.lock, wait=True, active=self.active):
            try:
                self.git("fetch", "-q", "--prune", "--no-tags", URL, "+refs/heads/*:refs/heads/*")
            except (RuntimeError, subprocess.TimeoutExpired):
                raise Unavailable("Public Git unavailable") from None
            data = self.git(
                "for-each-ref", "--format=%(refname:strip=2) %(objectname)", "refs/heads"
            )
            return dict(line.split(" ", 1) for line in data.splitlines())

    def contains(self, tip, commit):
        require(re.fullmatch(SHA, tip) and re.fullmatch(SHA, commit), "Invalid range")
        try:
            return self.git("merge-base", tip, commit) == commit
        except RuntimeError:
            return False

    def deliver(self, s, tip):
        """Import verified objects without giving the publisher an agent-controlled checkout."""
        require(re.fullmatch(SHA, tip), "Invalid revision")
        with locked(self.lock, wait=True, active=self.active):
            ref = "refs/airc/" + tip
            self.git("update-ref", ref, tip)
            bundle = self.git("bundle", "create", "-", ref, binary=True)
        require(0 < len(bundle) < 128 * 1024**2, "Public Git bundle too large")
        container(
            s,
            "patch",
            "development",
            "--network=none",
            mount(s, "work"),
            "--memory=1g",
            data=bundle,
            timeout=100,
            command=[
                "sh",
                "-ec",
                """
            cat >"${TMPDIR:-/tmp}/sync.bundle"
            if grep -Fqx "$1" .git/shallow 2>/dev/null || ! git cat-file -e "$1^{commit}" 2>/dev/null; then
                git bundle unbundle "${TMPDIR:-/tmp}/sync.bundle" >/dev/null
            fi
            # Each bundle includes history. Bound duplicate packs while preserving
            # even the unreferenced commits waiting for the next checkout switch.
            set -- "$1" .git/objects/pack/*.pack
            if test "$#" -gt 12; then
                git -c pack.threads=1 repack -a -d --keep-unreachable -q
            fi
            git cat-file -e "$1^{commit}"
            """,
                "sync",
                tip,
            ],
        )

    def refresh(self, s, tip, *, checkpoint=None):
        """Preserve a complete local branch before moving to a newer public base."""
        if s["base"] == tip:
            return
        require(not coding(s) or self.contains(tip, s["base"]), "Remote history diverged")
        self.deliver(s, tip)
        if coding(s):
            require(
                worker(s, "git", "branch", "--show-current") == s["branch"],
                "Different local branch",
            )
            require(
                not worker(s, "git", "status", "--porcelain"),
                "Keep unfinished changes for recovery",
            )
            head = worker(s, "git", "rev-parse", "HEAD")
            if head == s["base"] or self.contains(tip, head):
                worker(s, "git", "-c", "core.hooksPath=/dev/null", "merge", "--ff-only", tip)
            else:
                worker(s, "git", "merge-base", "--is-ancestor", s["base"], head)
                ref = "codex/retained-" + head
                if not worker(s, "git", "branch", "--list", ref):
                    worker(s, "git", "branch", ref, head)
                require(worker(s, "git", "rev-parse", ref) == head, "Cannot retain original work")
                s["service"]["retained"] = ref
                if checkpoint:
                    checkpoint()
                worker(s, "git", "-c", "core.hooksPath=/dev/null", "switch", "-C", s["branch"], tip)
            require(worker(s, "git", "rev-parse", "HEAD") == tip, "Unexpected workspace base")
        s["base"] = tip
