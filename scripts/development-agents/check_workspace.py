#!/usr/bin/env python3
"""Disposable Docker workspace test, using only a GitHub dry-run and no model login."""

import argparse
import json
import os

import deploy
import runtime as r
from participant import workspace


def command(state, script, seconds=60):
    request = {
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {
            "name": "run_in_workspace",
            "arguments": {"command": script, "seconds": seconds},
        },
    }
    with workspace(state):
        response = r.dev(
            state,
            "python3",
            "-c",
            """
import subprocess, sys
with subprocess.Popen(["airc-bridge","workspace"],stdin=subprocess.PIPE,stdout=subprocess.PIPE) as p:
    p.stdin.write(sys.stdin.buffer.read())
    p.stdin.flush()
    sys.stdout.buffer.write(p.stdout.readline())
    p.stdin.close()
""",
            data=(json.dumps(request) + "\n").encode(),
            timeout=seconds + 20,
        )
    result = json.loads(response)["result"]
    message = result["content"][0]["text"]
    r.require(not result["isError"], message[-1500:])
    return message


def check(build):
    s = r.assignment("0" * 40, "codex", fixture=True)
    s.update(
        sandbox="workspace-write", volumes=["work", "build"], key_fingerprint=deploy.key_info()[1]
    )
    try:
        s["base"] = deploy.check_access(s)
        print("Verified GitHub SSH identity and dry-run access", s["base"], flush=True)
        r.allocate(s)
        r.checkout(s, repo=deploy.REMOTE, transport=deploy.transport(s))
        r.start_dev(s)
        r.require(
            "airc-bridge workspace" in " ".join(r.dev(s, "codex", "mcp", "list").split()),
            "Workspace missing from Codex MCP registration",
        )
        r.dev(s, "sh", "-ec", "test ! -w /work && test ! -e /run/airc-deploy")
        info = r.owned(s, "container", s["name"] + "-worker")
        r.require(info["HostConfig"]["NetworkMode"] == "none", "Worker must be offline")
        print(
            command(
                s,
                """
            set -eu
            test ! -e /run/airc-deploy
            test ! -e /var/run/docker.sock
            test ! -e ~/.codex/auth.json
            git rev-parse HEAD
            echo 'fn main() { println!("Hello AiRC"); }' > smoke.rs
            rustc smoke.rs -o /tmp/smoke
            /tmp/smoke
        """,
            ),
            flush=True,
        )
        r.stop(s)
        r.start_dev(s)
        print(
            command(
                s,
                "test -s smoke.rs && git add smoke.rs && git commit -m 'Disposable local workspace check'",
            ),
            flush=True,
        )
        head, data = deploy.publication(s)
        r.require(deploy.push(s, head, data, dry_run=True) == head, "Dry-run failed")
        print("Verified restart, branch commit, bundle and GitHub push --dry-run", flush=True)
        if build:
            print(
                command(s, "cargo build --locked -p airc-cli && /build/debug/airc --version", 1500),
                flush=True,
            )
    finally:
        r.cleanup_fixture(s)


if __name__ == "__main__":
    os.umask(0o077)
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--build", action="store_true", help="Also build and run the full Linux AiRC CLI"
    )
    r.local_engine()
    check(parser.parse_args().build)
