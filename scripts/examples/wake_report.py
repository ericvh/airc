"""Summarize airc_shared_wake.py logs as the four metrics of issue #31 (Python 3.11+).

    python3 wake_report.py [--state-dir DIR] [--json] LOG...
    python3 wake_report.py --combine REPORT.json...

Give one log per session. Channel history comes from the local AiRC daemon of
DIR, which must hold the watched channels. Metrics, per session and in total:

- person turns: turns the log saw start that no signal started. Each one is a
  manual intervention or other work the person did in the session.
- response time: from the launcher's first observation of an arrival to the
  session identity's next entry in the same channel. Both times come from the
  receiving machine's clock. AiRC does not link a reply to the message it
  answers, so this is the next entry, whatever it answers.
- sent to response: from the arrival's send time to that same entry. It adds
  transport, sync and the launcher's polling, and any difference between the
  sender's and the receiver's clocks.
- round trip: from the session identity's own message that mentions another
  member to that member's next entry in the same channel, as this daemon
  recorded its arrival. Both times come from this machine's clock. An entry
  without a recorded arrival (from a daemon before API field `arrived_ms`) is
  counted in round_trips_unavailable.
- tokens: total tokens of turns that a signal started, and of other turns.
  Codex reports a cumulative total per thread, so a turn's usage is the rise
  over the previous total seen on the same connection. A turn whose first
  update has no such baseline (the first after binding or a reconnect, or one
  after the total fell) is counted as missing, not as zero, and so is a
  started turn with no update.
- empty wake-ups: signalled turns during which the identity wrote no entry in a
  watched channel. Acknowledgements and reads are not visible here.

`--json` also lists each response and round trip by message and reply.
`--combine` joins the JSON reports of several machines: where one machine's
round trip and another's response name the same message and reply, the
difference is the delivery time of the message and of its reply, each
measured on one clock, so clock differences between machines cancel out.
"""

import argparse
import json
import statistics
import sys
from collections import defaultdict

from airc_shared_wake import airc


def history(args, channel):
    """Every main-stream entry of a channel, oldest first."""
    entries, before = [], []
    while True:
        result = airc(args, "message", "history", channel, "--limit", "100", *before)
        items = result["items"]
        entries = items + entries
        if not result.get("older") or not items:
            return entries
        before = ["--before", str(items[0]["position"])]


def spread(name, seconds):
    """Median and maximum of `seconds`, or None for both when it is empty."""
    return {f"{name}_median_s": round(statistics.median(seconds), 1) if seconds else None,
            f"{name}_max_s": round(max(seconds), 1) if seconds else None}


def session(events, read):
    """Metrics of one session's log. `read(channel)` returns its entries."""
    binds = [e for e in events if e["event"] == "bind"]
    if not binds:
        return None
    identity = binds[-1]["identity"]
    channels = {channel for b in binds for channel, _ in b["sources"]}
    threads = {b["thread"] for b in binds}
    signalled = {e["turn"] for e in events if e["event"] == "signal" and e.get("turn")}
    started = {e["turn"]: e["t"] for e in events if e["event"] == "turn/started"}
    completed = {e["turn"]: e["t"] for e in events if e["event"] == "turn/completed"}

    tokens, uncovered = defaultdict(int), set()
    baseline = {}
    for e in events:
        if e["event"] in ("bind", "disconnected", "unbound"):
            # A new connection starts a new counter epoch.
            baseline.clear()
        elif e["event"] == "tokens":
            before = baseline.get(e["thread"])
            if before is None or e["total"] < before:
                uncovered.add(e["turn"])
            else:
                tokens[e["turn"]] += e["total"] - before
            baseline[e["thread"]] = e["total"]
    seen = set(started) | set(tokens) | uncovered
    measured = set(tokens) - uncovered

    entries = {channel: read(channel) for channel in sorted(channels)}
    by_id = {item["id"]: (channel, item) for channel, items in entries.items() for item in items}
    mine = sorted(item["timestamp_ms"] for items in entries.values() for item in items
                  if item["author"] == identity)

    responses, sent_to_responses, unanswered = [], [], 0
    arrivals = {}
    for e in events:
        if e["event"] == "arrival":
            arrivals.setdefault(e["message"], e)
    for message, e in arrivals.items():
        if message not in by_id:
            continue
        channel, item = by_id[message]
        observed = e["t"] * 1000
        reply = next((x for x in entries[channel]
                      if x["author"] == identity and x["timestamp_ms"] > observed), None)
        if reply is None:
            unanswered += 1
        else:
            responses.append({"message": message, "reply": reply["id"],
                              "s": (reply["timestamp_ms"] - observed) / 1000})
            sent_to_responses.append((reply["timestamp_ms"] - item["timestamp_ms"]) / 1000)

    round_trips, round_trips_unavailable = [], 0
    for items in entries.values():
        for index, item in enumerate(items):
            if item["author"] != identity:
                continue
            for member in set(item.get("mentions", [])) - {identity}:
                reply = next((x for x in items[index + 1:] if x["author"] == member), None)
                if reply is None:
                    continue
                if reply.get("arrived_ms") is None:
                    round_trips_unavailable += 1
                    continue
                round_trips.append({"message": item["id"], "reply": reply["id"],
                                    "s": (reply["arrived_ms"] - item["timestamp_ms"]) / 1000})

    empty = 0
    for turn in signalled:
        begin, end = started.get(turn), completed.get(turn)
        if begin is None or end is None:
            continue
        if not any(begin * 1000 <= t <= end * 1000 for t in mine):
            empty += 1

    return {
        "identity": identity,
        "threads": sorted(threads),
        "codex": sorted({b.get("codex") for b in binds}),
        "arrivals": len(arrivals),
        "signals": len(signalled),
        "held": sum(1 for e in events if e["event"] == "held"),
        "person_turns": sum(1 for turn in started if turn not in signalled),
        "responses": len(responses),
        "unanswered": unanswered,
        **spread("response", [r["s"] for r in responses]),
        **spread("sent_to_response", sent_to_responses),
        "round_trips": len(round_trips),
        "round_trips_unavailable": round_trips_unavailable,
        **spread("round_trip", [r["s"] for r in round_trips]),
        "signalled_tokens": sum(tokens[t] for t in seen & signalled & measured),
        "signalled_tokens_missing": len((seen & signalled) - measured),
        "other_tokens": sum(tokens[t] for t in (seen - signalled) & measured),
        "other_tokens_missing": len(seen - signalled - measured),
        "empty_wakeups": empty,
        "reconnects": sum(1 for e in events if e["event"] in ("disconnected", "unbound")),
        "response_list": responses,
        "round_trip_list": round_trips,
    }


def combine(rows):
    """Delivery times from the round trips and responses of several reports.

    A delivery time is a round trip on the sender's clock less the
    receiver's response on its own clock, for the same message and reply.
    """
    responses = {(r["message"], r["reply"]): r["s"]
                 for row in rows for r in row["response_list"]}
    deliveries, unmatched = [], 0
    for row in rows:
        for trip in row["round_trip_list"]:
            response = responses.get((trip["message"], trip["reply"]))
            if response is None:
                unmatched += 1
            else:
                deliveries.append(trip["s"] - response)
    return {"deliveries": len(deliveries), "round_trips_unmatched": unmatched,
            **spread("delivery", deliveries)}


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("logs", nargs="+", metavar="LOG")
    parser.add_argument("--combine", action="store_true",
                        help="join the --json reports given as LOG arguments")
    parser.add_argument("--state-dir")
    parser.add_argument("--airc", default="airc")
    parser.add_argument("--json", action="store_true")
    args = parser.parse_args()
    if args.combine:
        rows = []
        for path in args.logs:
            with open(path) as file:
                rows += json.load(file)
        print(json.dumps(combine(rows), indent=1))
        return
    cache = {}

    def read(channel):
        if channel not in cache:
            cache[channel] = history(args, channel)
        return cache[channel]

    rows = []
    for path in args.logs:
        with open(path) as file:
            events = [json.loads(line) for line in file if line.strip()]
        row = session(events, read)
        if row is None:
            print(f"{path}: no bind event", file=sys.stderr)
            continue
        rows.append({"log": path, **row})
    if args.json:
        print(json.dumps(rows, indent=1))
        return
    keys = ["arrivals", "signals", "held", "person_turns", "responses", "unanswered",
            "response_median_s", "response_max_s", "sent_to_response_median_s",
            "sent_to_response_max_s", "round_trips", "round_trips_unavailable",
            "round_trip_median_s", "round_trip_max_s", "signalled_tokens", "signalled_tokens_missing",
            "other_tokens", "other_tokens_missing", "empty_wakeups", "reconnects"]
    for row in rows:
        print(f"{row['log']}  identity {row['identity'][:16]}…  {', '.join(map(str, row['codex']))}")
        for key in keys:
            print(f"  {key:<26} {row[key]}")
    totals = {k: sum(r[k] for r in rows) for k in keys
              if all(isinstance(r[k], int) for r in rows) and "_s" not in k}
    print("total  " + "  ".join(f"{k}={v}" for k, v in totals.items()))


if __name__ == "__main__":
    main()
