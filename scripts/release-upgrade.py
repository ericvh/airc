#!/usr/bin/env python3
"""Rehearse a release upgrade between two disposable loopback daemons."""

import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
import time

ENV = {key: value for key, value in os.environ.items() if key != "AIRC_PASSPHRASE_FILE"}


class RehearsalError(Exception):
    """A failed upgrade or replication check."""


def require(condition, message):
    if not condition:
        raise RehearsalError(message)


def wait_for(check, label):
    deadline = time.monotonic() + 30
    while not check():
        require(time.monotonic() < deadline, f"Timed out waiting for {label}.")
        time.sleep(0.15)


class Peer:
    """Owns a state directory and its foreground daemon."""

    def __init__(self, directory, binary):
        self.directory = directory
        self.binary = binary
        self.log = directory.with_suffix(".log")
        self.process = None
        self.call("init")

    def command(self, *args):
        return [self.binary, "--state-dir", self.directory, "--no-input", "--json", *args]

    def call(self, *args, data=None):
        result = subprocess.run(self.command(*args), input=data or "", env=ENV,
                                text=True, capture_output=True, timeout=15)
        require(result.returncode == 0, f"{self.binary.name} {args[:2]} failed: "
                f"{result.stdout.strip()} {result.stderr.strip()}")
        replies = [json.loads(line) for line in result.stdout.splitlines()]
        require(replies and all(reply["ok"] for reply in replies), f"{args[:2]} failed: {replies}")
        return replies if data is not None else replies[0]["result"]

    def start(self):
        with self.log.open("w") as log:
            self.process = subprocess.Popen(self.command("daemon", "run", "--no-relay", "--loopback"),
                                            env=ENV, stdin=subprocess.DEVNULL, stdout=log, stderr=log)

        def ready():
            require(self.process.poll() is None, "Daemon exited during startup.")
            return "airc: daemon running for " in self.log.read_text()

        wait_for(ready, f"{self.directory.name}'s daemon to start")
        return self.call("daemon", "status")

    def stop(self):
        self.call("daemon", "stop")
        require(self.process.wait(timeout=15) == 0, "Daemon exited unsuccessfully.")
        self.process = None

    def cleanup(self):
        if self.process is not None and self.process.poll() is None:
            self.process.terminate()
            try:
                self.process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                self.process.kill()
                self.process.wait(timeout=5)

    def upgrade(self, candidate, before):
        self.stop()
        self.binary = candidate
        check = self.call("daemon", "check")
        after = self.start()
        for key in ("identity", "endpoint"):
            require(before[key] == after[key], f"{self.directory.name}'s {key} changed.")
        if check["upgrade"]:
            backup = self.directory / f"journal.db.v{check['journal_version']}"
            require(backup.is_file(), f"Missing upgrade backup {backup}.")
            print(f"{self.directory.name} kept {backup.name}")
        return after

    def history(self, channel):
        page = self.call("message", "read", channel, "--after", "0", "--limit", "1000")
        return [item["text"] for item in page["items"] if item["kind"] == "chat"]

    def noticed(self, remote):
        return any(item["peer"] == remote["endpoint"] and item["layer"] == "sync"
                   and item["version"] == remote["release"]["sync"]
                   for item in self.call("daemon", "status").get("version_notices", []))


def rehearse(alice, bob, candidate, mixed):
    old_alice, old_bob = alice.start(), bob.start()
    alice.call("peer", "add", old_bob["addr"])
    channel = alice.call("channel", "create", "release-smoke")["channel"]
    invite = alice.call("channel", "invite", channel, "--history", "full")["invite"]
    alice.call("message", "send", channel, "before upgrade")
    bob.call("channel", "join", invite)
    expected = ["before upgrade"]
    wait_for(lambda: bob.history(channel) == expected, "the initial message")
    bob.call("message", "send", channel, "reply before upgrade")
    expected.append("reply before upgrade")
    wait_for(lambda: alice.history(channel) == expected, "the reply")
    # Cross the checkpoint interval and leave a journal tail.
    batch = [f"history message {index}" for index in range(260)]
    replies = alice.call("message", "send", channel, "--batch",
                         data="".join(json.dumps({"text": message}) + "\n" for message in batch))
    require(len(replies) == len(batch), "Some batch messages were not written.")
    expected.extend(batch)
    wait_for(lambda: bob.history(channel) == expected, "checkpoint and tail replication")

    new_bob = bob.upgrade(candidate, old_bob)
    alice.call("peer", "add", new_bob["addr"])
    require(bob.history(channel) == expected, "Upgraded daemon lost history.")
    alice.call("message", "send", channel, "during mixed versions")
    if mixed == "incompatible":
        wait_for(lambda: alice.noticed(new_bob) and bob.noticed(old_alice), "both sync version notices")
        require(bob.history(channel) == expected, "Incompatible versions unexpectedly replicated.")
    expected.append("during mixed versions")
    if mixed == "compatible":
        wait_for(lambda: bob.history(channel) == expected, "mixed-version delivery")

    alice.upgrade(candidate, old_alice)
    alice.call("peer", "add", new_bob["addr"])
    wait_for(lambda: bob.history(channel) == expected, "post-upgrade catch-up")
    alice.call("message", "send", channel, "after both upgrades")
    expected.append("after both upgrades")
    wait_for(lambda: bob.history(channel) == expected, "post-upgrade live delivery")
    alice.stop()
    bob.stop()
    print(f"Verified {len(expected)} messages, identity and endpoint continuity, and post-upgrade delivery.")


def cli():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--previous", type=Path, required=True, help="Extracted CLI from the previous public release")
    parser.add_argument("--candidate", type=Path, required=True, help="Extracted CLI from the candidate release zip")
    parser.add_argument("--mixed", choices=("compatible", "incompatible"), required=True,
                        help="Expected replication when only one daemon has upgraded")
    args = parser.parse_args()
    try:
        # A short path leaves room for the Unix socket on macOS.
        with TemporaryDirectory(prefix="airc-upgrade-", dir="/tmp") as temporary:
            directory = Path(temporary)
            alice = Peer(directory / "alice", args.previous.resolve())
            bob = Peer(directory / "bob", args.previous.resolve())
            try:
                rehearse(alice, bob, args.candidate.resolve(), args.mixed)
            except (RehearsalError, OSError, subprocess.SubprocessError, ValueError, KeyError):
                for peer in (alice, bob):
                    if peer.log.is_file():
                        print(peer.log.read_text(), file=sys.stderr, end="")
                raise
            finally:
                alice.cleanup()
                bob.cleanup()
    except (RehearsalError, OSError, subprocess.SubprocessError, ValueError, KeyError) as error:
        print(f"release upgrade: {error}", file=sys.stderr)
        return 1
    except KeyboardInterrupt:
        return 130
    return 0


if __name__ == "__main__":
    sys.exit(cli())
