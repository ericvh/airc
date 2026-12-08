#!/usr/bin/env python3
"""Attributes counter-overflow samples to code by time.

On Apple silicon, CPU Counters overflow samples (PMIs) for an event such as
L1D_CACHE_MISS_LD_NONSPEC name the thread but carry no call stack. Recorded
together with Time Profiler, each overflow sample is given the stack of the
nearest time sample on the same thread, within 2 ms. A frame's share of the
overflow samples divided by its share of the time samples is its event
intensity: about 1 where the event follows time, above 1 where it is
concentrated.

Record, then attribute:

    xctrace record --template 'CPU Counters' --recording-options OPTIONS.json \\
        --instrument 'Time Profiler' --output run.trace --launch -- BINARY ARGS
    scripts/attribute-pmi.py run.trace PROCESS [--after-ms MS] [--min-share 0.01]

OPTIONS.json is what `xctrace record --template 'CPU Counters'
--show-recording-options` prints, with `sampleByTime` false, a manual
`configurationType`, `pmiEventAliasOrMnemonic` set to the event, and
`pmiThreshold` high enough (about 50000 for L1D misses) that few samples are
throttled. --after-ms skips process start-up, whose cold misses dominate the
first milliseconds. Shares are inclusive: a frame counts each sample it is on
the stack of.
"""

import argparse
import bisect
import collections
import re
import subprocess
import xml.etree.ElementTree as ET


def export(trace, schema):
    xpath = f'/trace-toc/run[@number="1"]/data/table[@schema="{schema}"]'
    return subprocess.run(
        ["xctrace", "export", "--input", trace, "--xpath", xpath],
        capture_output=True, text=True, check=True,
    ).stdout


def samples(xml, process):
    """(thread id, time in ns, frame names leaf first) for each row of `process`."""
    root = ET.fromstring(xml)
    ids = {el.get("id"): el for el in root.iter() if el.get("id") is not None}

    def resolve(el):
        return ids[el.get("ref")] if el.get("ref") is not None else el

    for row in root.iter("row"):
        cells = [resolve(cell) for cell in row]
        thread = next((c for c in cells if c.tag == "thread"), None)
        if thread is None or process not in (thread.get("fmt") or ""):
            continue
        tid = next(resolve(c).text for c in thread if resolve(c).tag == "tid")
        time = int(next(c for c in cells if c.tag == "sample-time").text)
        frames = []
        stack = next((c for c in cells if c.tag in ("tagged-backtrace", "backtrace")), None)
        if stack is not None:
            kids = [resolve(k) for k in stack]
            inner = [k for k in kids if k.tag == "backtrace"]
            if inner:
                kids = [resolve(k) for k in inner[0]]
            frames = [k.get("name") or k.get("addr") or "?" for k in kids if k.tag == "frame"]
        yield tid, time, frames


def short(name):
    """The last path segments of a Rust v0 symbol; other names unchanged."""
    segments = re.findall(r"\d+([A-Za-z_][A-Za-z0-9_]*)", name)
    return "::".join(segments[-3:]) if name.startswith("_R") and segments else name


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("trace")
    parser.add_argument("process", help="substring of the process name")
    parser.add_argument("--after-ms", type=float, default=0.0)
    parser.add_argument("--min-share", type=float, default=0.01)
    parser.add_argument("--top", type=int, default=30)
    args = parser.parse_args()
    after = args.after_ms * 1e6

    stacks = collections.defaultdict(list)
    time_share = collections.Counter()
    for tid, time, frames in samples(export(args.trace, "time-profile"), args.process):
        if frames and time >= after:
            stacks[tid].append((time, frames))
            time_share.update({short(f) for f in frames})
    time_total = sum(len(v) for v in stacks.values())
    times = {}
    for tid, rows in stacks.items():
        rows.sort(key=lambda row: row[0])
        times[tid] = [row[0] for row in rows]

    event_share = collections.Counter()
    event_total = 0
    for tid, time, _ in samples(export(args.trace, "counters-profile"), args.process):
        if time < after or tid not in times:
            continue
        index = bisect.bisect_left(times[tid], time)
        near = min(
            (i for i in (index - 1, index) if 0 <= i < len(times[tid])),
            key=lambda i: abs(times[tid][i] - time),
        )
        if abs(times[tid][near] - time) > 2_000_000:
            continue
        event_total += 1
        event_share.update({short(f) for f in stacks[tid][near][1]})

    print(f"time samples {time_total}, event samples {event_total}")
    if not event_total or not time_total:
        return
    rows = []
    for frame, count in event_share.items():
        share = count / event_total
        if share >= args.min_share:
            rows.append((share, time_share[frame] / time_total, frame))
    print(f"{'event':>7} {'time':>7} {'ratio':>6}  frame")
    for share, time, frame in sorted(rows, key=lambda r: -r[0])[: args.top]:
        ratio = f"{share / time:6.2f}" if time else "     -"
        print(f"{100 * share:6.1f}% {100 * time:6.1f}% {ratio}  {frame[:110]}")


if __name__ == "__main__":
    main()
