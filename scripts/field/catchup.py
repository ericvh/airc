#!/usr/bin/env python3
"""ADR 0084, first workload, with release daemons in the field topology.

Run on the Linux host after `ft.sh up`. Every peer is behind its own NAT
router and reaches the others only through the topology's iroh relay.

  catchup.py seed DIR [--older N] [--files N] [--file-bytes N] [--recent N] [--seed N]
  catchup.py run DIR --source member|mailbox [--runs N] [--rate B/S] [--delay MS]
                 [--queue PACKETS] [--window S] [--max-load L] [--log FILTER]

`seed` writes the fixture once and saves the stopped state directories in
DIR. Alice is the admin, Charlie a writer, Bob the returning member, Dave a
sub-identity of Charlie, and a keyless mailbox runs in Charlie's container
in /mbox, authorised by Alice. Bob writes 8 messages, stops, and misses the
older messages and attachments, the removal of Dave, which starts a new
key epoch, and the recent conversation under that epoch. The mailbox is
restarted once after it holds the backlog.

Each `run` restores those state directories, so every run starts from the
same fixture. With `--source member` only Alice runs; with `--source
mailbox` only the mailbox runs. Bob's router shapes both directions with
netem at RATE bytes per second plus DELAY ms. Bob's daemon starts; the
window opens when Bob's `peer list` first reports the source connected and
closes WINDOW seconds later, when Bob's interface drops all traffic. Bob's
local API is then read. Afterwards Bob reconnects without shaping until it
holds every entry of the fixture, and downloads and verifies every
attachment. One JSON line per run goes to stdout.
"""

import argparse
import hashlib
import json
import random
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

RELAY = "http://10.231.0.10:3340"
# Prefix of daemon and mailbox commands; `run --log FILTER` sets AIRC_LOG.
ENV = ""
NET = {"alice": 1, "bob": 2, "charlie": 3}
SOURCES = ("member", "mailbox")

# Runs inside Bob's container. Waits for the source to be connected, then
# prints the readable count of fixture recent messages until stopped.
POLLER = r"""#!/bin/sh
CH=$1 SRC=$2
a() { airc --state-dir /state --json "$@"; }
until a peer list 2>/dev/null | jq -e --arg p "$SRC" \
    '[.result.peers[] | select(.peer == $p and .connected)] | length > 0' >/dev/null; do
  sleep 0.05
done
echo "connected $(date +%s.%N) $(cat /sys/class/net/eth0/statistics/rx_bytes) $(cat /sys/class/net/eth0/statistics/tx_bytes)"
while :; do
  n=$(sh /tmp/count.sh "$CH")
  echo "count $(date +%s.%N) $n $(cat /sys/class/net/eth0/statistics/rx_bytes)"
  sleep 0.2
done
"""

# Prints how many fixture recent messages Bob's local API returns as
# readable chat with their text.
COUNT = r"""#!/bin/sh
airc --state-dir /state --json message read "$1" --after 0 --limit 100000 |
  jq --slurpfile ids /tmp/recent.json \
    '($ids[0] | map({(.): true}) | add) as $s
     | [.result.items[] | select($s[.id] and .kind == null and ((.text // "") | startswith("recent ")))]
     | length'
"""


def sh(*args, data=None, check=True, timeout=600):
    result = subprocess.run(args, input=data, capture_output=True, text=True, timeout=timeout)
    if check and result.returncode != 0:
        sys.exit(f"{' '.join(args[:6])} failed: {result.stdout} {result.stderr}")
    return result.stdout


def dexec(container, *args, data=None, check=True):
    return sh("docker", "exec", "-i", container, *args, data=data or "", check=check)


def cli(peer, *args, data=None, state="/state"):
    """One airc request in a peer's container; the result, or each batch result."""
    out = dexec(f"airc-ft-{peer}", "airc", "--state-dir", state, "--json", *args, data=data)
    replies = [json.loads(line) for line in out.splitlines() if line.strip()]
    if not replies or not all(reply["ok"] for reply in replies):
        sys.exit(f"airc {' '.join(args[:3])} on {peer}: {out[:400]}")
    return replies if data is not None else replies[0]["result"]


def wait_for(check, label, limit=300, step=1.0):
    deadline = time.monotonic() + limit
    while not check():
        if time.monotonic() > deadline:
            sys.exit(f"timed out waiting for {label}")
        time.sleep(step)


def start_daemon(peer):
    container = f"airc-ft-{peer}"
    dexec(container, "rm", "-f", "/state/daemon.log")
    sh("docker", "exec", "-d", container, "sh", "-c",
       f"{ENV}airc --state-dir /state daemon run --relay {RELAY} >/state/daemon.log 2>&1")
    wait_for(lambda: subprocess.run(["docker", "exec", container, "grep", "-q",
                                     "daemon running for", "/state/daemon.log"]).returncode == 0,
             f"{peer} daemon", limit=60, step=0.2)


def running(container, pattern):
    return subprocess.run(["docker", "exec", container, "pgrep", "-f", pattern],
                          capture_output=True).returncode == 0


def stop_daemon(peer):
    subprocess.run(["docker", "exec", f"airc-ft-{peer}", "airc", "--state-dir", "/state",
                    "daemon", "stop"], capture_output=True)
    wait_for(lambda: not running(f"airc-ft-{peer}", "daemon run"), f"{peer} to stop",
             limit=60, step=0.2)


def start_mailbox(fixture):
    peers = " ".join(f"--peer {fixture['addr'][p]}" for p in ("alice", "charlie"))
    sh("docker", "exec", "-d", "airc-ft-charlie", "sh", "-c",
       f"mkdir -p /mbox; {ENV}airc --state-dir /mbox --json mailbox run --channel {fixture['channel']} {peers} "
       f"--relay {RELAY} >/mbox/run.log 2>&1")
    wait_for(lambda: '"ok":true' in dexec("airc-ft-charlie", "cat", "/mbox/run.log",
                                          check=False), "mailbox", limit=60, step=0.2)
    return json.loads(dexec("airc-ft-charlie", "head", "-n1", "/mbox/run.log"))["result"]


def stop_mailbox():
    subprocess.run(["docker", "exec", "airc-ft-charlie", "pkill", "-TERM", "-f", "mailbox run"],
                   capture_output=True)
    wait_for(lambda: not running("airc-ft-charlie", "mailbox run"), "mailbox to stop",
             limit=60, step=0.2)


def router_ifaces(peer):
    """The router's interfaces toward the wan and toward the peer's lan."""
    text = dexec(f"airc-ft-r-{peer}", "ip", "-o", "-4", "addr", "show")
    names = {}
    for line in text.splitlines():
        fields = line.split()
        if fields[3].startswith("10.231.0."):
            names["wan"] = fields[1]
        elif fields[3].startswith(f"10.231.{NET[peer]}."):
            names["lan"] = fields[1]
    return names


def shape(peer, rate=None, delay=0, queue=64):
    """netem on both router interfaces: rate in bytes per second, or none."""
    for dev in router_ifaces(peer).values():
        dexec(f"airc-ft-r-{peer}", "tc", "qdisc", "del", "dev", dev, "root", check=False)
        if rate:
            dexec(f"airc-ft-r-{peer}", "tc", "qdisc", "add", "dev", dev, "root", "netem",
                  "rate", f"{rate * 8}bit", "delay", f"{delay}ms", "limit", str(queue))


def all_ids(peer, channel):
    items = cli(peer, "message", "read", channel, "--after", "0", "--limit", "100000")["items"]
    return {item["id"] for item in items}


# ---------------------------------------------------------------- seed

def seed(args):
    out = Path(args.dir)
    if out.exists():
        sys.exit(f"{out} exists")
    out.mkdir(parents=True)
    rng = random.Random(args.seed)
    addr = {p: cli(p, "daemon", "status")["addr"] for p in NET}
    endpoint = {p: cli(p, "daemon", "status")["endpoint"] for p in NET}
    channel = cli("alice", "channel", "create", "catch-up")["channel"]
    invite = cli("alice", "channel", "invite", channel, "--history", "full", "--uses", "2")
    for p in ("bob", "charlie"):
        cli(p, "channel", "join", invite["invite"])
        wait_for(lambda p=p: any(c["channel"] == channel and c["member"]
                                 for c in cli(p, "channel", "list")["channels"]), f"{p} joins")
    dave = cli("charlie", "sub", "create", channel)["identity"]
    fixture = {"channel": channel, "addr": addr, "endpoint": endpoint, "seed": args.seed}
    fixture["mailbox"] = start_mailbox(fixture)
    cli("alice", "mailbox", "allow", channel, fixture["mailbox"]["addr"])
    for p in NET:
        cli(p, "peer", "add", fixture["mailbox"]["addr"])

    def batch(peer, texts):
        return [r["result"]["id"] for r in cli(peer, "message", "send", channel, "--batch",
                                                data="".join(json.dumps({"text": t}) + "\n"
                                                             for t in texts))]

    batch("bob", [f"before {i}" for i in range(8)])
    wait_for(lambda: len(all_ids("alice", channel)) == len(all_ids("bob", channel)),
             "bob's first messages")
    stop_daemon("bob")

    attachments = []
    every = max(args.older // max(args.files, 1), 1)
    writers = ("alice", "charlie")
    with tempfile.TemporaryDirectory() as tmp:
        for start in range(0, args.older, every):
            block = range(start, min(start + every, args.older))
            for w, writer in enumerate(writers):
                texts = [f"older {i} {'o' * (i % 160)}" for i in block if i % 2 == w]
                if texts:
                    batch(writer, texts)
            if len(attachments) < args.files:
                writer = writers[len(attachments) % 2]
                data = rng.randbytes(args.file_bytes)
                path = Path(tmp) / f"file-{len(attachments)}"
                path.write_bytes(data)
                sh("docker", "cp", str(path), f"airc-ft-{writer}:/tmp/{path.name}")
                message = cli(writer, "message", "attach", channel, f"/tmp/{path.name}")["id"]
                attachments.append({"message": message, "sha256": hashlib.sha256(data).hexdigest(),
                                    "bytes": len(data), "writer": writer})
    cli("alice", "channel", "revoke", channel, dave)
    wait_for(lambda: not any(m["identity"] == dave
                             for m in cli("charlie", "channel", "members", channel)["members"]),
             "charlie sees the removal")
    recent = []
    for start in range(0, args.recent, 10):
        for w, writer in enumerate(writers):
            recent += batch(writer, [f"recent {i}" for i in range(start, min(start + 10, args.recent))
                                     if i % 2 == w])
    wait_for(lambda: all_ids("alice", channel) == all_ids("charlie", channel), "alice and charlie")
    items = cli("alice", "message", "read", channel, "--after", "0", "--limit", "100000")["items"]
    for attachment in attachments:
        item = next(i for i in items if i["id"] == attachment["message"])
        attachment["blob"] = item["attachments"][0]["blob"]

    def mailbox_bytes():
        return int(json.loads(dexec("airc-ft-charlie", "airc", "--state-dir", "/mbox", "--json",
                                    "mailbox", "status"))["result"]["storage_bytes"])

    samples = [None]

    def settled():
        samples.append(mailbox_bytes())
        return samples[-1] == samples[-2]
    wait_for(settled, "mailbox storage to settle", limit=600, step=20)
    stop_mailbox()
    start_mailbox(fixture)
    time.sleep(10)
    fixture["mailbox_storage_bytes"] = mailbox_bytes()
    stop_mailbox()
    for p in ("alice", "charlie"):
        stop_daemon(p)
    fixture.update({
        "older": args.older, "files": args.files, "file_bytes": args.file_bytes,
        "recent_ids": recent, "attachments": attachments,
        "all_ids": sorted({i["id"] for i in items}),
    })
    for p in NET:
        (out / p).mkdir()
        sh("docker", "cp", f"airc-ft-{p}:/state", str(out / p / "state"))
    sh("docker", "cp", "airc-ft-charlie:/mbox", str(out / "charlie" / "mbox"))
    (out / "fixture.json").write_text(json.dumps(fixture, indent=1))
    print(json.dumps({k: fixture[k] for k in ("channel", "older", "files", "file_bytes",
                                              "seed", "mailbox_storage_bytes")}
                     | {"recent": len(recent), "entries": len(fixture["all_ids"])}))


# ---------------------------------------------------------------- run

def restore(fixture_dir):
    for p in NET:
        container = f"airc-ft-{p}"
        subprocess.run(["docker", "exec", container, "pkill", "-KILL", "-f", "airc"],
                       capture_output=True)
        wait_for(lambda c=container: not running(c, "airc --state-dir"), f"{p} idle",
                 limit=30, step=0.2)
        for rule in ("INPUT -i eth0", "OUTPUT -o eth0"):
            while subprocess.run(["docker", "exec", container, "iptables", "-D", *rule.split(),
                                  "-j", "DROP"], capture_output=True).returncode == 0:
                pass
        dexec(container, "rm", "-rf", "/state", "/mbox")
        sh("docker", "cp", str(fixture_dir / p / "state"), f"{container}:/state")
    sh("docker", "cp", str(fixture_dir / "charlie" / "mbox"), "airc-ft-charlie:/mbox")


def load_ok(limit):
    return float(Path("/proc/loadavg").read_text().split()[0]) <= limit


def counters():
    text = dexec("airc-ft-bob", "sh", "-c", "cat /sys/class/net/eth0/statistics/rx_bytes "
                 "/sys/class/net/eth0/statistics/tx_bytes")
    rx, tx = text.split()
    return int(rx), int(tx)


def measure(fixture_dir, fixture, args, index):
    while not load_ok(args.max_load):
        print(f"load above {args.max_load}, waiting", file=sys.stderr)
        time.sleep(30)
    load = Path("/proc/loadavg").read_text().split()[0]
    restore(fixture_dir)
    channel = fixture["channel"]
    if args.source == "member":
        start_daemon("alice")
        source = fixture["endpoint"]["alice"]
    else:
        start_mailbox(fixture)
        source = fixture["mailbox"]["endpoint"]
    time.sleep(3)
    dexec("airc-ft-bob", "sh", "-c", "cat > /tmp/poll.sh", data=POLLER)
    dexec("airc-ft-bob", "sh", "-c", "cat > /tmp/count.sh", data=COUNT)
    dexec("airc-ft-bob", "sh", "-c", "cat > /tmp/recent.json",
          data=json.dumps(fixture["recent_ids"]))
    shape("bob", args.rate, args.delay, args.queue)
    rx0, tx0 = counters()
    started = time.time()
    sh("docker", "exec", "-d", "airc-ft-bob", "sh", "-c",
       f"{ENV}airc --state-dir /state daemon run --relay {RELAY} >/state/daemon.log 2>&1")
    poller = subprocess.Popen(["docker", "exec", "airc-ft-bob", "sh", "/tmp/poll.sh", channel,
                               source], stdout=subprocess.PIPE, text=True)
    fields = poller.stdout.readline().split()
    if not fields or fields[0] != "connected":
        sys.exit(f"poller: {fields}")
    opened, rx1, tx1 = float(fields[1]), int(fields[2]), int(fields[3])
    deadline = opened + args.window
    first = None
    samples = 0
    received = []
    while True:
        line = poller.stdout.readline().split()
        if not line:
            break
        t, n = float(line[1]), int(line[2] or 0)
        samples += 1
        if len(line) > 3:
            received.append((round(t - opened, 2), int(line[3]) - rx1))
        if n > 0 and first is None and t <= deadline:
            first = t - opened
        if time.time() >= deadline - 0.3:
            break
    while time.time() < deadline:
        time.sleep(0.01)
    cut = dexec("airc-ft-bob", "sh", "-c",
                "iptables -I INPUT 1 -i eth0 -j DROP; iptables -I OUTPUT 1 -o eth0 -j DROP; "
                "date +%s.%N; cat /sys/class/net/eth0/statistics/rx_bytes "
                "/sys/class/net/eth0/statistics/tx_bytes").split()
    poller.kill()
    subprocess.run(["docker", "exec", "airc-ft-bob", "pkill", "-f", "poll.sh"], capture_output=True)
    cut_at, rx2, tx2 = float(cut[0]), int(cut[1]), int(cut[2])
    readable = int(dexec("airc-ft-bob", "sh", "/tmp/count.sh", channel).strip())
    if first is None and readable > 0:
        first = cut_at - opened
    held = len(all_ids("bob", channel))
    # First sample by which Bob had received 95% of the window's bytes.
    t95 = next((t for t, b in received if b >= 0.95 * (rx2 - rx1)), None)
    if args.log:
        (fixture_dir / "logs").mkdir(exist_ok=True)
        sh("docker", "cp", "airc-ft-bob:/state/daemon.log",
           str(fixture_dir / "logs" / f"{args.source}-{index}-bob-window.log"))

    # Reconnect without a limit, from the same source, until Bob holds the fixture.
    stop_daemon("bob")
    dexec("airc-ft-bob", "sh", "-c", "iptables -D INPUT -i eth0 -j DROP; "
          "iptables -D OUTPUT -o eth0 -j DROP")
    shape("bob")
    rejoined = time.time()
    start_daemon("bob")
    expected = set(fixture["all_ids"])
    wait_for(lambda: expected <= all_ids("bob", channel), "bob to converge", limit=900, step=2)
    converged = time.time() - rejoined
    verified = 0
    for k, attachment in enumerate(fixture["attachments"]):
        target = f"/tmp/download-{index}-{k}"
        dexec("airc-ft-bob", "rm", "-f", target)
        cli("bob", "message", "download", channel, attachment["message"], attachment["blob"], target)
        digest = dexec("airc-ft-bob", "sha256sum", target).split()[0]
        verified += digest == attachment["sha256"]
    stop_daemon("bob")
    if args.source == "member":
        stop_daemon("alice")
    else:
        stop_mailbox()
    if args.log:
        logs = fixture_dir / "logs"
        logs.mkdir(exist_ok=True)
        for container, path in (("bob", "/state/daemon.log"), ("alice", "/state/daemon.log"),
                                ("charlie", "/mbox/run.log")):
            sh("docker", "cp", f"airc-ft-{container}:{path}",
               str(logs / f"{args.source}-{index}-{container}.log"), check=False)
    return {
        "source": args.source, "run": index, "load_1m": float(load),
        "rate_bytes_per_s": args.rate, "delay_ms": args.delay, "queue_packets": args.queue,
        "window_s": args.window, "setup_s": round(opened - started, 2),
        "first_readable_s": None if first is None else round(first, 2),
        "readable_at_cutoff": readable, "recent": len(fixture["recent_ids"]),
        "entries_held_at_cutoff": held, "samples": samples,
        "bytes_in_window": rx2 - rx1, "bytes_out_window": tx2 - tx1,
        "bytes_in_from_start": rx2 - rx0, "cut_late_s": round(cut_at - deadline, 2),
        "received_95_s": t95, "received": received,
        "converged_s": round(converged, 1),
        "attachments_verified": f"{verified}/{len(fixture['attachments'])}",
    }


def run(args):
    fixture_dir = Path(args.dir)
    fixture = json.loads((fixture_dir / "fixture.json").read_text())
    results = []
    for index in range(args.runs):
        result = measure(fixture_dir, fixture, args, index)
        results.append(result)
        print(json.dumps(result), flush=True)
    shape("bob")
    firsts = [r["first_readable_s"] for r in results if r["first_readable_s"] is not None]
    summary = {"source": args.source, "runs": len(results),
               "zero_readable_runs": sum(r["readable_at_cutoff"] == 0 for r in results)}
    for key, values in (("first_readable_s", firsts),
                        ("readable_at_cutoff", [r["readable_at_cutoff"] for r in results]),
                        ("setup_s", [r["setup_s"] for r in results]),
                        ("bytes_in_window", [r["bytes_in_window"] for r in results]),
                        ("converged_s", [r["converged_s"] for r in results])):
        if values:
            summary[key] = {"median": statistics.median(values), "min": min(values),
                            "max": max(values)}
    print(json.dumps({"summary": summary}), flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    sub = parser.add_subparsers(dest="command", required=True)
    s = sub.add_parser("seed")
    s.add_argument("dir")
    s.add_argument("--older", type=int, default=1200)
    s.add_argument("--files", type=int, default=4)
    s.add_argument("--file-bytes", type=int, default=1 << 20)
    s.add_argument("--recent", type=int, default=120)
    s.add_argument("--seed", type=int, default=84)
    r = sub.add_parser("run")
    r.add_argument("dir")
    r.add_argument("--source", choices=SOURCES, required=True)
    r.add_argument("--runs", type=int, default=3)
    r.add_argument("--rate", type=int, default=131072, help="bytes per second, each direction")
    r.add_argument("--delay", type=int, default=40, help="one-way delay in ms")
    r.add_argument("--queue", type=int, default=64, help="netem queue limit in packets")
    r.add_argument("--window", type=float, default=30)
    r.add_argument("--max-load", type=float, default=1.5)
    r.add_argument("--log", help="AIRC_LOG filter for the daemons; logs go to DIR/logs")
    args = parser.parse_args()
    global ENV  # pylint: disable=global-statement
    if getattr(args, "log", None):
        ENV = f"AIRC_LOG={args.log} "
    if shutil.which("docker") is None:
        sys.exit("docker is required")
    if args.command == "seed":
        seed(args)
    else:
        run(args)


if __name__ == "__main__":
    main()
