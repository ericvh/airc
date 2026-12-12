"""Cooperative suspension and supervised resumption of a single PR trial."""

import contextlib
import hashlib
import json
import re
import signal
import subprocess
import sys
import time

import coordination
import deploy
import handover
import participant as p
import renewal
import runtime as r
import wake


def arguments(commands, name):
    pause = commands.add_parser(
        "pause-trial", help="Pause and checkpoint every PR trial participant"
    )
    resume = commands.add_parser(
        "resume-trial", help="Supervise a paused PR trial until its original deadline"
    )
    for cmd in (pause, resume):
        cmd.add_argument("name", type=name, help="Integrator assignment name")
    resume.add_argument("--approve", choices=["pull-requests"], required=True)


def roster(d, s):
    t = s.get("pr_trial", {})
    r.require(
        s.get("integrator") and t.get("integrator") == d.name, "Expected the trial integrator"
    )
    names = [d.name, t["reviewer"], *t["writers"]]
    r.require(
        len(names) == len(set(names)) == len(set(t["uids"].values()))
        and set(names) == set(t["uids"])
        and all(re.fullmatch("[A-Za-z0-9-]{1,48}", n) for n in names)
        and all(re.fullmatch("[0-9a-f]{32}", uid) for uid in t["uids"].values())
        and s["uid"] == t["uids"][d.name],
        "Invalid trial roster",
    )
    return [d.parent / n for n in names]


def pending(s):
    """List unfinished effects without exposing conversation or checkout contents."""
    o = s["service"]
    effects = [k for k in ("in_turn", "review_in_flight", "submitting", "refreshing") if o.get(k)]
    if s.get("delivery") == "pending":
        effects.append("publication")
    for job in o.get("jobs", {}).values():
        if job.get("finishing") or job["state"] in ("testing", "publishing"):
            effects.append(
                f"PR {job['number']} " + ("receipt" if job.get("finishing") else job["state"])
            )
    return effects


def validate(path, s, leader):
    t = leader["pr_trial"]
    reviewer = path.name == t["reviewer"]
    integrator = path.name == t["integrator"]
    target = "master" if integrator else None if reviewer else "topic"
    r.require(
        s["pr_trial"] == t
        and s["uid"] == t["uids"][path.name]
        and s["name"] == "airc-dev-" + s["uid"][:16]
        and (s["owner"], s["owner_dir"], s["channel"])
        == (leader["owner"], leader["owner_dir"], leader["channel"])
        and bool(s.get("integrator")) == integrator
        and (s["identity"] == t["reviewer_id"]) == reviewer
        and bool(s["service"].get("review")) == reviewer
        and r.coding(s) != reviewer
        and s["push_target"] == target
        and s["push_approved"] == (target is not None)
        and bool(s["service"].get("publication_contract")) == integrator
        and s["host"] == "codex"
        and s["destinations"] == r.PROVIDERS["codex"]
        and not s["read_channels"]
        and not s.get("helper")
        and not s.get("fixture")
        and s["deadline"] == s["service"]["end"] == t["end"]
        and s["phase"] in ("interrupted", "prepared", "waiting")
        and not (path / "cancel").exists(),
        f"Check role, grant and stopped state for {path.name}",
    )


def pins(s):
    if not s.get("integrator"):
        result = handover.volumes(s, offline=True)
    else:
        result = {}
        for suffix in ("work", "state", "build"):
            name = s["name"] + "-" + suffix
            info = r.owned(s, "volume", name)
            r.require(
                info["Driver"] == "local"
                and not info.get("Options")
                and not r.docker("ps", "-aq", "--filter", "volume=" + name),
                "Expected idle local volume",
            )
            result[suffix] = info["CreatedAt"]
    r.require(s.get("volume_pins", result) == result, "Changed volume")
    return result


def snapshot(s):
    volumes = pins(s)
    checkout = r.checkpoint(s, offline=True)
    o = s["service"]
    if not s.get("integrator") and not any(
        o.get(k) for k in ("in_turn", "submitting", "refreshing")
    ):
        r.require(s["checkpoint"] == checkout, "Idle checkout changed")
    return {
        "record": hashlib.sha256(json.dumps(s, sort_keys=True).encode()).hexdigest(),
        "volumes": volumes,
        "checkout": checkout,
        "pending": pending(s),
    }


@contextlib.contextmanager
def stopped(paths, leader, *, wait):
    until = time.monotonic() + 180
    with contextlib.ExitStack() as locks:
        for path in sorted(paths):
            locks.enter_context(
                r.locked(path, active=(lambda: time.monotonic() < until) if wait else None)
            )
        states = {path: r.load(path) for path in paths}
        for path, s in states.items():
            validate(path, s, leader)
        r.require(
            len({s["identity"] for s in states.values()}) == len(states), "Duplicate identity"
        )
        yield states


def pause(d):
    leader = r.load(d)
    paths = roster(d, leader)
    control = r.trial_directory(d, leader)
    with r.locked(control, wait=True):
        marker = control / "paused"
        marker.touch(exist_ok=True)
        with stopped(paths, leader, wait=True) as states:
            records = {path.name: snapshot(s) for path, s in states.items()}
            if (control / "record.json").exists():
                r.require(records == r.load(control)["participants"], "Paused assignments changed")
            else:
                r.save(control, {"version": 2, "name": leader["name"], "participants": records})
            print(
                json.dumps(
                    {
                        "paused": {n: v["pending"] for n, v in records.items()},
                        "deadline": leader["deadline"],
                    }
                )
            )


def preflight(s):
    r.require(s.get("delivery") != "pending", "Reconcile publication first")
    r.require(s.get("delegated_until", 0) >= s["deadline"], "Delegation ends before trial")
    r.require(
        p.owner(s, "daemon", "status")["identity"] == s["owner"] and p.membership(s),
        "Membership changed",
    )
    p.check_identity(s, renewal.offline(s, "identity", "show"))
    wake.check_grant(s, owner_only=True)
    if s.get("integrator"):
        coordination.token(s, p.owner)
    else:
        from launch import SCOPE

        r.require(s["scope"] == SCOPE, "Changed model scope")
        private = r.controller_storage(s)
        r.require(private, "Missing Codex volume")
        r.container(
            s,
            "init",
            "development",
            "--network=none",
            *private,
            *r.development_limits(s),
            command=["codex", "login", "status"],
        )
    if s["push_approved"]:
        r.require(deploy.key_info()[1] == s["key_fingerprint"], "Changed deploy key")


def start(path, integrator):
    args = (
        ["integrate", path.name, "--approve", "merge"]
        if integrator
        else ["resume", path.name, "--approve", "codex"]
    )
    return subprocess.Popen([sys.executable, sys.argv[0], *args], start_new_session=True)


def resume(d):
    leader = r.load(d)
    paths = roster(d, leader)
    control = r.trial_directory(d, leader)
    marker = control / "paused"
    children = []

    def interrupt(*_):
        raise KeyboardInterrupt

    previous = signal.signal(signal.SIGTERM, interrupt)
    released = False
    try:
        with r.locked(control):
            r.require(
                marker.exists() and time.time() < leader["deadline"],
                "Expected unexpired paused trial",
            )
            saved = r.load(control)["participants"]
            with stopped(paths, leader, wait=False) as states:
                for path, s in states.items():
                    r.require(
                        snapshot(s) == saved[path.name], f"Changed checkpoint for {path.name}"
                    )
                    preflight(s)
                r.require(
                    time.time() + 30 < leader["deadline"]
                    and not any((path / "cancel").exists() for path in paths),
                    "Trial expired or cancelled",
                )
            (control / "record.json").unlink()
            marker.unlink()
            released = True
            for path in reversed(paths):
                children.append(start(path, path == d))
        while all(child.poll() is None for child in children) and not marker.exists():
            time.sleep(1)
        r.require(
            marker.exists() or time.time() >= leader["deadline"] - 30, "Participant stopped early"
        )
    except KeyboardInterrupt:
        if not released:
            raise
    finally:
        signal.signal(signal.SIGTERM, previous)
        if released:
            try:
                if time.time() < leader["deadline"] - 30 and not marker.exists():
                    pause(d)
            finally:
                for child in children:
                    child.wait(timeout=180)
