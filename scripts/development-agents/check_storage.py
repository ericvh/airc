#!/usr/bin/env python3
"""Exercise disk recovery over MCP with disposable offline Docker volumes."""

import os
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from unittest.mock import patch

import preflight
import runtime as r
import service
from check_workspace import command
from participant import check_disk


def offline_dependency(s):
    lock = """version = 4

[[package]]
name = "fixture"
version = "0.1.0"
dependencies = ["itoa"]

[[package]]
name = "itoa"
version = "1.0.19"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "3bd1574e617a9a6c1f8f8181bd7e841e1f20e4277607ef28945765188d6284d4"
"""
    r.worker(
        s,
        "sh",
        "-ec",
        """
    mkdir -p src /build/cargo/registry/index
    mkdir /build/cargo/registry/index/index.crates.io-1949cf8c6b5b557f
    cp /usr/local/cargo/registry/index/index.crates.io-1949cf8c6b5b557f/config.json /build/cargo/registry/index/index.crates.io-1949cf8c6b5b557f
    printf '%s\\n' '[package]' 'name="fixture"' 'version="0.1.0"' 'edition="2024"' '[dependencies]' 'itoa="=1.0.19"' > Cargo.toml
    echo 'fn main(){println!("{}",itoa::Buffer::new().format(42));}' > src/main.rs
    cat > Cargo.lock
    """,
        data=lock.encode(),
    )
    with tempfile.TemporaryDirectory() as path:
        preflight.check(Path(path), s, lock)
    assert r.worker(s, "cargo", "run", "--offline", "--locked", "-q", timeout=60) == "42"
    print("Missing package and sparse index restored, locked Linux build verified offline")


def check():
    s = r.assignment("0" * 40, "codex", fixture=True)
    s.update(sandbox="workspace-write", volumes=["work", "build", "codex"], disk_mib=32)
    try:
        r.allocate(s)
        s["base"] = r.container(
            s,
            "init",
            "development",
            "--network=none",
            r.mount(s, "work"),
            command=[
                "sh",
                "-ec",
                """
                git init -q
                git -c user.name=Test -c user.email=test@example.invalid commit -q --allow-empty -m test
                git rev-parse HEAD
            """,
            ],
        )
        r.start_dev(s)
        marker = "/home/agent/.codex/controller-marker"
        r.dev(s, "touch", marker, "/home/agent/temporary")
        r.worker(s, "test", "!", "-e", marker)
        r.stop(s)
        r.start_dev(s)
        r.dev(s, "test", "-e", marker)
        r.dev(s, "test", "!", "-e", "/home/agent/temporary")
        r.worker(s, "test", "!", "-e", marker)
        print("Private Codex home survived recreation and stayed outside the worker")
        r.dev(s, "touch", "/home/agent/session-marker")
        command(
            s,
            "echo saved > progress; mkdir -p /build/debug/incremental /build/cargo; touch /build/cargo/keep",
        )
        # A cache left by a previous turn can be collected before asking the model for work.
        r.worker(s, "dd", "if=/dev/zero", "of=/build/debug/incremental/old", "bs=1M", "count=26")
        check_disk(s)
        r.worker(s, "test", "!", "-e", "/build/debug/incremental/old")
        with ThreadPoolExecutor(max_workers=1) as pool:
            job = pool.submit(
                command,
                s,
                """
                set -eu
                mkdir -p /build/debug/deps
                dd if=/dev/zero of=/build/debug/deps/cache bs=1M count=34
                touch /tmp/ready
                sleep 12
                touch /work/should-not-run
            """,
            )
            r.wait_for(lambda: r.worker(s, "test", "-e", "/tmp/ready") == "", seconds=8)
            check_disk(s, during_turn=True)
            try:
                job.result()
            except RuntimeError as error:
                r.require("Command stopped at the disk limit" in str(error), str(error))
                print(str(error).splitlines()[1])
            else:
                raise AssertionError("Over-budget command completed")
        check_disk(s)
        r.dev(s, "test", "-e", "/home/agent/session-marker")
        print(
            command(
                s,
                """
            set -eu
            test "$CARGO_INCREMENTAL" = 0
            test "$(cat progress)" = saved
            test -e /build/cargo/keep
            test ! -e /build/debug/deps/cache
            test ! -e /work/should-not-run
            echo 'Controller session and checkout survived'
        """,
            )
        )
        r.worker(s, "git", "branch", "-m", s["branch"])
        s.update(service={"end": s["deadline"]}, disk_mib=1024)
        r.stop_container(s, "worker")
        service.replace_worker(s)
        assert r.worker(s, "cat", "progress") == "saved"
        r.dev(s, "test", "-e", "/home/agent/session-marker")
        print("Worker replaced without losing edits or the controller")
        # Simulate an aggregate floor breach without filling the operator's disk.
        r.worker(s, "sh", "-ec", "mkdir -p /build/debug/build; touch /build/debug/build/output")
        with (
            tempfile.TemporaryDirectory() as path,
            patch("preflight.headroom", side_effect=[False, False, True]),
        ):
            preflight.space(Path(path) / "role", s)
        r.worker(s, "test", "!", "-e", "/build/debug/build/output")
        r.worker(s, "test", "-e", "/build/cargo/keep")
        assert r.worker(s, "cat", "progress") == "saved"
        r.dev(s, "test", "-e", "/home/agent/session-marker")
        print("Aggregate pressure cleared idle Cargo output below the role quota")
        offline_dependency(s)
    finally:
        r.cleanup_fixture(s)


if __name__ == "__main__":
    os.umask(0o077)
    r.local_engine()
    check()
