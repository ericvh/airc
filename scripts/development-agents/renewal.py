"""Extend a stopped assignment only with a new local operator grant."""

import json
import time

import coordination
import handover
import participant as p
import runtime as r
import wake


def offline(s, *args):
    return json.loads(
        r.container(
            s,
            "init",
            "daemon",
            "--network=none",
            r.mount(s, "state"),
            command=["airc", "--state-dir", "/state", "--json", "--no-input", *args],
        )
    )["result"]


def renew_identity(s, until):
    current = offline(s, "identity", "show")
    p.check_identity(s, current)
    if s.get("delegated_until", 0) >= until:
        return
    claim = p.owner(
        s,
        "identity",
        "delegate",
        current["contact"],
        "--kind",
        "agent",
        "--expires-days",
        "1",
        "--channel",
        s["channel"],
    )
    r.require(
        claim["subject"] == s["identity"] and claim["not_after_ms"] >= until * 1000,
        "Delegation does not cover the approved interval",
    )
    p.check_identity(s, offline(s, "identity", "adopt", claim["delegation"]))
    s["delegated_until"] = claim["not_after_ms"] / 1000


def reacquire(s):
    """Restore an exclusive standing assignment without displacing a new holder."""
    o = s["service"]
    if not o.get("lease"):
        return
    contract, resource, _ = o["lease"]

    def read():
        c = next(
            (
                item
                for item in p.owner(s, "contract", "list", s["channel"])["contracts"]
                if item["id"] == contract
            ),
            None,
        )
        r.require(
            c
            and c["arbiter"] == s["owner"]
            and c["complete"]
            and c["slots"] == 1
            and c["arbiter_present"],
            "Standing contract unavailable",
        )
        return c["tokens"].get(resource, {"leases": [], "waiting": []})

    def held():
        return next(
            (
                x
                for x in read()["leases"]
                if x["holder"] == s["identity"]
                and not x["released"]
                and x["deadline_ms"] > time.time() * 1000
            ),
            None,
        )

    grant = held()
    if not grant:
        state = read()
        r.require(
            not state["leases"]
            and not any(w["identity"] != s["identity"] for w in state["waiting"]),
            "Standing assignment has another claimant",
        )
        if not state["waiting"]:
            p.agent(
                s,
                "lease",
                "request",
                s["channel"],
                contract,
                resource,
                "--idem",
                coordination.key(s["uid"], contract, resource, str(o["end"])),
            )
        grant = r.wait_for(held, seconds=35)
    r.require(grant["deadline_ms"] >= o["end"] * 1000, "Standing lease ends before this extension")
    o["lease"] = [contract, resource, str(grant["counter"])]


def extend(d, s, args):
    from launch import SCOPE

    o = s["service"]
    until = args.until
    now = time.time()
    r.require(
        args.approve == s["host"] == "codex"
        and s["scope"] == SCOPE
        and s["destinations"] == r.PROVIDERS["codex"]
        and not s["fixture"]
        and not s.get("helper")
        and s["phase"] in ("completed", "interrupted")
        and s.get("delivery") != "pending"
        and not (d / "cancel").exists()
        and o["end"] <= now < until <= now + 86400,
        "Expected an expired, uncancelled Codex assignment and a new deadline within one day",
    )
    pins = handover.volumes(s, offline=True)
    reference = s.get("volume_pins") or s.get("transfer", {}).get("pins")
    r.require(not reference or pins == reference, "Assignment volumes changed")
    r.require(
        p.owner(s, "daemon", "status")["identity"] == s["owner"] and p.membership(s),
        "Owner or group membership changed",
    )
    brief = args.handover.read_text().strip()
    r.require(0 < len(brief.encode()) <= 8192, "Expected a bounded handover")
    previous = o["end"]
    o.setdefault("extensions", []).append(
        {"previous": previous, "until": until, "approved_at": int(now)}
    )
    s.update(
        deadline=until,
        run_deadline=until,
        read_channels=[],
        volume_pins=pins,
        handover=brief,
        phase="interrupted",
    )
    o.update(end=until, blocked_until=0, poll_at=0)
    o.pop("status", None)
    if o.get("task"):
        wake.check_grant(dict(s, service=dict(o, lease=None)), owner_only=True)
    try:
        r.start_dev(s, online=False)
        checkpoint = r.checkpoint(s)
        r.require(o.get("in_turn") or checkpoint == s["checkpoint"], "Saved checkout changed")
        if o.get("retained"):
            r.require(
                r.worker(s, "git", "rev-parse", "refs/heads/" + o["retained"])
                == o["retained"].split("retained-")[-1],
                "Unverified retained ref",
            )
        r.dev(s, "codex", "login", "status")
        renew_identity(s, until)
        p.start_node(s)
        r.wait_for(lambda: p.membership(s, p.agent))
        reacquire(s)
        r.wait_for(lambda: wake.check_grant(s) is None, seconds=30)
        coordination.provision(s)
        r.require(not (d / "cancel").exists() and time.time() < until, "Cancelled or expired")
        s["checkpoint"] = checkpoint
        o["recovery_snapshot"] = {
            "head": r.worker(s, "git", "rev-parse", "HEAD"),
            "dirty": bool(r.worker(s, "git", "status", "--porcelain")),
        }
        r.save(d, s)
    finally:
        r.stop(s)
