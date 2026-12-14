#!/usr/bin/env python3
"""Measure one member's catch-up between two loopback release daemons.

A member joins a channel, stops, and its peer writes a backlog of
130-character messages from one owner. The member starts again and the
script waits until the channel's unread count covers the backlog. It
reports, as one JSON object: catch-up time, the CPU time of both daemons,
the bytes sent over the loopback interface, the receiver's state growth,
its live heap from `heap`, and its physical footprint and freed large
blocks from `vmmap`. With --allocations the receiver runs under
`MallocStackLogging=malloc` and every allocation it made is summed from
`malloc_history`, by subsystem, local API excluded. macOS only.

The default backlog, 4,000 messages, fits the default owner quota's
burst. See ADR 0088 and ADR 0089.
"""

import argparse
import collections
import importlib.util
import json
import re
import subprocess
import time
from pathlib import Path
from tempfile import TemporaryDirectory

SPEC = importlib.util.spec_from_file_location(
    "upgrade", Path(__file__).with_name("release-upgrade.py"))
upgrade = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(upgrade)
require = upgrade.require


class Peer(upgrade.Peer):
    """A daemon whose identity is created in the given suite."""

    def __init__(self, directory, binary, suite):  # pylint: disable=super-init-not-called
        self.directory = directory
        self.binary = binary
        self.log = directory.with_suffix(".log")
        self.process = None
        self.call("init", "--suite", suite)


def cpu_seconds(pid):
    """User and system CPU time of `pid`."""
    text = subprocess.run(["ps", "-o", "time=", "-p", str(pid)], capture_output=True,
                          text=True, check=True).stdout.strip()
    minutes, seconds = text.split(":")
    return int(minutes) * 60 + float(seconds)


def loopback_bytes():
    """Bytes sent over lo0 so far, by every process."""
    text = subprocess.run(["netstat", "-ib", "-I", "lo0"], capture_output=True, text=True,
                          check=True).stdout
    row = next(line.split() for line in text.splitlines()
               if line.startswith("lo0") and "<Link" in line)
    return int(row[-2])


def directory_kb(path):
    return int(subprocess.run(["du", "-sk", str(path)], capture_output=True, text=True,
                              check=True).stdout.split()[0])


def live_heap_bytes(pid):
    """Bytes in live allocations of `pid`, by size class, from `heap`."""
    text = subprocess.run(["heap", str(pid)], capture_output=True, text=True).stdout
    line = next((line for line in text.splitlines() if "nodes malloced" in line), "")
    total = 0.0
    for size, count in re.findall(r"([\d.]+(?:KB)?)\[(\d+)\]", line):
        total += (float(size[:-2]) * 1024 if size.endswith("KB") else float(size)) * int(count)
    return int(total)


def footprint(pid):
    """Physical footprint and the freed large blocks the allocator keeps."""
    text = subprocess.run(["vmmap", "-summary", str(pid)], capture_output=True,
                          text=True).stdout
    units = {"K": 1 << 10, "M": 1 << 20, "G": 1 << 30}

    def size(token):
        return int(float(token[:-1]) * units[token[-1]]) if token[-1] in units else int(token)

    result = {}
    for line in text.splitlines():
        if line.startswith("Physical footprint:"):
            result["footprint_bytes"] = size(line.split()[-1])
        elif line.startswith("Malloc Large (empty)"):
            result["freed_large_bytes"] = size(line.split()[4])
    return result


API_FRAMES = ("handle_page", "sorted_json", "dispatch", "serve_counted")
SUBSYSTEMS = (
    ("checkpoint", ("checkpoint", "zstd")),
    ("ingest", ("6ingest", "admission", "on_envelope")),
    ("journal", ("journal", "airc_store", "rusqlite")),
    ("transport", ("iroh", "quinn", "noq", "rustls")),
)


def allocations(pid):
    """Bytes allocated by `pid` since it started, by subsystem."""
    totals = collections.Counter()
    pattern = re.compile(r"ALLOC 0x[0-9a-f]+-0x[0-9a-f]+ \[size=(\d+)\]:\s*(.*)")
    with subprocess.Popen(["malloc_history", str(pid), "-allEvents"], stdout=subprocess.PIPE,
                          stderr=subprocess.DEVNULL, text=True) as history:
        for line in history.stdout:
            if not line.startswith("ALLOC"):
                continue
            match = pattern.match(line)
            if not match or any(frame in match.group(2) for frame in API_FRAMES):
                continue
            name = next((name for name, frames in SUBSYSTEMS
                         if any(frame in match.group(2) for frame in frames)), "other")
            totals[name] += int(match.group(1))
    return totals


def page_bytes(peer, channel, limit=1000):
    """Bytes of the daemon's answer line to one page of the channel's
    messages, read from the socket as it is sent."""
    import socket
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as client:
        client.connect(str(peer.directory / "daemon.sock"))
        request = {"op": "message_read", "channel": channel, "after": 0, "limit": limit}
        client.sendall((json.dumps(request) + "\n").encode())
        answer = b""
        while not answer.endswith(b"\n"):
            chunk = client.recv(1 << 20)
            require(chunk, "the daemon closed the connection")
            answer += chunk
    reply = json.loads(answer)
    require(reply.get("ok"), f"page refused: {reply.get('error')}")
    return len(answer), len(reply["result"]["items"])


def unread(peer, channel):
    listed = peer.call("channel", "list")
    channels = listed if isinstance(listed, list) else listed.get("channels", [])
    return next((item["unread"] for item in channels if item["channel"] == channel), 0)


def measure(binary, suite, messages, with_allocations):
    with TemporaryDirectory(prefix="airc-catch-up-", dir="/tmp") as temporary:
        directory = Path(temporary)
        source = Peer(directory / "source", binary, suite)
        member = Peer(directory / "member", binary, suite)
        try:
            source.start()
            address = member.start()["addr"]
            source.call("peer", "add", address)
            channel = source.call("channel", "create", "catch-up")["channel"]
            invite = source.call("channel", "invite", channel, "--history", "full")["invite"]
            source.call("message", "send", channel, "first")
            member.call("channel", "join", invite)
            upgrade.wait_for(lambda: unread(member, channel) >= 1, "the first message")
            member.call("message", "read", channel)
            base = unread(member, channel)
            member.stop()
            for start in range(0, messages, 250):
                batch = [f"backlog {index} " + "x" * 120
                         for index in range(start, min(start + 250, messages))]
                replies = source.call("message", "send", channel, "--batch", data="".join(
                    json.dumps({"text": text}) + "\n" for text in batch))
                require(len(replies) == len(batch), "batch not written")
            time.sleep(3)
            source_cpu = cpu_seconds(source.process.pid)
            sent = loopback_bytes()
            state = directory_kb(directory / "member")
            if with_allocations:
                upgrade.ENV["MallocStackLogging"] = "malloc"
            started = time.monotonic()
            member.start()
            upgrade.ENV.pop("MallocStackLogging", None)
            pid = member.process.pid
            while unread(member, channel) < base + messages:
                require(time.monotonic() - started < 900, "catch-up stalled")
                time.sleep(0.25)
            elapsed = time.monotonic() - started
            result = {
                "suite": suite,
                "messages": messages,
                "catch_up_s": round(elapsed, 2),
                "member_cpu_us_per_message": round(cpu_seconds(pid) / messages * 1e6),
                "source_cpu_us_per_message": round(
                    (cpu_seconds(source.process.pid) - source_cpu) / messages * 1e6),
                "loopback_bytes_per_message": round((loopback_bytes() - sent) / messages),
                "member_live_heap_bytes": live_heap_bytes(pid),
                **{f"member_{key}": value for key, value in footprint(pid).items()},
            }
            size, items = page_bytes(member, channel)
            result["page_bytes_per_message"] = round(size / max(items, 1))
            if with_allocations:
                totals = allocations(pid)
                result["member_allocated_bytes_per_message"] = {
                    name: round(total / messages) for name, total in totals.most_common()}
                result["member_allocated_bytes_per_message"]["total"] = round(
                    sum(totals.values()) / messages)
            source.stop()
            member.stop()
            result["member_state_bytes_per_message"] = round(
                (directory_kb(directory / "member") - state) * 1024 / messages)
            return result
        finally:
            source.cleanup()
            member.cleanup()


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("binary", type=Path, help="release `airc` binary")
    parser.add_argument("--suite", choices=["classic", "post-quantum", "hybrid"],
                        default="hybrid")
    parser.add_argument("--messages", type=int, default=4000)
    parser.add_argument("--allocations", action="store_true",
                        help="record and sum every allocation of the member")
    arguments = parser.parse_args()
    result = measure(arguments.binary.resolve(), arguments.suite, arguments.messages,
                     arguments.allocations)
    print(json.dumps(result))


if __name__ == "__main__":
    main()
