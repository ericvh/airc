"""Host-only PR transport and exact-head review for the bounded AiRC trial."""

import json
import re
import time

import coordination
import delivery
import deploy
import participant as p
import runtime as r
import upstream
from deploy import PROJECT
from runtime import require, save, worker
from upstream import SHA


class Retry(upstream.Unavailable):
    """An uncertain GitHub operation must be reconciled on the next poll."""


def api(path, payload=None, *, method="POST"):
    args = ["gh", "api", "--hostname", "github.com", "repos/" + PROJECT + "/" + path]
    if payload is not None:
        args.extend(["--method", method, "--input", "-"])
    try:
        return json.loads(
            r.run(
                *args,
                data=json.dumps(payload).encode() if payload is not None else None,
                timeout=30,
            )
        )
    except (RuntimeError, ValueError):
        raise Retry("GitHub unavailable or rejected request") from None


def validate(row, item):
    if not (
        row["number"] == item.get("number", row["number"])
        and row["base"]["repo"]["full_name"] == row["head"]["repo"]["full_name"] == PROJECT
        and row["base"]["ref"] == "master"
        and row["head"]["ref"] == item["ref"]
        and row["head"]["sha"] == item["head"]
    ):
        raise Retry("PR identity or revision changed")
    return row


def lookup(item):
    if item.get("number"):
        row = api(f"pulls/{item['number']}")
        if item.get("previous") and row["head"]["sha"] == item["previous"]:
            raise Retry("Awaiting updated PR head")
        return validate(row, item)
    rows = api("pulls?state=all&head=hugoferreira:" + item["ref"])
    require(len(rows) <= 1, "Ambiguous topic")
    return validate(rows[0], item) if rows else None


def active(d, s):
    require(
        delivery.active(d, s)
        and s.get("pr_trial")
        and not s.get("fixture")
        and not s["read_channels"],
        "Trial inactive",
    )


def description(result):
    """Only the writer's explicit public summary is eligible for the PR body."""
    fields = result.get("pr")
    if not isinstance(fields, dict):
        return None
    parts = [fields.get(k) for k in ("problem", "change", "verification")]
    if fields.get("limits"):
        parts.append(fields["limits"])
    for part in parts:
        if not isinstance(part, str) or not 10 <= len(part.strip()) <= 700:
            return None
        if not part.isprintable() or re.search(
            r"@|://|\]\(|[<>]|\b(?:msg|peer|channel):|(?:^|[\s`])(?:~?/|[A-Za-z]:\\)"
            r"|[a-f0-9]{32}|\b(?:gh[pousr]_|github_pat_|sk-|Bearer\s|-----BEGIN )",
            part,
            re.IGNORECASE,
        ):
            return None
    problem, change, verification, *limits = (part.strip() for part in parts)
    return "\n\n".join(
        [
            problem,
            change,
            "## Verification",
            verification,
            *limits,
            "Submitted by an AiRC development agent.",
        ]
    )


def revision(old, base, head):
    """Keep the PR identity and repair links. Each new head starts its own review."""
    return dict(
        {k: old[k] for k in ("number", "ref", "author", "links")},
        previous=old["head"],
        base=base,
        head=head,
        started=time.time(),
        state="review",
    )


def submit(d, s, mirror, result):
    o = s["service"]
    active(d, s)
    require(
        s["push_approved"] and s["push_target"] == "topic" and not s.get("integrator"),
        "Topic grant required",
    )
    body = description(result)
    if not body:
        o.update(again=True, rewrite_pr=True)
        save(d, s)
        raise Retry("Write a public PR summary for the retained commit")
    o.pop("rewrite_pr", None)
    head, data = deploy.publication(s)
    require(head == result["head"] and result["checks"], "Unverified HEAD")
    prior = o.get("revising")
    separate = result.get("new_pr") is True
    if prior:
        old = next(x for x in o["pulls"] if x["head"] == prior)
        includes_prior = worker(s, "git", "merge-base", prior, head) == prior
        if includes_prior == separate or (
            separate and old.get("state") not in ("failed", "retesting")
        ):
            o.update(again=True, check_topic=True)
            save(d, s)
            raise Retry("Check which PR the retained commit belongs to")
    if prior and not separate:
        if lookup(old)["state"] != "open":
            o.update(again=True, recovering=True)
            save(d, s)
            raise Retry("PR closed during work. Reconcile retained changes")
        item = revision(old, s["base"], head)
        item["previous_body"] = old.get("body")
    else:
        links = delivery.handoffs(s, result.get("reports", []), mirror)
        if o["watch_authors"] and not links:
            o.update(again=True, check_topic=True)
            save(d, s)
            raise Retry("Independent repair needs a signed master report")
        item = {"ref": s["branch"] + "-" + head[:12], "links": links, "author": s["identity"]}
    o.pop("check_topic", None)
    item.update(base=s["base"], head=head, checks=result["checks"], started=time.time(), body=body)
    o["submitting"] = item
    save(d, s)
    finish(d, s, mirror, data)


def finish(d, s, mirror, data=None):
    """Persist before Git, PR creation and signed notice. Recover each effect by identity."""
    o = s["service"]
    item = o["submitting"]
    active(d, s)
    delivery.permitted(d, s)
    ref, head = item["ref"], item["head"]
    if not item.get("pushed") or item.get("pushed") != head:
        try:
            current = mirror.git("ls-remote", "--refs", upstream.URL, "refs/heads/" + ref)
        except RuntimeError:
            raise Retry("Topic lookup failed") from None
        actual = current.split()[0] if current else ""
        if actual != head:
            require(actual == item.get("previous", ""), "Unexpected existing topic")
            if data is None and item.get("refresh"):
                data = refresh_bundle(mirror, item)
            if data is None:
                checked, data = deploy.publication(s)
                require(checked == head, "Unconfirmed checkout changed")
            active(d, s)
            try:
                deploy.push(
                    dict(s, base=item["base"], push_target=ref, previous_topic_head=actual),
                    head,
                    data,
                )
            except RuntimeError:
                raise Retry("Rechecking topic publication") from None
        require(mirror.observe(ref) == head, "Topic changed after push")
        item["pushed"] = head
        save(d, s)
    active(d, s)
    row = lookup(item)
    if not row:
        active(d, s)
        title = mirror.git("show", "-s", "--format=%s", head)[:105]
        row = validate(
            api(
                "pulls",
                {
                    "head": ref,
                    "base": "master",
                    "draft": True,
                    "title": title,
                    "body": item["body"],
                },
            ),
            item,
        )
    require(row["state"] == "open", "Topic closed")
    previous = item.get("previous_body")
    if previous and row.get("body") == previous and previous != item["body"]:
        active(d, s)
        validate(api(f"pulls/{row['number']}", {"body": item["body"]}, method="PATCH"), item)
    item.pop("previous_body", None)
    item["number"] = row["number"]
    save(d, s)
    active(d, s)
    item["notice"] = p.agent(
        s,
        "message",
        "send",
        s["channel"],
        f"Submitted {PROJECT}!{item['number']} from {ref} at {PROJECT}@{head} for independent review.",
        "--sub",
        s["streams"]["code-review"],
        "--mention",
        s["pr_trial"]["reviewer_id"],
        "--idem",
        coordination.key("submitted", head),
    )["id"]
    # Reset only this writer's clean local branch after verifying the durable remote copy.
    current = worker(s, "git", "rev-parse", "HEAD")
    require(
        current in (head, s["base"]) and not worker(s, "git", "status", "--porcelain"),
        "Unfinished work",
    )
    if current == head:
        require(worker(s, "git", "branch", "--show-current") == s["branch"], "Changed local branch")
        worker(s, "git", "-c", "core.hooksPath=/dev/null", "switch", "-C", s["branch"], s["base"])
    s["checkpoint"] = r.checkpoint(s)
    o.setdefault("pulls", []).append(item)
    o.pop("submitting")
    if o.get("revising") == item.get("previous"):
        o.pop("revising", None)
    if not item.get("refresh"):
        o.pop("retained", None)
    o.update(again=True, last_head=head, recovering=False)
    save(d, s)


def sibling(d, s, name):
    trial = s["pr_trial"]
    other = r.load(d.parent / name)
    require(
        other["uid"] == trial["uids"][name]
        and other["owner"] == s["owner"]
        and other["channel"] == s["channel"]
        and other["pr_trial"] == trial,
        "Trial assignment changed",
    )
    return other


def latest(s):
    return {x["ref"]: x for x in s["service"].get("pulls", [])}.values()


def entries(d, s):
    trial = s["pr_trial"]
    for name in trial["writers"]:
        author = sibling(d, s, name)
        if (d.parent / name / "cancel").exists() or author["phase"] in ("cancelled", "retired"):
            continue
        for item in latest(author):
            require(
                item["author"] == author["identity"]
                and re.fullmatch(author["branch"] + "-[a-f0-9]{12}", item["ref"])
                and re.fullmatch(SHA, item["head"])
                and re.fullmatch(SHA, item["base"]),
                "Unregistered topic",
            )
            yield name, item


def review_next(d, s, mirror):
    o = s["service"]
    known = {v["head"] for v in o["reviews"] if v.get("number")}
    for _, item in sorted(entries(d, s), key=lambda x: x[1]["started"]):
        if item["head"] in known:
            continue
        try:
            row = lookup(item)
        except Retry:
            # A writer can be between its topic push and its signed handoff.
            # Never review a different head or stall an unrelated PR.
            continue
        if row["state"] != "open":
            continue
        require(
            mirror.observe(item["ref"]) == item["head"]
            and mirror.contains(item["head"], item["base"]),
            "Wrong review range",
        )
        o.update(ref=item["ref"], observed=item["base"], pull_review=item["number"])
        return item["head"]
    o.pop("pull_review", None)
    o["ref"] = "master"
    o["observed"] = o["refs"]["master"]
    return mirror.observe()


def verdict(s, item, report):
    row = delivery.message(s, report)
    lines = row["text"].splitlines()
    title = delivery.review_title(item["ref"], item["base"], item["head"])
    require(
        row["author"] == s["identity"]
        and row["owner"] == s["owner"]
        and row["kind"] == "chat"
        and row.get("sub") == s["streams"]["code-review"]
        and not row.get("refers_to")
        and len(lines) >= 2
        and lines[0] == title,
        "Unverified decision",
    )
    for name in ("approve", "changes"):
        if lines[1].strip() == f"{name} {PROJECT}!{item['number']}":
            return name
    return "changes"


def update(d, s):
    """Wake the author on a returned PR, a merge or a newly requested revision."""
    o = s["service"]
    if not o.get("pulls"):
        return False
    integrator = sibling(d, s, s["pr_trial"]["integrator"])
    jobs = integrator["service"].get("jobs", {})
    changed = False
    revisions = []
    for item in latest(s):
        job = jobs.get(item["head"], {})
        state = job.get("state", "review")
        if (
            state == "failed"
            and job.get("candidate")
            and not job.get("attempts")
            and job.get("failure_kind", "local") == "local"
        ):
            state = "retesting"
        if item.get("state") != state:
            item.update(state=state, report=job.get("report"), merged=job.get("merged"))
            changed = True
        if state in ("changes", "conflict", "failed"):
            revisions.append(item["head"])
    if o.get("revising") and o["revising"] not in revisions:
        o.pop("revising")
        changed = True
    if revisions and not o.get("revising"):
        o["revising"] = revisions[0]
        changed = True
    return changed


def outcomes(head):
    runs = api(f"commits/{head}/check-runs?per_page=100")
    rows = runs["check_runs"]
    if runs["total_count"] != len(rows) or any(v["status"] != "completed" for v in rows):
        return None
    results = {v["name"]: v["conclusion"] for v in rows}
    return results if len(results) == len(rows) else {}


def shared_failure(old, base):
    """Retry only failures present on both the topic and its old base, now green."""
    current = outcomes(base)
    if current is None:
        return None
    if not current or any(x not in ("success", "skipped", "neutral") for x in current.values()):
        return False
    topic = outcomes(old["head"])
    if not topic:
        return False
    failed = {k for k, v in topic.items() if v not in ("success", "skipped", "neutral")}
    if not failed or any(topic[k] != "failure" or current.get(k) != "success" for k in failed):
        return False
    prior = outcomes(old["base"]) or {}
    return all(prior.get(k) == "failure" for k in failed)


def refresh_commit(mirror, old, base):
    """Merge a repaired master into the topic only for a byte-identical patch."""
    head = old["head"]
    if not mirror.contains(base, old["base"]) or mirror.contains(base, head):
        return None
    try:
        tree = mirror.git("merge-tree", "--write-tree", head, base)
    except RuntimeError:
        return None
    diff = ("diff", "--no-textconv", "--no-ext-diff", "--full-index", "--binary")
    patch = mirror.git(*diff, old["base"], head, binary=True)
    if not patch or mirror.git(*diff, base, tree, binary=True) != patch:
        return None
    return mirror.git(
        "-c",
        "user.name=AiRC development",
        "-c",
        "user.email=airc-dev@example.invalid",
        "commit-tree",
        tree,
        "-p",
        head,
        "-p",
        base,
        "-m",
        f"Merge master into PR #{old['number']} to retest the unchanged patch",
    )


def refresh_bundle(mirror, item):
    ref = "refs/airc/" + item["head"]
    data = mirror.git("bundle", "create", "-", item["base"] + ".." + ref, binary=True)
    require(0 < len(data) < 64 * 1024**2, "Invalid refresh bundle")
    return data


def refresh_failed(d, s, mirror, base):
    o = s["service"]
    old = next((x for x in latest(s) if x["head"] == o.get("revising")), None)
    if (
        not old
        or old.get("state") != "failed"
        or not old.get("report")
        or base == old["base"]
        or old.get("refresh_checked") == base
        or o.get("submitting")
        or o.get("rewrite_pr")
        or o.get("retained")
        or not s.get("push_approved")
        or s.get("push_target") != "topic"
    ):
        return False
    active(d, s)
    if (
        worker(s, "git", "rev-parse", "HEAD") != s["base"]
        or worker(s, "git", "status", "--porcelain")
        or r.checkpoint(s) != s["checkpoint"]
    ):
        return False
    if old.get("next_refresh", 0) > time.time():
        return False
    shared = shared_failure(old, base)
    if shared is None:
        old["next_refresh"] = time.time() + 90
        return False
    if not shared:
        old["refresh_checked"] = base
        return False
    if lookup(old)["state"] != "open" or mirror.observe(old["ref"]) != old["head"]:
        return False
    head = refresh_commit(mirror, old, base)
    if not head:
        old["refresh_checked"] = base
        return False
    mirror.git("update-ref", "refs/airc/" + head, head)
    item = revision(old, base, head)
    item.update(refresh=True, checks=["Unchanged topic diff against repaired master"])
    if old.get("body"):
        item["body"] = old["body"]
    o["submitting"] = item
    save(d, s)
    finish(d, s, mirror)
    return True


def prepare_revision(s, mirror):
    o = s["service"]
    old = o.get("revising")
    if not old:
        return
    current = worker(s, "git", "rev-parse", "HEAD")
    if current != s["base"] or worker(s, "git", "status", "--porcelain"):
        return
    mirror.deliver(s, old)


def instructions(s):
    o = s["service"]
    if o["review"]:
        if num := o.get("pull_review"):
            return f"""Review registered PR {PROJECT}!{num}. The second line of your signed review MUST be
exactly 'approve {PROJECT}!{num}' or 'changes {PROJECT}!{num}' without quotes, no blank line
after the required first line. Approve only when the whole range is acceptable. Explain changes
to its author. Do not approve incomplete reviews. The integrator tests approved changes."""
        return ""
    items = [
        {k: v.get(k) for k in ("number", "ref", "head", "state", "report", "merged")}
        for v in latest(s)
    ]
    active_items = [v for v in items if v["state"] not in ("merged", "closed")]
    return f"""The PR trial replaces all previous publication instructions. No publication lease for authors.
Return ready for one clean tested increment. The host pushes your topic, opens a draft PR
and requests review. Never push or merge to master yourself. Do not duplicate submitted work.
Every ready JSON result must include a public pr object with short, single-line paragraphs.
Write for a maintainer who has never seen this conversation. Use these string fields:
- problem: Who encounters what behaviour, under which conditions, and why does it matter?
- change: Explain the mechanism, scope and trade-offs. For test-only changes describe the
  scenario, the regression it would catch and whether production behaviour changes.
- verification: Name the specific test or command and observed result, consistent with checks.
- limits (optional): State relevant gaps, skipped checks or remaining risk.
Describe the entire current diff on revisions. Avoid generic summaries, queue status, hashes,
URLs, mentions, private conversations, identifiers, credentials, logs and local paths.
Use 10 to 700 printable characters per field. Use backticks for repository paths and symbols.
{"Your last PR summary was missing or invalid. Reuse the retained work and correct it." if o.get("rewrite_pr") else ""}
Check PR handoffs in code-review. Answer findings on your own PRs. Active PRs {json.dumps(active_items)}.
Recent outcomes {json.dumps(items[-4:])}. Revision requested for {o.get("revising")}.
The integrator retests a local failure once and rechecks after a relevant change on master.
Leave a retesting PR alone. Diagnose repeated failures and avoid empty revision commits.
{"Publication paused. Check the retained commit's ancestry and signed reports before retrying." if o.get("check_topic") else ""}
If a failure also reproduces on master, submit the independent fix from master with
top-level "new_pr": true in your ready JSON. Exclude the failed topic from that commit.
Repairers must include the signed top-level master review ID in reports, including when the
finding is in a reply to that review. Keep the original PR pending. Once the fix lands,
merge the previous topic into current master locally on your assigned branch and retest.
If revising, inspect the signed report and integrate that exact previous topic head into your
assigned local branch with git merge --no-ff --no-edit <previous-head>. Resolve conflicts with
the relevant authors and retest. Ready must descend from both the previous PR head and the
current base. Do not submit unrelated changes in a revision. If uncertain, coordinate and yield
blocked. Work on independent tasks while a PR awaits review. Avoid stacking dependent changes.
A submitted PR is pending until a signed merge receipt. No workflow or launcher changes."""
