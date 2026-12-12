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
    require(
        row["number"] == item.get("number", row["number"])
        and row["base"]["repo"]["full_name"] == row["head"]["repo"]["full_name"] == PROJECT
        and row["base"]["ref"] == "master"
        and row["head"]["ref"] == item["ref"]
        and row["head"]["sha"] == item["head"],
        "PR identity or revision changed",
    )
    return row


def lookup(item):
    if item.get("number"):
        return validate(api(f"pulls/{item['number']}"), item)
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


def submit(d, s, mirror, result):
    o = s["service"]
    active(d, s)
    require(
        s["push_approved"] and s["push_target"] == "topic" and not s.get("integrator"),
        "Topic grant required",
    )
    head, data = deploy.publication(s)
    require(head == result["head"] and result["checks"], "Unverified HEAD")
    prior = o.get("revising")
    if prior:
        old = next(x for x in o["pulls"] if x["head"] == prior)
        require(lookup(old)["state"] == "open", "PR closed")
        worker(s, "git", "merge-base", "--is-ancestor", prior, head)
        item = dict(old, previous=prior)
        item.pop("notice", None)
    else:
        links = delivery.handoffs(s, result.get("reports", []), mirror)
        require(not o["watch_authors"] or links, "No signed repair report")
        item = {"ref": s["branch"] + "-" + head[:12], "links": links, "author": s["identity"]}
    item.update(base=s["base"], head=head, checks=result["checks"], started=time.time())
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
            if data is None:
                checked, data = deploy.publication(s)
                require(checked == head, "Unconfirmed checkout changed")
            active(d, s)
            try:
                deploy.push(dict(s, push_target=ref, previous_topic_head=actual), head, data)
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
                    "body": f"Submitted by an AiRC development agent.\n\nTested commit `{head}`. Independent review and integration checks pending.",
                },
            ),
            item,
        )
    require(row["state"] == "open", "Topic closed")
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
    for key in ("revising", "submitting", "retained"):
        o.pop(key, None)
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
        if lookup(item)["state"] != "open":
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
    for item in latest(s):
        job = jobs.get(item["head"], {})
        state = job.get("state", "review")
        if item.get("state") != state:
            item.update(state=state, report=job.get("report"), merged=job.get("merged"))
            changed = True
        if state in ("changes", "conflict", "failed") and not o.get("revising"):
            o["revising"] = item["head"]
            changed = True
    return changed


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
Check PR handoffs in code-review. Answer findings on your own PRs. Active PRs {json.dumps(active_items)}.
Recent outcomes {json.dumps(items[-4:])}. Revision requested for {o.get("revising")}.
If revising, inspect the signed report and integrate that exact previous topic head into your
assigned local branch with git merge --no-ff --no-edit <previous-head>. Resolve conflicts with
the relevant authors and retest. Ready must descend from both the previous PR head and the
current base. Do not submit unrelated changes in a revision. If uncertain, coordinate and yield
blocked. Work on independent tasks while a PR awaits review. Avoid stacking dependent changes.
A submitted PR is pending until a signed merge receipt. No workflow or launcher changes."""
