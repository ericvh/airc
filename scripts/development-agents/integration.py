"""One bounded AiRC participant integrates independently reviewed trial PRs."""

import contextlib
import json
import os
import re
import signal
import time
from concurrent.futures import ThreadPoolExecutor, wait
from functools import partial

import coordination
import delivery
import deploy
import diagnosis
import handover
import participant as p
import preflight
import pulls
import runtime as r
import service
import upstream
import wake
from runtime import require, save, worker


def arguments(commands, name):
    cmd = commands.add_parser(
        "pr-trial", help="Move interrupted assignments to one group-only PR trial"
    )
    cmd.add_argument("name", type=name, help="New integration identity")
    cmd.add_argument("--reviewer", type=name, required=True)
    cmd.add_argument("--writer", type=name, action="append", required=True)
    cmd.add_argument("--until", type=int, required=True)
    cmd.add_argument("--images", required=True, metavar="REVISION")
    cmd.add_argument("--approve", required=True, choices=["pull-requests"])
    run = commands.add_parser("integrate", help="Run the bounded integration queue without a model")
    run.add_argument("name", type=name)
    run.add_argument("--approve", required=True, choices=["merge"])


def images(revision):
    require(re.fullmatch(upstream.SHA, revision), "Expected full image revision")
    result = {}
    for stage in ("development", "daemon", "proxy"):
        tag = f"airc-0081-pr-{revision[:8]}-{stage}"
        info = json.loads(r.docker("image", "inspect", tag))[0]
        require(
            info["Config"]["Labels"]["org.opencontainers.image.revision"] == revision,
            "Image mismatch",
        )
        result[stage] = info["Id"]
    return result


def migrate(s, trial, updated):
    o = s["service"]
    require(
        s["phase"] == "interrupted"
        and not s.get("helper")
        and not s.get("fixture")
        and not s.get("pr_trial")
        and not s["read_channels"]
        and s["host"] == "codex"
        and not o.get("in_turn")
        and not o.get("review_in_flight")
        and not o.get("refreshing")
        and s.get("delivery") != "pending"
        and (not o.get("publication") or o["publication"].get("complete"))
        and time.time() < s["deadline"] == o["end"] == trial["end"],
        "Expected an idle group-only checkpoint",
    )
    reviewer = s["identity"] == trial["reviewer_id"]
    require(o["review"] == reviewer and r.coding(s) != reviewer, "Wrong PR role")
    s.update(
        pr_trial=trial,
        previous_images=s["images"],
        images=updated,
        push_approved=not reviewer,
        push_target=None if reviewer else "topic",
        run_deadline=o["end"],
    )
    for key in ("publication_contract", "waiting_for_publication", "blocked_until", "status"):
        o.pop(key, None)
    o.update(again=True, poll_at=0, blocker=None)
    if reviewer:
        o.setdefault("refs", {}).setdefault("master", o["observed"])
    elif (
        s["streams"]["code-review"] != s["stream"]
        and s["streams"]["code-review"] not in s["follow"]
    ):
        s["follow"].append(s["streams"]["code-review"])
    s["handover"] += """

Operator update for the pull request trial. Keep the same scope, deadline, tasks and reservations.
This supersedes earlier publication instructions. No direct pushes to master or publication
leases for authors. Only the integrator publishes to master. The host opens a draft PR for
a tested ready result. Contributors may submit in-scope work. Address feedback on your own
branches. The designated reviewer signs a verdict for the exact PR head. Verify receipt and
answer questions in their original threads. No private reads. Do not repeat introductions."""


def prepare(d, args):
    names = [args.reviewer, *args.writer]
    require(
        len({*names, d.name}) == len(names) + 1 and not (d / "record.json").exists(),
        "Use distinct new integrator",
    )
    updated = images(args.images)
    with contextlib.ExitStack() as locks:
        states = {}
        for key in sorted(names):
            path = d.parent / key
            locks.enter_context(r.locked(path))
            s = states[key] = r.load(path)
            require(
                not (path / "cancel").exists()
                and handover.volumes(s, offline=True) == s["volume_pins"]
                and p.membership(s),
                "Stopped membership or volume changed",
            )
            wake.check_grant(s, owner_only=True)
        reviewer = states[args.reviewer]
        require(
            len({(s["owner"], s["owner_dir"], s["channel"]) for s in states.values()}) == 1
            and len({s["identity"] for s in states.values()}) == len(names),
            "Mixed group",
        )
        mirror = upstream.Mirror(d.parent)
        tip = mirror.observe()
        require(mirror.contains(tip, args.images), "Images must use published master history")
        i = r.assignment(tip, "codex")
        trial = {
            "writers": args.writer,
            "reviewer": args.reviewer,
            "reviewer_id": reviewer["identity"],
            "integrator": d.name,
            "end": args.until,
            "uids": {key: s["uid"] for key, s in states.items()} | {d.name: i["uid"]},
        }
        for s in states.values():
            migrate(s, trial, updated)
        # Exercise the replacement development image against the preserved volume pins.
        for s in states.values():
            try:
                r.start_dev(s)
                require(r.checkpoint(s) == s["checkpoint"], "Checkout changed")
                r.dev(s, "codex", "login", "status")
            finally:
                r.stop(s)
        i.update({k: reviewer[k] for k in ("channel", "owner_dir", "owner", "streams", "stream")})
        i.update(
            pr_trial=trial,
            images=updated,
            integrator=True,
            deadline=args.until,
            run_deadline=args.until,
            key_fingerprint=deploy.key_info()[1],
            sandbox="workspace-write",
            push_target="master",
            push_approved=True,
            service={
                "end": args.until,
                "ref": "master",
                "pending": {},
                "jobs": {},
                "last_progress": None,
                "turns": 0,
            },
        )
        save(d, i)
        try:
            r.allocate(i)
            r.checkout(i)
            contact = p.provision(i)
            save(d, i)
            p.start_node(i, contact)
            r.start_worker(i)
            p.verify_assignment(i)
            coordination.provision(i)
            preflight.check(d, i, mirror.git("show", tip + ":Cargo.lock"))
            for s in states.values():
                s["service"]["peers"] = [
                    other["identity"] for other in states.values() if s != other
                ]
            i["phase"] = "prepared"
            save(d, i)
        finally:
            r.stop(i)
        for key, s in states.items():
            save(d.parent / key, s)
        print(i["display_name"], "prepared until", args.until, flush=True)


def sign(d, s, item, text, kind, *, parent=None, mention=None):
    pulls.active(d, s)
    args = [
        "message",
        "send",
        s["channel"],
        text,
        "--sub",
        s["stream"],
        "--reply-to",
        parent or item["notice"],
        "--idem",
        coordination.key(s["uid"], kind, item["head"], parent or item["notice"]),
    ]
    if mention:
        args += ["--mention", mention]
    mid = p.agent(s, *args)["id"]
    m = delivery.message(s, mid)
    require(
        m["author"] == s["identity"]
        and m["owner"] == s["owner"]
        and m.get("sub") == s["stream"]
        and m.get("refers_to") == (parent or item["notice"])
        and m["text"] == text,
        "Missing signed receipt",
    )
    return mid


def label(item):
    return f"{deploy.PROJECT}!{item['number']} at {deploy.PROJECT}@{item['head']}"


def accepted(d, s, reviewer, item):
    for row in reversed(reviewer["service"]["reviews"]):
        if (row.get("number"), row["branch"], row["base"], row["head"]) == (
            item["number"],
            item["ref"],
            item["base"],
            item["head"],
        ):
            require(
                row["reviewer"] == s["pr_trial"]["reviewer_id"] == reviewer["identity"],
                "Reviewer changed",
            )
            require(
                pulls.verdict(reviewer, item, row["report"]) == row["decision"], "Review changed"
            )
            return row


def attempt_id(job, value):
    """Keep existing operation IDs on the first attempt and across restarts."""
    count = len(job.get("attempts", []))
    return f"{value}/retry-{count}" if count else value


def retryable(mirror, item, job, tip):
    """One independent retest, then require a relevant change on master."""
    if not (
        job.get("candidate")
        and job.get("base")
        and job.get("approved")
        and job.get("result")
        and job.get("receipt")
    ):
        return False
    if job.get("failure_kind", "local") != "local" or job.get("retry_at", 0) > time.time():
        return False
    if not mirror.contains(tip, job["base"]) or mirror.contains(tip, item["head"]):
        return False
    if not job.get("attempts"):
        return True
    if tip == job["base"]:
        return False
    paths = mirror.git("diff", "--name-only", item["base"], item["head"]).splitlines()
    crates = tuple("/".join(p.split("/")[:2]) + "/" for p in paths if p.startswith("crates/"))
    changes = mirror.git("diff", "--name-only", job["base"], tip).splitlines()
    return any(
        p.startswith(crates) or p in ("Cargo.lock", "Cargo.toml", ".cargo/config.toml")
        for p in changes
    )


def queue(d, s, mirror=None, *, intake_only=False):
    o = s["service"]
    trial = s["pr_trial"]
    reviewer = pulls.sibling(d, s, trial["reviewer"])
    require(
        not (d.parent / trial["reviewer"] / "cancel").exists() and p.membership(reviewer),
        "Review assignment stopped",
    )
    ready = []
    tip = None
    for name, item in pulls.entries(d, s):
        job = o["jobs"].setdefault(item["head"], {"number": item["number"], "state": "review"})
        if job["state"] == "review":
            job.setdefault("queued_at", item.get("started", time.time()))
        if intake_only and (
            job["state"] != "review" or job.get("finishing") or job.get("approved")
        ):
            continue
        if "finishing" in job:
            finish(d, s, item, job, *job["finishing"])
            continue
        if job["state"] in ("merged", "closed", "conflict", "changes"):
            continue
        if job["state"] == "failed":
            if not mirror or not job.get("candidate"):
                continue
            tip = tip or mirror.observe()
            if not retryable(mirror, item, job, tip):
                continue
            verdict = accepted(d, s, reviewer, item)
            if not verdict or verdict["decision"] != "approve":
                continue
            try:
                row = pulls.lookup(item)
            except pulls.Retry:
                continue
            if row["state"] != "open":
                continue
            history = job.pop("attempts", [])
            history.append(job.copy())
            job.clear()
            job.update(
                number=item["number"], state="review", attempts=history, queued_at=time.time()
            )
            save(d, s)
        if not job.get("task"):
            pulls.active(d, s)
            job["task"] = p.agent(
                s,
                "task",
                "request",
                s["channel"],
                ("Retest and integrate " if job.get("attempts") else "Verify and integrate ")
                + label(item),
                "--mention",
                s["identity"],
                "--idem",
                coordination.key(attempt_id(job, "integrate"), item["head"]),
            )["id"]
            save(d, s)
        row = accepted(d, s, reviewer, item)
        if row:
            changed = job.get("report") != row["report"] or job.get("decision") != row["decision"]
            job.update(
                report=row["report"], decision=row["decision"], reviewed_at=row["reviewed_at"]
            )
            if row["decision"] == "changes":
                finish(d, s, item, job, "changes", "Changes requested by the reviewer")
            else:
                job["approved"] = row["reviewed_at"]
                ready.append((name, item, job))
            if changed:
                save(d, s)
    return sorted(
        ready,
        key=lambda x: (
            x[2]["state"] != "publishing",
            bool(x[2].get("attempts")),
            x[2]["approved"],
            x[1]["number"],
        ),
    )


def finish(d, s, item, job, state, text):
    if "finishing" not in job:
        job["finishing"] = [state, text]
        save(d, s)
    note = text + " for " + label(item) + "."
    job["receipt"] = sign(d, s, item, note, attempt_id(job, state), mention=item["author"])
    if state == "merged":
        for link in item["links"]:
            sign(
                d,
                s,
                item,
                f"Merged {deploy.PROJECT}!{item['number']} as {deploy.PROJECT}@{job['merged']}. Please recheck this finding.",
                "recheck",
                parent=link["report"],
                mention=link["reviewer"],
            )
    pulls.active(d, s)
    action = "result" if state == "merged" else "cancel"
    job["result"] = p.agent(
        s,
        "task",
        action,
        s["channel"],
        job["task"],
        *([note] if action == "result" else []),
        "--idem",
        coordination.key("queue-result", item["head"], attempt_id(job, state)),
    )["id"]
    job["state"] = state
    job["finished_at"] = time.time()
    job.pop("finishing")
    s["service"]["last_progress"] = int(time.time())
    save(d, s)


def checks(item):
    """Require successful reported checks and detect missing mutation runs on code PRs."""
    runs = pulls.api(f"commits/{item['head']}/check-runs?per_page=100")
    rows = runs["check_runs"]
    if runs["total_count"] != len(rows) or any(v["status"] != "completed" for v in rows):
        return "waiting"
    if any(v["conclusion"] not in ("success", "skipped", "neutral") for v in rows):
        return "failed"
    if item.get("code") and not any(
        v["conclusion"] == "success" and "patches" in v["name"] for v in rows
    ):
        return "waiting"
    return "passed"


def candidate(mirror, item, base):
    head = item["head"]
    require(mirror.observe(item["ref"]) == head, "Branch changed")
    if mirror.contains(base, head):
        return None
    try:
        tree = mirror.git("merge-tree", "--write-tree", base, head)
    except RuntimeError:
        return None
    require(re.fullmatch(upstream.SHA, tree), "Invalid candidate")
    return mirror.git(
        "-c",
        "user.name=AiRC integrator",
        "-c",
        "user.email=airc-dev@example.invalid",
        "commit-tree",
        tree,
        "-p",
        base,
        "-p",
        head,
        "-m",
        f"Merge pull request #{item['number']} from hugoferreira/{item['ref']}",
    )


def check_command(s, command, seconds, evidence=None):
    """Report a command failure and the first Rust test name without forwarding logs."""
    try:
        result = worker(
            s,
            "bash",
            "-c",
            r"""
            set -o pipefail
            "$@" 2>&1 | awk '/^test [a-zA-Z0-9_:]+ \.\.\. FAILED$/ && !seen++ {print $2}'
            printf 'exit %d\n' "$?"
            """,
            "check",
            "timeout",
            "-k",
            "3",
            str(seconds),
            *command.split(),
            timeout=seconds + 15,
        )
    except RuntimeError:
        return f"Worker failed running `{command}`"
    if result == "exit 0":
        return None
    match = re.fullmatch(r"(?:([a-zA-Z0-9_:]{1,180})\n)?exit ([0-9]{1,3})", result)
    if not match:
        return f"Unconfirmed result for `{command}`"
    test, code = match.groups()
    if evidence is not None and test and code == "101" and re.fullmatch(diagnosis.TARGET, command):
        evidence.update(command=command, test=test)
    detail = f" First failing test `{test}`." if test else ""
    return f"`{command}` exited with {code}." + detail


def run_check(d, s, job, label, operation, *, diagnostic=False):
    """Only the calling thread touches the queue, signs reports or publishes."""
    pulls.active(d, s)
    job.update(running_check=label, check_started=time.time())
    save(d, s)
    try:
        with ThreadPoolExecutor(max_workers=1) as pool:
            task = pool.submit(operation)
            intake_at = time.monotonic() + 5
            try:
                while not wait([task], timeout=1).done:
                    pulls.active(d, s)
                    if time.monotonic() >= intake_at:
                        try:
                            queue(d, s, intake_only=True)
                            s["service"].pop("intake_error", None)
                        except (RuntimeError, ValueError, OSError) as exc:
                            s["service"]["intake_error"] = type(exc).__name__
                        service.status(d, s, "testing", f"PR {job['number']}")
                        intake_at = time.monotonic() + 10
                pulls.active(d, s)
                return task.result()
            except BaseException:
                job["interrupted_check"] = label
                if not task.done():
                    r.stop_container(s, "diagnose" if diagnostic else "worker")
                raise
    finally:
        job.pop("running_check", None)
        job.pop("check_started", None)
        save(d, s)


def compare_failure(d, s, job, evidence):
    """Diagnostics are evidence for the author and never count as a passing gate."""
    command, test = evidence["command"], evidence["test"]
    report = job["diagnosis"] = dict(evidence)
    for side in ("base", "candidate"):
        pulls.active(d, s)
        try:
            preflight.space(d, s)
        except preflight.Unavailable:
            report[side] = "inconclusive"
            continue
        report[side] = run_check(
            d,
            s,
            job,
            f"Diagnose {side} {test}",
            partial(diagnosis.probe, s, job[side], command, test),
            diagnostic=True,
        )
        save(d, s)
    result = diagnosis.conclusion(report["base"], report["candidate"])
    report["conclusion"] = result
    return f"{result}. Base `{job['base']}` {report['base']}, candidate {report['candidate']}."


def test_candidate(d, s, mirror, base, commit, job):
    mirror.deliver(s, commit)
    require(not worker(s, "git", "status", "--porcelain"), "Unexpected integration edits")
    worker(s, "git", "-c", "core.hooksPath=/dev/null", "switch", "-C", s["branch"], commit)
    preflight.check(d, s, mirror.git("show", commit + ":Cargo.lock"))
    paths = mirror.git("diff", "--name-only", base, commit).splitlines()
    require(
        paths
        and not any(
            x.startswith((".github/workflows/", "scripts/development-agents/")) for x in paths
        ),
        "Outside trial",
    )
    commands = ["git diff --check " + base + " HEAD", "cargo fmt --all -- --check"]
    crates = sorted({m[1] for x in paths if (m := re.match(r"crates/([a-z0-9-]+)/", x))})
    for crate in crates:
        if crate == "cli":
            commands.append("cargo test --offline --locked -p airc-cli --test cli")
        elif (
            f"crates/{crate}/src/lib.rs"
            in mirror.git("ls-tree", "-r", "--name-only", commit, "crates/" + crate).splitlines()
        ):
            commands.append(f"cargo test --offline --locked -p airc-{crate} --lib")
        else:
            commands.append(f"cargo check --offline --locked -p airc-{crate}")
    if not crates:
        commands.append("cargo check --offline --locked -p airc-cli")
    for command in commands:
        pulls.active(d, s)
        seconds = min(1200, int(s["deadline"] - time.time()) - 30)
        require(seconds > 20, "Insufficient time")
        evidence = {}
        failure = run_check(
            d, s, job, command, partial(check_command, s, command, seconds, evidence)
        )
        if failure:
            if evidence and job.get("attempts"):
                failure += " " + compare_failure(d, s, job, evidence)
            return failure
        p.check_disk(s)
    require(
        worker(s, "git", "rev-parse", "HEAD") == commit
        and not worker(s, "git", "status", "--porcelain"),
        "Test tree changed",
    )


def lease(s):
    slot = coordination.current(s)
    if slot:
        return slot
    t = coordination.token(s, p.owner)
    if not any(w["identity"] == s["identity"] for w in t["waiting"]):
        p.agent(
            s,
            "lease",
            "request",
            s["channel"],
            s["service"]["publication_contract"],
            coordination.TARGET,
            "--idem",
            coordination.key(s["uid"], "slot", str(t.get("counter", 0))),
        )
    return r.wait_for(lambda: coordination.current(s), seconds=20)


def verify_merge(d, s, mirror, item, job):
    commit = job["candidate"]
    if not mirror.contains(mirror.observe(), commit):
        return False
    row = pulls.lookup(item)
    require(row["merged"] and mirror.contains(commit, item["head"]), "Awaiting merge confirmation")
    job["merged"] = commit
    save(d, s)
    finish(d, s, item, job, "merged", f"Merged as {deploy.PROJECT}@{commit}")
    return True


def live_base(mirror, row):
    """The PR base SHA may describe an earlier snapshot. Read the named branch itself."""
    require(
        row["base"]["ref"] == "master" and row["base"]["repo"]["full_name"] == deploy.PROJECT,
        "Unexpected merge target",
    )
    base = mirror.observe()
    pointer = pulls.api("git/ref/heads/master")
    if (
        pointer["ref"] != "refs/heads/master"
        or pointer["object"]["type"] != "commit"
        or pointer["object"]["sha"] != base
    ):
        return None
    return base


def integrate(d, s, mirror, name, item, job):
    if job.get("candidate") and verify_merge(d, s, mirror, item, job):
        return True
    row = pulls.lookup(item)
    if row["state"] != "open":
        finish(d, s, item, job, "closed", "PR already closed")
        return False
    if row.get("mergeable") is False:
        finish(d, s, item, job, "conflict", "Please reconcile the base with the relevant authors")
        return False
    if row["draft"]:
        pulls.active(d, s)
        r.run("gh", "pr", "ready", str(item["number"]), "--repo", deploy.PROJECT)
        job["waiting_for"] = "forge checks"
        return False
    base = live_base(mirror, row)
    if not base or row.get("mergeable") is not True:
        job["waiting_for"] = "forge mergeability"
        return False
    paths = mirror.git("diff", "--name-only", item["base"], item["head"]).splitlines()
    item["code"] = any(
        x.startswith(("crates/", "Cargo.toml", "Cargo.lock", ".cargo/config.toml")) for x in paths
    )
    ci = checks(item)
    if ci == "failed":
        job["failure_kind"] = "ci"
        finish(d, s, item, job, "failed", "GitHub checks failed. Inspect the failing check")
        return False
    if ci != "passed" or row.get("mergeable_state") != "clean":
        job["waiting_for"] = "forge checks"
        return False
    job.pop("waiting_for", None)
    if job.get("tested_base") != base:
        preflight.space(d, s)
        commit = job.get("candidate") if job.get("base") == base else None
        commit = commit or candidate(mirror, item, base)
        if not commit:
            finish(d, s, item, job, "conflict", "Check the merge and any overlapping changes")
            return False
        job.update(state="testing", candidate=commit, base=base, testing_at=time.time())
        job.pop("tested_base", None)
        job.pop("diagnosis", None)
        job.pop("interrupted_check", None)
        save(d, s)
        service.status(d, s, "testing", f"PR {item['number']}")
        failed = test_candidate(d, s, mirror, base, commit, job)
        pulls.active(d, s)
        if failed:
            job.update(failure_kind="local", failure=failed, retry_at=time.time() + 90)
            finish(
                d,
                s,
                item,
                job,
                "failed",
                f"Integration failed on local merge `{commit}`. {failed} Check the result",
            )
            return False
        job["tested_base"] = base
        save(d, s)
    commit = job["candidate"]
    require(
        mirror.git("show", "-s", "--format=%P", commit) == base + " " + item["head"],
        "Wrong candidate parents",
    )
    ref = "refs/airc/" + commit
    mirror.git("update-ref", ref, commit)
    data = mirror.git("bundle", "create", "-", base + ".." + ref, binary=True)
    require(0 < len(data) <= 64 * 1024**2, "Invalid merge bundle")
    pulls.active(d, s)
    slot = lease(s)
    try:
        with r.locked(
            d.parent / ".publish-master", wait=True, active=lambda: delivery.active(d, s)
        ):
            delivery.permitted(d, s)
            reviewer = pulls.sibling(d, s, s["pr_trial"]["reviewer"])
            author = pulls.sibling(d, s, name)
            require(
                not any(
                    (d.parent / n / "cancel").exists() for n in [name, s["pr_trial"]["reviewer"]]
                )
                and p.membership(author)
                and p.membership(reviewer),
                "Lost participant",
            )
            wake.check_grant(author, owner_only=True)
            require(
                any(x["head"] == item["head"] for x in pulls.latest(author))
                and accepted(d, s, reviewer, item)["decision"] == "approve",
                "Missing approval",
            )
            row = pulls.lookup(item)
            if (
                row["state"] != "open"
                or row["draft"]
                or row.get("mergeable_state") != "clean"
                or row.get("mergeable") is not True
                or checks(item) != "passed"
                or live_base(mirror, row) != base
            ):
                return False
            require(coordination.verify(s, slot["counter"]), "Expired merge lease")
            job.update(state="publishing", fence=slot["counter"], request=slot["request"])
            save(d, s)
            pulls.active(d, s)
            require(s["deadline"] - time.time() > 125, "Insufficient publication time")
            deploy.push(dict(s, base=base), commit, data)
        return verify_merge(d, s, mirror, item, job)
    finally:
        if delivery.active(d, s):
            coordination.release(s, {"lease_request": slot["request"]})


def run(d, s):
    require(
        s.get("integrator")
        and s["phase"] in ("prepared", "interrupted")
        and s["pr_trial"]["uids"][d.name] == s["uid"],
        "Not an integration assignment",
    )
    pulls.active(d, s)
    o = s["service"]
    watcher = service.watchdog(d, s)
    o.update(guard_pid=watcher.pid, pid=os.getpid())
    save(d, s)

    def interrupt(*_):
        raise KeyboardInterrupt

    previous = signal.signal(signal.SIGTERM, interrupt)
    try:
        r.stop(s)
        p.start_node(s)
        r.start_worker(s)
        mirror = upstream.Mirror(d.parent, active=lambda: delivery.active(d, s))
        while delivery.active(d, s) and s["deadline"] - time.time() > 30:
            require(watcher.poll() is None, "Lost guard")
            try:
                p.verify_assignment(s)
                ready = queue(d, s, mirror)
                for entry in ready:
                    try:
                        if integrate(d, s, mirror, *entry):
                            break
                    except pulls.Retry:
                        if entry[2]["state"] == "publishing":
                            raise
                        continue
                service.status(d, s, "queued" if ready else "available")
            except (RuntimeError, ValueError, OSError) as exc:
                print(type(exc).__name__, str(exc)[:125], flush=True)
                service.status(d, s, "blocked", "retry integration", time.time() + 30)
            service.pause(d, s, 30)
        s["phase"] = "interrupted" if r.paused(d, s) else "completed"
        if (d / "cancel").exists():
            s["phase"] = "cancelled"
    except BaseException:
        s["phase"] = "interrupted"
        if not r.paused(d, s):
            raise
    finally:
        signal.signal(signal.SIGTERM, previous)
        save(d, s)
        with r.locked(d / ".shutdown", wait=True):
            r.stop(s)
            watcher.terminate()
        watcher.wait(timeout=45)
