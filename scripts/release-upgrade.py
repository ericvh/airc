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
        home = self.directory.parent
        env = dict(ENV, HOME=home, XDG_STATE_HOME=home, APPDATA=home)
        with self.log.open("w") as log:
            self.process = subprocess.Popen(self.command("daemon", "run", "--no-relay", "--loopback"),
                                            env=env, stdin=subprocess.DEVNULL, stdout=log, stderr=log)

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
        # A chat message leaves its kind out in API version 2.
        return [item["text"] for item in page["items"] if item.get("kind", "chat") == "chat"]

    def holds(self, channel, texts):
        # Positions follow this replica's arrival order, and catch-up sends recent entries first.
        return sorted(self.history(channel)) == sorted(texts)

    def noticed(self, remote):
        return any(item["peer"] == remote["endpoint"] and item["layer"] == "sync"
                   and item["version"] == remote["release"]["sync"]
                   for item in self.call("daemon", "status").get("version_notices", []))


def rehearse_restore(alice, bob, channel, expected, before):
    """Restore an older stopped copy after its author has written another entry."""
    restored = alice.directory.with_name("restored")
    alice.stop()
    subprocess.run(["rsync", "-a", f"{alice.directory}/", restored], check=True, timeout=30)
    alice.start()
    alice.call("peer", "add", bob.call("daemon", "status")["addr"])
    alice.call("message", "send", channel, "signed after the copy")
    latest = [*expected, "signed after the copy"]
    wait_for(lambda: bob.holds(channel, latest), "the entry missing from the copy")
    alice.stop()
    bob.stop()

    # Keep the original offline. No peer can fill the gap before the first read.
    alice.directory = restored
    status = alice.start()
    for key in ("identity", "endpoint"):
        require(status[key] == before[key], f"Restore changed Alice's {key}.")
    held = [{"identity": before["identity"], "channel": channel}]
    require(status["signing_hold"]["reason"] == "moved" and status["signing_hold"]["held"] == held,
            "The copied journal did not place the expected signing hold.")
    require(alice.holds(channel, expected), "The copied history changed before reconnect.")

    def check_refusal():
        refusal = subprocess.run(alice.command("message", "send", channel, "must not be signed"),
                                 env=ENV, text=True, capture_output=True, timeout=15)
        require(refusal.returncode == 1 and json.loads(refusal.stdout)["error"]["code"] == "signing_held",
                "The restored author did not refuse a write with signing_held.")

    check_refusal()
    alice.stop()
    require(alice.start()["signing_hold"]["held"] == held, "Restart lost the hold.")
    check_refusal()
    alice.call("peer", "add", bob.start()["addr"])
    wait_for(lambda: alice.holds(channel, latest), "the restored author's missing entry")
    # This group has just one other endpoint. Only the fixture knows the entire log.
    require(alice.call("daemon", "status")["signing_hold"]["held"] == held,
            "One group peer released a moved journal.")
    check_refusal()
    release = alice.call("daemon", "release-signing", "--channel", channel)
    require(release == {"released": held, "ended": False}, "Unexpected channel release.")
    alice.call("message", "send", channel, "after restore")
    wait_for(lambda: bob.holds(channel, [*latest, "after restore"]), "delivery after restore")
    print("Verified stale rsync restore, signing refusal, restart, catch-up and channel release.")


def rehearse(alice, bob, candidate, mixed, restore_rsync):
    old_alice, old_bob = alice.start(), bob.start()
    alice.call("peer", "add", old_bob["addr"])
    channel = alice.call("channel", "create", "release-smoke")["channel"]
    invite = alice.call("channel", "invite", channel, "--history", "full")["invite"]
    alice.call("message", "send", channel, "before upgrade")
    bob.call("channel", "join", invite)
    expected = ["before upgrade"]
    wait_for(lambda: bob.holds(channel, expected), "the initial message")
    bob.call("message", "send", channel, "reply before upgrade")
    expected.append("reply before upgrade")
    wait_for(lambda: alice.holds(channel, expected), "the reply")
    # Cross the checkpoint interval and leave a journal tail.
    batch = [f"history message {index}" for index in range(260)]
    replies = alice.call("message", "send", channel, "--batch",
                         data="".join(json.dumps({"text": message}) + "\n" for message in batch))
    require(len(replies) == len(batch), "Some batch messages were not written.")
    expected.extend(batch)
    wait_for(lambda: bob.holds(channel, expected), "checkpoint and tail replication")

    new_bob = bob.upgrade(candidate, old_bob)
    alice.call("peer", "add", new_bob["addr"])
    require(bob.holds(channel, expected), "Upgraded daemon lost history.")
    alice.call("message", "send", channel, "during mixed versions")
    if mixed == "incompatible":
        wait_for(lambda: alice.noticed(new_bob) and bob.noticed(old_alice), "both sync version notices")
        require(bob.holds(channel, expected), "Incompatible versions unexpectedly replicated.")
    expected.append("during mixed versions")
    if mixed == "compatible":
        wait_for(lambda: bob.holds(channel, expected), "mixed-version delivery")

    alice.upgrade(candidate, old_alice)
    alice.call("peer", "add", new_bob["addr"])
    wait_for(lambda: bob.holds(channel, expected), "post-upgrade catch-up")
    alice.call("message", "send", channel, "after both upgrades")
    expected.append("after both upgrades")
    wait_for(lambda: bob.holds(channel, expected), "post-upgrade live delivery")
    if restore_rsync:
        rehearse_restore(alice, bob, channel, expected, old_alice)
    alice.stop()
    bob.stop()
    print(f"Verified {len(expected)} messages, identity and endpoint continuity, and post-upgrade delivery.")


def cli():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--previous", type=Path, required=True, help="Extracted CLI from the previous public release")
    parser.add_argument("--candidate", type=Path, required=True, help="Extracted CLI from the candidate release zip")
    parser.add_argument("--mixed", choices=("compatible", "incompatible"), required=True,
                        help="Expected replication when only one daemon has upgraded")
    parser.add_argument("--restore-rsync", action="store_true",
                        help="Also restore a stale rsync copy and verify the Unix signing hold")
    args = parser.parse_args()
    try:
        # A short path leaves room for the Unix socket on macOS.
        with TemporaryDirectory(prefix="airc-upgrade-", dir="/tmp") as temporary:
            directory = Path(temporary)
            alice = Peer(directory / "alice", args.previous.resolve())
            bob = Peer(directory / "bob", args.previous.resolve())
            try:
                rehearse(alice, bob, args.candidate.resolve(), args.mixed, args.restore_rsync)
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
