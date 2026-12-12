"""Repository-specific GitHub transport for the supervised Docker launcher."""

import json
import os
import re
import subprocess
from pathlib import Path

from runtime import coding, container, locked, require, run, worker

PROJECT = "hugoferreira/airc"
REMOTE = f"git@github.com:{PROJECT}.git"
KEY = Path.home() / ".local/state/airc-development/.deploy/id_ed25519"
TITLE = "AiRC Docker development"
SSH = (
    "ssh -F /dev/null -i /run/airc-deploy -o IdentitiesOnly=yes -o BatchMode=yes "
    "-o StrictHostKeyChecking=yes -o ConnectTimeout=10 "
    "-o UserKnownHostsFile=/etc/ssh/airc_known_hosts -o GlobalKnownHostsFile=/dev/null"
)


def key_info(create=False):
    """Never rotate a missing half of a key pair or a locally replaced key."""
    pub = KEY.with_suffix(".pub")
    with locked(KEY.parent, wait=True):
        for path in (KEY.parent, KEY, pub):
            require(not path.is_symlink(), "Unexpected link in deploy key path")
        require(KEY.parent.stat().st_mode & 0o077 == 0, "Deploy key directory must be private")
        if create and not KEY.exists() and not pub.exists():
            run(
                "ssh-keygen",
                "-q",
                "-t",
                "ed25519",
                "-N",
                "",
                "-C",
                "airc-docker-dev-hugoferreira-airc",
                "-f",
                str(KEY),
            )
        require(KEY.is_file() and pub.is_file(), "Missing deploy key pair. Check launch.py key")
        require(
            KEY.stat().st_uid == os.getuid() and not KEY.stat().st_mode & 0o077,
            "Deploy key must be private to this user",
        )
        public = pub.read_text().strip()
        derived = run("ssh-keygen", "-y", "-P", "", "-f", str(KEY))
        require(
            public.startswith("ssh-ed25519 ") and public.split()[:2] == derived.split()[:2],
            "Mismatched deploy key pair",
        )
        return public, run("ssh-keygen", "-lf", str(pub)).split()[1]


def register(public):
    """Explicit host-only registration. Do not replace an existing grant."""
    keys = json.loads(run("gh", "api", f"repos/{PROJECT}/keys", "--paginate", "--slurp"))
    for page in keys:
        for key in page:
            if key["key"].split()[:2] == public.split()[:2]:
                require(not key["read_only"], "Deploy key is read-only on GitHub")
                return
            require(key["title"] != TITLE, "A different deploy key has this title")
    run(
        "gh",
        "repo",
        "deploy-key",
        "add",
        str(KEY.with_suffix(".pub")),
        "--repo",
        PROJECT,
        "--title",
        TITLE,
        "--allow-write",
    )


def transport(state):
    _, fingerprint = key_info()
    require(state["key_fingerprint"] == fingerprint, "Deploy key changed since preparation")
    return [
        f"--mount=type=bind,src={KEY},dst=/run/airc-deploy,readonly",
        "--env=GIT_SSH_COMMAND=" + SSH,
        "--env=GIT_TERMINAL_PROMPT=0",
    ]


def check_access(state):
    """Check repository identity and push permission without creating a ref."""
    return container(
        state,
        "git",
        "development",
        *transport(state),
        "--memory=768m",
        "--cpus=1",
        timeout=120,
        command=[
            "sh",
            "-ec",
            """
        greeting=$( $GIT_SSH_COMMAND -T git@github.com 2>&1 ) || test "$?" = 1
        case "$greeting" in
          "Hi hugoferreira/airc!"*) ;;
          *) echo "Unexpected deploy identity" >&2; exit 1 ;;
        esac
        git init -q --bare /tmp/check
        cd /tmp/check
        git fetch -q --no-tags --depth=1 "$1" HEAD
        git push -q --dry-run "$1" FETCH_HEAD:refs/heads/codex/airc-access-check
        git rev-parse FETCH_HEAD
        """,
            "check",
            REMOTE,
        ],
    )


def publication(state):
    """Collect only committed changes made on the assigned local branch."""
    base, branch = state["base"], state["branch"]
    require(re.fullmatch("codex/airc-[0-9a-f]{12}", branch), "Invalid development branch")
    require(branch == "codex/airc-" + state["uid"][:12], "Unexpected development branch")
    require(worker(state, "git", "branch", "--show-current") == branch, "Wrong checkout branch")
    require(not worker(state, "git", "status", "--porcelain"), "Uncommitted changes. No push")
    head = worker(state, "git", "rev-parse", "HEAD")
    require(re.fullmatch("[a-f0-9]{40}", head) and head != base, "No new commit to publish")
    worker(state, "git", "merge-base", "--is-ancestor", base, head)
    # The credentialled process never opens the agent's checkout, its config or its hooks.
    worker(
        state,
        "bash",
        "-ec",
        """
        ulimit -f 65536
        git bundle create /tmp/airc.bundle "$1..HEAD"
    """,
        "bundle",
        base,
        timeout=40,
    )
    data = subprocess.check_output(
        ["docker", "exec", state["name"] + "-worker", "head", "-c", "67108865", "/tmp/airc.bundle"],
        timeout=40,
    )
    require(0 < len(data) <= 64 * 1024 * 1024, "Expected a Git bundle of at most 64 MiB")
    return head, data


class BaseMoved(RuntimeError):
    """The remote rejected the base before the publisher attempted a write."""


def push(state, head, data, *, dry_run=False):
    """Publish the bundle to the approved destination from a fresh bare repository."""
    require(
        state["branch"] == "codex/airc-" + state["uid"][:12]
        and re.fullmatch("codex/airc-[0-9a-f]{12}", state["branch"]),
        "Unexpected branch",
    )
    require(re.fullmatch("[0-9a-f]{40}", head) and head != state["base"], "Bad commit")
    require(
        dry_run or (state.get("push_approved") and coding(state) and not state["fixture"]),
        "No branch publication approval",
    )
    target = state.get("push_target", state["branch"])
    expected = ""
    if state.get("pr_trial") and not state.get("integrator"):
        require(re.fullmatch(state["branch"] + "-[a-f0-9]{12}", target or ""), "Wrong topic")
        expected = state.get("previous_topic_head", "")
        require(not expected or re.fullmatch("[a-f0-9]{40}", expected), "Invalid prior head")
        require(expected or target == state["branch"] + "-" + head[:12], "Wrong new topic")
    else:
        require(target in (state["branch"], "master"), "Unexpected push destination")
    result = container(
        state,
        "git",
        "development",
        *transport(state),
        "--memory=1g",
        "--cpus=1",
        data=data,
        timeout=120,
        command=[
            "sh",
            "-ec",
            """
        cd "${TMPDIR:-/tmp}"
        cat >topic.bundle
        git init -q --bare delivery
        cd delivery
        if test -n "$6"; then
            git fetch -q --no-tags "$1" "$6"
        fi
        ref="refs/heads/$4"
        if test "$4" = master; then
            if test "$(git ls-remote --refs "$1" "$ref" | cut -f1)" != "$2"; then
                printf 'stale'
                exit 0
            fi
            expected="$2"
        else
            expected="$6"
            test "$(git ls-remote --refs "$1" "$ref" | cut -f1)" = "$expected"
        fi
        # A merge bundle can require the topic fork point as well as the base tip.
        git fetch -q --no-tags "$1" "$2"
        test "$(git rev-parse FETCH_HEAD)" = "$2"
        git bundle unbundle ../topic.bundle >/dev/null
        git merge-base --is-ancestor "$2" "$3"
        test "$(git rev-parse "$3^{commit}")" = "$3"
        if test -n "$expected"; then git merge-base --is-ancestor "$expected" "$3"; fi
        git diff --quiet "$2" "$3" -- .github/workflows scripts/development-agents
        # Ancestry above guarantees a fast-forward. The lease binds the update to that base.
        git push -q ${5:+"$5"} --force-with-lease="$ref:$expected" "$1" "$3:$ref"
        if test -z "$5"; then
            test "$(git ls-remote --refs "$1" "$ref" | cut -f1)" = "$3"
        fi
        printf '%s' "$3"
        """,
            "deliver",
            REMOTE,
            state["base"],
            head,
            target,
            "--dry-run" if dry_run else "",
            expected,
        ],
    )
    if result == "stale":
        raise BaseMoved("Remote master differs from the assignment base. Review local commits.")
    require(result == head, "Unexpected publication result")
    return result
