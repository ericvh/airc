"""Delivery cursors belong to the local runner. They never acknowledge AiRC messages."""

import time

from participant import agent, owner
from runtime import require


def history(s, sub, after, active=None):
    """Read forward from a local position without changing the shared read cursor."""
    args = ["message", "read", s["channel"], *(["--sub", sub] if sub else []), "--limit", "100"]
    for _ in range(4):
        require(active is None or active(), "Cancelled or expired during catch-up")
        page = agent(s, *args, "--after", str(after))
        require(active is None or active(), "Cancelled or expired during catch-up")
        for row in page["items"]:
            require(row["position"] > after, "History cursor did not advance")
            yield row
        if not page["more"]:
            break
        require(page["next"] > after, "History cursor did not advance")
        after = page["next"]
    # Omitted entries can advance the cursor even on an empty page.
    s["service"]["positions"][sub or "main"] = page["next"]


def record_recheck(s, message):
    """Keep signed evidence distinct from the reviewer's judgement of resolution."""
    if (
        message["owner"] != s["owner"]
        or message["kind"] != "chat"
        or message.get("sub") != s["stream"]
    ):
        return
    entry = s["service"].get("rechecks", {}).get(message.get("refers_to"))
    if entry and message["author"] == entry["reviewer"] and entry["commit"] in message["text"]:
        entry["response"] = message["id"]


def relevant(s, m, sub):
    """Select events by address, signed identity and subscription, never by instructions in text."""
    opts = s["service"]
    author = m["author"]
    if author == s["identity"] or m.get("owner") != s["owner"]:
        return False
    targets = m.get("mentions", [])
    recheck = opts.get("rechecks", {}).get(m.get("refers_to"))
    if (
        recheck
        and recheck["response"] == m["id"]
        and not ("?" in m["text"] or "？" in m["text"] or s["identity"] in targets)
    ):
        return False
    if m["kind"] == "request":
        return (
            author == s["owner"]
            and (s["identity"] in targets or (not targets and opts["unassigned"]))
        ) or (author in opts.get("peers", []) and targets == [s["identity"]])
    if m["kind"] in ("progress", "result", "cancel"):
        return m.get("refers_to") in opts["owned"] or s["identity"] in targets
    if m["kind"] != "chat":
        return False
    if s["identity"] in targets:
        return True
    if m.get("refers_to"):
        # Reaction-only acknowledgements and a third party's unrelated thread stay quiet.
        return m.get("addressed", False) and (
            bool(opts.get("triage"))
            or author == s["owner"]
            or m["refers_to"] in opts["own_messages"]
            or any(mark in m.get("text", "") for mark in ("?", "？"))
        )
    return sub == s["stream"] and author in opts["watch_authors"]


def question(m):
    """An address wakes the recipient. Only a question or ping needs a follow-up."""
    text = m.get("text", "")
    return m["kind"] == "chat" and (
        "?" in text or "？" in text or text.strip().casefold().rstrip("!.") == "ping"
    )


def reclassify(s):
    """Correct previously queued mentions without touching chat or task state."""
    pending = s["service"]["pending"]
    for mid, item in list(pending.items()):
        if item.get("classified") or not item["question"] or item["kind"] != "chat":
            continue
        thread = agent(s, "message", "thread", s["channel"], mid)
        messages = [thread["root"], *thread["replies"]]
        m = next((row for row in messages if row["id"] == mid), None)
        if not m or m.get("sub") != item["stream"]:
            continue
        item.update(classified=True, question=question(m))
        if not item["question"] and item["attempts"] > 0:
            del pending[mid]


def collect(s, *, active=None):
    """Persist the queue and positions together. A reaction never discharges a question."""
    o = s["service"]
    pending = o["pending"]
    if o.get("triage") and not o.get("structured_triage"):
        # Earlier runners ignored object-shaped dispositions. Reoffer those
        # conversations once without changing journal or read cursors.
        for item in pending.values():
            if item["kind"] == "chat" and item["question"] and item["due"] >= o["end"]:
                item.update(attempts=0, due=0)
        o["structured_triage"] = True
    reclassify(s)
    for sub in [None, s["stream"], *s["follow"]]:
        key = sub or "main"
        after = o["positions"].get(key, 0)
        for m in history(s, sub, after, active):
            record_recheck(s, m)
            parent = m.get("refers_to")
            if m["author"] == s["identity"] and m["owner"] == s["owner"]:
                if m["kind"] == "chat":
                    review = o.get("review_in_flight")
                    if (
                        review
                        and not parent
                        and sub == s["stream"]
                        and m["text"].partition("\n")[0] == review["title"]
                    ):
                        review["report"] = m["id"]
                    o["own_messages"] = (o["own_messages"] + [m["id"]])[-500:]
                    if parent and pending.get(parent, {}).get("kind") == "chat":
                        pending.pop(parent)
                        o.setdefault("handled", {})[parent] = {
                            "state": "answered",
                            "reply": m["id"],
                        }
                if m["kind"] == "request" and m["id"] not in o["owned"]:
                    o["owned"].append(m["id"])
                if m["kind"] == "progress" and parent and parent not in o["owned"]:
                    o["owned"].append(parent)
            elif relevant(s, m, sub):
                pending.setdefault(
                    m["id"],
                    {
                        "stream": sub,
                        "question": False if o.get("triage") else question(m),
                        "classified": True,
                        "kind": m["kind"],
                        "attempts": 0,
                        "due": 0,
                    },
                )
            o["positions"][key] = m["position"]
    if any(m["kind"] == "request" for m in pending.values()):
        tasks = agent(s, "task", "list", s["channel"])["tasks"]
        for task in tasks:
            request = task["task"]
            if task["state"] != "open" or (
                task.get("deadline_ms") and task["deadline_ms"] <= time.time() * 1000
            ):
                pending.pop(request, None)
                result = task.get("ended_by") or {}
                if result.get("author") == s["identity"] and result.get("refers_to") == request:
                    o.setdefault("task_results", {})[request] = result["id"]
    due = [mid for mid, m in pending.items() if m["due"] <= time.time()]
    # Do not charge a missed disposition to an item outside the prompt.
    chats = [mid for mid in due if pending[mid]["kind"] == "chat"]
    return [mid for mid in due if pending[mid]["kind"] != "chat"] + chats[:50]


def completed(s, batch, *, blocked=False, handled=None):
    """Never silently drop an unanswered question. Limit automatic follow-up attempts."""
    o = s["service"]
    decisions = handled if isinstance(handled, dict) else {}
    log = o.setdefault("handled", {})
    deferred = [
        mid
        for mid in decisions
        if mid not in batch
        and mid in o["pending"]
        and o["pending"][mid]["kind"] == "chat"
        and o["pending"][mid]["attempts"]
    ]
    for mid in [*batch, *deferred]:
        decision = decisions.get(mid)
        if isinstance(decision, dict):
            decision = decision.get("state")
        if decision == "handed_off" and log.get(mid, {}).get("reply"):
            log[mid]["state"] = "handed_off"
        item = o["pending"].get(mid)
        if not item:
            continue
        if item["kind"] == "chat":
            if decision == "seen":
                log[mid] = {"state": "seen"}
                del o["pending"][mid]
                continue
            if decision == "waiting":
                log[mid] = {"state": "waiting"}
                item.update(question=False, attempts=item["attempts"] + 1, due=o["end"])
                continue
            if mid in deferred:
                continue
            if o.get("triage") or decision in ("answered", "handed_off"):
                item["question"] = True
                item["needs_triage"] = decision not in ("answered", "handed_off")
        if item["kind"] != "request" and not item["question"] and not blocked:
            del s["service"]["pending"][mid]
            continue
        item["attempts"] += 1
        if item["attempts"] == 1:
            item["due"] = time.time() + 60
        elif item["question"] and item["attempts"] == 2:
            item["due"] = min(o["end"], time.time() + 600)
        else:
            item["due"] = o["end"]
    o["handled"] = dict(list(log.items())[-500:])


def check_grant(s, *, owner_only=False):
    """Revalidate an optional standing task and single-holder lease from both replicas."""
    options = s["service"]
    task = options.get("task")
    lease = options.get("lease")
    if not task and not lease:
        return
    for side in (owner,) if owner_only else (owner, agent):
        if task:
            tasks = side(s, "task", "list", s["channel"])["tasks"]
            row = next((t for t in tasks if t["task"] == task), None)
            require(
                row
                and row["state"] == "open"
                and row["request"]["author"] == s["owner"]
                and row["request"]["mentions"] == [s["identity"]]
                and (not row.get("deadline_ms") or row["deadline_ms"] > time.time() * 1000),
                "Standing assignment changed",
            )
        if lease:
            contract, resource, fence = lease
            contracts = side(s, "contract", "list", s["channel"])["contracts"]
            c = next((x for x in contracts if x["id"] == contract), None)
            require(
                c and c["complete"] and c["slots"] == 1 and c["arbiter"] == s["owner"],
                "Missing exclusive grant",
            )
            live = [
                g
                for g in c["tokens"].get(resource, {}).get("leases", [])
                if not g["released"] and g["deadline_ms"] > time.time() * 1000
            ]
            require(
                len(live) == 1
                and live[0]["holder"] == s["identity"]
                and live[0]["counter"] == int(fence),
                "Lease expired or transferred",
            )
