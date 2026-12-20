#!/usr/bin/env python3
"""Rehearse failure comparisons using only a disposable local Rust repository."""

import diagnosis
import runtime as r

FIXTURE = r"""
set -eu
git init -q -b "$1"
git config user.name Test
git config user.email test@example.invalid
mkdir src
printf '%s\n' '[package]' 'name="airc-fixture"' 'version="0.1.0"' 'edition="2024"' >Cargo.toml
printf '%s\n' '#[test] fn shared() { assert!(false); }' '#[test] fn changed() { assert!(true); }' > src/lib.rs
cargo generate-lockfile --offline
git add Cargo.toml Cargo.lock src
git commit -qm base
git rev-parse HEAD
sed -i 's/true/false/' src/lib.rs
git commit -qam candidate
git rev-parse HEAD
echo unfinished > work-in-progress
"""


def main():
    r.local_engine()
    s = r.assignment("0" * 40, "codex", fixture=True)
    s.update(sandbox="workspace-write", volumes=["work", "build"])
    command = "cargo test --offline --locked -p airc-fixture --lib"
    try:
        r.allocate(s)
        tips = r.container(
            s,
            "init",
            "development",
            "--network=none",
            r.mount(s, "work"),
            r.mount(s, "build"),
            *r.development_limits(s),
            command=["sh", "-ec", FIXTURE, "init", s["branch"]],
        ).splitlines()
        assert len(tips) == 2
        before = r.checkpoint(s, offline=True)
        for name, expected in (
            ("shared", ["failed", "failed"]),
            ("changed", ["passed", "failed"]),
            ("absent", ["inconclusive", "inconclusive"]),
        ):
            actual = [diagnosis.probe(s, tip, command, name) for tip in tips]
            assert actual == expected, (name, actual)
            print(name, diagnosis.conclusion(*actual))
        assert before == r.checkpoint(s, offline=True)
        print("Original branch and dirty checkout preserved")
    finally:
        r.cleanup_fixture(s)


if __name__ == "__main__":
    main()
