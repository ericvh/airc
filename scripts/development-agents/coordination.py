"""Same-owner cooperation through ordinary AiRC tasks and arbiter contracts."""

import hashlib
import time

import participant as p
import runtime as r

TARGET = "hugoferreira/airc:master"
LEASE_TOOLS = {"request_lease", "renew_lease", "release_lease"}


def key(*parts):
    return hashlib.sha256("/".join(parts).encode()).hexdigest()[:32]


def provision(s):
    """One contract per group and branch, shared across assignments."""
    o = s["service"]
    members = p.owner(s, "channel", "members", s["channel"])["members"]
    o["peers"] = [
        m["identity"]
        for m in members
        if m["owner"] == s["owner"]
        and m["kind"] == "agent"
        and m["role"] == "writer"
        and m["identity"] != s["identity"]
    ]
    if not s.get("push_approved"):
        return
    r.require(r.coding(s) and s["push_target"] == "master", "Invalid publication scope")
    result = p.owner(
        s,
        "contract",
        "declare",
        s["channel"],
        "AiRC master publication",
        "--arbiter",
        s["owner"],
        "--slots",
        "1",
        "--lease-ms",
        "600000",
        "--margin-ms",
        "5000",
        "--idem",
        key(s["channel"], TARGET, "publication-v1"),
    )
    o["publication_contract"] = result["id"]
    token(s, p.owner)


def token(s, side):
    contracts = side(s, "contract", "list", s["channel"])["contracts"]
    contract = next((c for c in contracts if c["id"] == s["service"]["publication_contract"]), None)
    r.require(
        contract
        and contract["complete"]
        and contract["arbiter_present"]
        and contract["arbiter"] == s["owner"]
        and contract["slots"] == 1
        and contract["lease_ms"] == 600000
        and contract["margin_ms"] == 5000,
        "Publication contract unavailable",
    )
    return contract["tokens"].get(TARGET, {"leases": [], "waiting": []})


def grant(s, side):
    active = [
        item
        for item in token(s, side)["leases"]
        if not item["released"] and item["deadline_ms"] > time.time() * 1000 + 5000
    ]
    if len(active) == 1 and active[0]["holder"] == s["identity"]:
        return active[0]


def current(s):
    """A queued request alone never grants permission to push."""
    left = grant(s, p.owner)
    if left:
        right = grant(s, p.agent)
        if right and (right["counter"], right["request"]) == (left["counter"], left["request"]):
            return left


def poll(s):
    """Wake a queued writer on grant, or when its request has expired."""
    o = s["service"]
    if not o.get("waiting_for_publication"):
        return False
    if current(s):
        return True
    state = token(s, p.owner)
    return not any(x["identity"] == s["identity"] for x in state["waiting"]) and not any(
        x["holder"] == s["identity"] and not x["released"] for x in state["leases"]
    )


def verify(s, fence):
    lease = current(s)
    return bool(
        lease and lease["counter"] == fence and lease["deadline_ms"] > time.time() * 1000 + 15000
    )


def release(s, item):
    """Only release this writer's recorded request, after verified publication."""
    request = item.get("lease_request")
    if request and not item.get("lease_released"):
        held = grant(s, p.owner)
        if held and held["request"] == request:
            p.agent(
                s,
                "lease",
                "release",
                s["channel"],
                s["service"]["publication_contract"],
                request,
                "--idem",
                key(request, "published"),
            )
        item["lease_released"] = True
