"""One-way migration of a running ADR 0081 trial, at a verified turn boundary."""

import hashlib
import json
import os
import time
from pathlib import Path
from types import SimpleNamespace

import participant as p
import runtime as r
import service
import wake

ROLES = ("contributor", "reviewer", "remediator", "developer")


def arguments(commands, name):
    cmd = commands.add_parser("handover", help="Transfer one legacy trial at an idle checkpoint")
    cmd.add_argument("name", type=name)
    group = cmd.add_mutually_exclusive_group(required=True)
    group.add_argument("--from-trial", type=name, metavar="OLD")
    group.add_argument("--stop-previous", action="store_true")
    group.add_argument("--approve", choices=["codex"])
    cmd.add_argument("--brief", type=Path)
    cmd.add_argument(
        "--after-reboot",
        action="store_true",
        help="Recover an interrupted trial after verified engine shutdown",
    )
    cmd.add_argument(
        "--shutdown-marker-ns",
        type=int,
        help="Exact timestamp of a verified legacy contributor shutdown marker",
    )
    cmd.add_argument("--watch-author", type=name)
    cmd.add_argument("--read-channel")
    cmd.add_argument("--task-id")
    cmd.add_argument("--lease", nargs=3)
    cmd.add_argument("--review-cursors", type=Path)


def fingerprint(s):
    # The legacy process can change phase while obeying a stop request.
    data = {k: v for k, v in s.items() if k not in ("phase", "run_deadline", "disk_pressure_since")}
    return hashlib.sha256(json.dumps(data, sort_keys=True).encode()).hexdigest()


def volumes(s, *, offline=False):
    pins = {}
    for suffix in ("state", "work", "build", "codex"):
        name = s["name"] + "-" + suffix
        info = r.owned(s, "volume", name)
        r.require(
            info["Driver"] == "local" and not info.get("Options"), "Expected local trial volume"
        )
        users = set(
            r.docker(
                "ps", "-a", "--filter", "volume=" + name, "--format", "{{.Names}}"
            ).splitlines()
        )
        expected = {"state": ["node"], "codex": ["dev"]}.get(
            suffix, ["dev", "worker"] if r.coding(s) else ["dev"]
        )
        r.require(
            users == (set() if offline else {s["name"] + "-" + k for k in expected}),
            "Unexpected volume attachment",
        )
        pins[suffix] = info["CreatedAt"]
    return pins


def validate(s, *, reboot=False):
    from launch import SCOPE

    t = s.get("trial", {})
    role = t.get("role")
    r.require(
        role in ROLES
        and s["phase"] == ("interrupted" if reboot else "trial_waiting")
        and s["used"]
        and not s.get("service")
        and not s["fixture"]
        and not s.get("helper")
        and not s.get("tree"),
        "Expected a live idle trial",
    )
    r.require(
        s["scope"] == SCOPE and s["host"] == "codex" and s["destinations"] == r.PROVIDERS["codex"],
        "Changed scope",
    )
    r.require(
        time.time() < t["end"] == s["deadline"]
        and (s["run_deadline"] <= t["end"] if reboot else s["run_deadline"] == t["end"]),
        "Expired or changed trial",
    )
    r.require(
        s.get("delivery") in (None, "verified")
        and (not s.get("delivery") or s.get("commit") == s["base"]),
        "Unresolved publication",
    )
    r.require(
        r.coding(s) == (role != "reviewer")
        and s.get("push_target") == ("master" if s["push_approved"] else None)
        and (not s["push_approved"] or role in ("developer", "remediator")),
        "Unexpected trial grant",
    )
    return role


def checkpoint(s):
    r.require(r.checkpoint(s) == s["checkpoint"], "Trial checkout changed")
    saved = s["service"].get("retained")
    if saved:
        r.require(
            r.worker(s, "git", "rev-parse", "refs/heads/" + saved) == s["service"]["retained_head"],
            "Missing retained work",
        )


def marker(src):
    f = src / "cancel"
    return f.stat().st_mtime_ns if f.exists() else None


def verify_shutdown(s):
    for suffix, key in (
        ("node", "daemon"),
        ("proxy", "proxy"),
        ("dev", "development"),
        ("worker", "development"),
    ):
        if suffix == "worker" and not r.coding(s):
            continue
        info = r.owned(s, "container", s["name"] + "-" + suffix)
        state = info["State"]
        r.require(
            info["Image"] == s["images"][key]
            and not state["Running"]
            and state["ExitCode"] == 255
            and state["Status"] == "exited",
            "Expected interrupted containers from the previous boot",
        )
    return volumes(s)


def offline(d, args):
    src = d.parent / args.from_trial
    r.require(d != src and not (d / "record.json").exists(), "Choose an unused successor")
    with r.locked(src):
        s = r.load(src)
        role = validate(s, reboot=True)
        r.require(
            marker(src) == args.shutdown_marker_ns
            and (not args.shutdown_marker_ns or role == "contributor"),
            "Trial stopped independently",
        )
        r.require(
            p.membership(s) and p.owner(s, "daemon", "status")["identity"] == s["owner"],
            "Changed owner or grant",
        )
        proof = d / "shutdown"
        if (proof / "record.json").exists():
            checked = r.load(proof)
            r.require(
                checked["seal"] == fingerprint(s)
                and checked["origin"] == src.name
                and checked["marker"] == args.shutdown_marker_ns,
                "Interrupted assignment changed",
            )
            pins = checked["pins"]
            r.require(
                not r.docker("ps", "-q", "--filter", "label=" + r.LABEL + "=" + s["uid"]),
                "Unexpected live trial",
            )
        else:
            pins = verify_shutdown(s)
            proof.mkdir(exist_ok=True)
            r.save(
                proof,
                {
                    "version": 2,
                    "name": s["name"],
                    "seal": fingerprint(s),
                    "pins": pins,
                    "origin": src.name,
                    "marker": args.shutdown_marker_ns,
                },
            )
        r.require(
            not (d / "cancel").exists() and marker(src) == args.shutdown_marker_ns, "Cancelled"
        )
        r.stop(s)
        try:
            r.require(volumes(s, offline=True) == pins, "Changed offline resources")
            p.start_node(s)
            r.start_dev(s, online=False)
            stage(d, args, reboot=True)
        finally:
            r.stop(s)


def stage(d, args, *, reboot=False):
    src = d.parent / args.from_trial
    r.require(
        d != src and not (d / "record.json").exists() and (reboot or not (src / "cancel").exists()),
        "Unavailable handover",
    )
    s = r.load(src)
    role = validate(s, reboot=reboot)
    seal = fingerprint(s)
    p.verify_assignment(s)
    r.require(p.owner(s, "daemon", "status")["identity"] == s["owner"], "Owner mismatch")
    r.dev(s, "codex", "login", "status")
    r.require(args.brief, "Supply the approved role brief")
    brief = args.brief.read_text().strip()
    r.require(0 < len(brief) <= 8192, "Invalid brief")
    pins = volumes(s)
    for suffix, key in (
        ("node", "daemon"),
        ("dev", "development"),
        ("proxy", "proxy"),
        ("worker", "development"),
    ):
        if (suffix == "proxy" and reboot) or (suffix == "worker" and not r.coding(s)):
            continue
        info = r.owned(s, "container", s["name"] + "-" + suffix)
        r.require(
            info["State"]["Running"] and info["Image"] == s["images"][key],
            "Changed trial container",
        )
    t = s["trial"]
    retained = t.get("retained")
    if retained:
        r.require(
            retained["ref"] == "codex/retained-" + retained["tip"]
            and retained["base"] == s["base"],
            "Unexpected retained ref",
        )
    r.require(
        (role == "developer") == bool(args.task_id and args.lease),
        "Check roadmap task and exclusive lease",
    )
    r.require((role == "remediator") == bool(args.watch_author), "Check reviewer identity")
    r.require((role == "reviewer") == bool(args.review_cursors), "Check review cursors")
    if args.read_channel:
        r.require(
            role == "remediator"
            and any(
                c["channel"] == args.read_channel
                and c["kind"] == "direct"
                and c.get("peer") == s["owner"]
                and c["member"]
                for c in p.agent(s, "channel", "list")["channels"]
            ),
            "Expected the authorised owner conversation",
        )
    patterns = p.agent(s, "subchannel", "subscriptions", s["channel"])["patterns"]
    r.require(s["stream"] in patterns, "Missing primary subscription")
    s["follow"] = [v for v in s["streams"].values() if v != s["stream"] and v in patterns]
    if "codex" not in s["volumes"]:
        s["volumes"].append("codex")
    s.update(handover=brief, minutes=min(s["minutes"], 12 if role == "reviewer" else 25))
    opts = SimpleNamespace(
        approve="codex",
        for_minutes=720,
        push_master=s["push_approved"],
        watch_pushes="master" if role == "reviewer" else None,
        continuous=role == "developer",
        unassigned=role == "contributor",
        watch_author=[args.watch_author] if args.watch_author else [],
        read_channel=[args.read_channel] if args.read_channel else [],
        task_id=args.task_id,
        lease=args.lease,
    )
    service.configure(d, s, opts, transfer=True)
    o = s["service"]
    r.require(o["end"] == t["end"], "Changed trial deadline")
    if retained:
        o.update(retained=retained["ref"], retained_head=retained["tip"])
    if args.review_cursors:
        cursors = json.loads(args.review_cursors.read_text())
        r.require(
            "master" in cursors and all(service.valid_ref(k, v) for k, v in cursors.items()),
            "Invalid reviewed heads",
        )
        o.update(refs=cursors, observed=cursors["master"])
    checkpoint(s)
    # Reconstruct open requests, questions and report evidence independently of acknowledgements.
    wake.collect(s, active=lambda: service.live(d, s))
    s["transfer"] = {
        "origin": src.name,
        "seal": seal,
        "pins": pins,
        "role": role,
        "turns": t["turns"],
    }
    s["phase"] = "handover_pending"
    del s["trial"]
    current = r.load(src)
    validate(current, reboot=reboot)
    if reboot:
        s["transfer"].update(reboot=True, shutdown_marker=args.shutdown_marker_ns)
    r.require(
        fingerprint(current) == seal
        and marker(src) == (args.shutdown_marker_ns if reboot else None),
        "Trial advanced, stage again",
    )
    r.save(d, s)
    print(
        "Verified interrupted trial" if reboot else "Verified idle trial",
        role,
        "with",
        len(o["pending"]),
        "pending entries",
    )


def stop_previous(d, s, src):
    old = r.load(src)
    validate(old)
    r.require(fingerprint(old) == s["transfer"]["seal"], "Trial advanced, stage again")
    marker = d / "stop-previous"
    marker.touch(exist_ok=False)
    os.link(marker, src / "cancel")


def release(d, s, src):
    with r.locked(src):
        previous = r.load(src)
        transfer = s["transfer"]
        if transfer.get("reboot"):
            validate(previous, reboot=True)
            r.require(marker(src) == transfer["shutdown_marker"], "Cancellation changed")
        else:
            r.require((d / "stop-previous").samefile(src / "cancel"), "Not a requested handover")
        r.require(
            previous["phase"] in ("completed", "interrupted")
            and fingerprint(previous) == transfer["seal"],
            "Trial has not stopped at the staged checkpoint",
        )
        r.require(volumes(s, offline=True) == transfer["pins"], "Changed trial volumes")
        r.require(p.membership(s), "Membership revoked")
        wake.check_grant(s, owner_only=True)
        r.require(service.live(d, s), "Handover expired")
        # Preserve v1 readability for other roles under the legacy deadline guard.
        raw = json.loads((src / "record.json").read_text())
        raw.pop("trial")
        raw.update(phase="transferred", successor=d.name)
        os.link(src / "record.json", src / "record.before-transfer.json")
        r.save(src, raw)
        s["phase"] = "interrupted"
        r.save(d, s)


def run(d, args):
    if args.from_trial:
        return offline(d, args) if args.after_reboot else stage(d, args)
    s = r.load(d)
    r.require(s["phase"] == "handover_pending" and service.live(d, s), "No live staged handover")
    src = d.parent / s["transfer"]["origin"]
    if args.stop_previous:
        return stop_previous(d, s, src)
    r.require(args.approve == "codex", "Expected an explicit transfer")
    release(d, s, src)
    service.serve(d, s, args)
