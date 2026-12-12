#!/usr/bin/env python3
"""Move a disposable idle assignment between hosts. No login, model turn or publication."""

import os
import subprocess
import tempfile
import time
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

import handover
import launch
import participant as p
import runtime as r
import service
import wake
from rehearse import trial


def check(path):
    old = path / "legacy"
    new = path / "successor"
    old.mkdir()
    new.mkdir()
    s = r.assignment("a" * 40, "codex", fixture=True)
    s["deadline"] = int(time.time()) + 3600
    s.update(p.group(path, "migration"))
    s["volumes"].append("codex")
    s.update(
        phase="trial_waiting",
        minutes=25,
        used=True,
        scope=launch.SCOPE,
        run_deadline=s["deadline"],
        push_approved=False,
        push_target=None,
    )
    s["trial"] = {"role": "contributor", "turns": 2, "end": s["deadline"]}
    try:
        trial(s, "code-review")
        r.start_proxy(s)
        s["base"] = r.dev(
            s,
            "sh",
            "-ec",
            "git add example; git -c user.name=Test -c user.email=test@example.invalid commit -qm test; git rev-parse HEAD",
        )
        s["sandbox"] = "workspace-write"
        r.start_worker(s)
        r.worker(s, "touch", "uncommitted")
        s["checkpoint"] = r.checkpoint(s)
        r.dev(s, "touch", "/home/agent/.codex/test-marker")
        ping = p.owner(
            s, "message", "send", s["channel"], "Can you see this?", "--mention", s["identity"]
        )["id"]
        r.wait_for(
            lambda: any(
                m["id"] == ping for m in p.agent(s, "message", "history", s["channel"])["items"]
            )
        )
        # Exercise the legacy file layout. Never pass this record to serve.
        r.save(old, dict(s, version=1, fixture=False))
        brief = path / "brief"
        brief.write_text("Check messages")
        args = SimpleNamespace(
            from_trial=old.name,
            brief=brief,
            task_id=None,
            lease=None,
            read_channel=None,
            watch_author=None,
            review_cursors=None,
        )
        dev = r.dev

        def fake_login(state, *args, **kw):
            if args == ("codex", "login", "status"):
                return ""
            return dev(state, *args, **kw)

        with patch("runtime.dev", side_effect=fake_login):
            handover.stage(new, args)
            state = r.load(new)
            assert ping in state["service"]["pending"]
            handover.stop_previous(new, state, old)
            assert (old / "cancel").is_file()
            try:
                handover.release(new, state, old)
            except RuntimeError:
                pass
            else:
                raise AssertionError("Active predecessor was accepted")
            r.stop(s)
            r.save(old, dict(s, version=1, fixture=False, phase="completed"))
            handover.release(new, state, old)
            assert r.load(old)["phase"] == "transferred"
            assert state["service"]["end"] == s["deadline"] and not state["push_approved"]
            state["fixture"] = True
            start = r.start_dev
            with patch("runtime.start_dev", side_effect=lambda state, online: start(state)):
                service.restart(new, state)
            r.dev(s, "test", "-e", "/home/agent/.codex/test-marker")
            r.worker(s, "test", "-e", "uncommitted")
            assert r.checkpoint(s) == s["checkpoint"] and ping in wake.collect(state)
            assert p.agent(state, "daemon", "status")["identity"] == s["identity"]
            print(
                "Verified single owner, original identity, login marker, volumes, edits, pending ping, cutoff and publication scope"
            )
    finally:
        r.cleanup_fixture(s)


if __name__ == "__main__":
    os.umask(0o077)
    r.local_engine()
    with tempfile.TemporaryDirectory(dir="/tmp", prefix="airc-handover-") as tmp:
        prefix = ["airc", "--state-dir", tmp]
        subprocess.run([*prefix, "init"], stdout=subprocess.DEVNULL, check=True)
        with subprocess.Popen(
            [*prefix, "daemon", "run", "--no-relay"],
            env=dict(os.environ, HOME=tmp, XDG_STATE_HOME=tmp, APPDATA=tmp),
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        ) as daemon:
            try:
                r.wait_for(lambda: p.owner({"owner_dir": tmp}, "daemon", "status"))
                check(Path(tmp))
            finally:
                daemon.terminate()
