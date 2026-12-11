#!/usr/bin/env python3
"""Issue, answer or consume a GitLab admission challenge. Granting access is a separate decision."""
import argparse
import json
import os
import re
import secrets
import sqlite3
import subprocess
import sys
import tempfile
import time
from contextlib import closing
from datetime import date, datetime, timezone
from pathlib import Path
from urllib.parse import quote, urlsplit

from request_channel_access import (
    CONTACT_FIELD, ISSUE_TITLE, LABEL, gitlab, instance_url, private_project, project_location,
)

CHALLENGE = "AiRC admission challenge v1"
CHALLENGE_V2 = "AiRC admission challenge v2"
VALIDITY_SECONDS = 15 * 60
RESPONSE = "AiRC admission response v1"


def require(condition, message):
    if not condition:
        raise ValueError(message)


def airc(*args):
    env = {key: value for key, value in os.environ.items() if key != "AIRC_GITLAB_TOKEN"}
    result = subprocess.run(
        [env.get("AIRC", "airc"), "--json", *args], stdout=subprocess.PIPE,
        text=True, timeout=60, env=env,
    )
    packet = json.loads(result.stdout)
    require(result.returncode == 0 and packet.get("ok"), packet.get("error", {}).get("message", "AiRC command failed."))
    return packet["result"]


def signed_fields(description):
    # These are the fields of the existing request form. Refuse ambiguous edits.
    description = description.replace("\r\n", "\n")
    contacts = re.findall(r"(?m)^" + re.escape(CONTACT_FIELD) + r"[ \t]*\n(?:[ \t]*\n)*[ \t]*(contact:[0-9a-fA-F]+)[ \t]*$", description)
    roles = re.findall(r"(?m)^Requested role \(reader or writer\):[ \t]*(reader|writer)[ \t]*$", description)
    all_contacts = re.findall(r"(?m)^[ \t]*(contact:[0-9a-fA-F]+)[ \t]*$", description)
    require(len(contacts) == len(roles) == 1 and contacts == all_contacts,
            "Expected one contact in the contact field and one requested role.")
    return {"contact": contacts[0], "role": roles[0], "history": "new"}


def note_body(label, payload):
    return f"{label}\n\n```json\n{json.dumps(payload, separators=(',', ':'))}\n```"


def note_data(note, label):
    require(note["created_at"] == note["updated_at"], "Use a newly posted, unedited admission note.")
    prefix = label + "\n\n```json\n"
    body = note["body"]
    require(body.startswith(prefix) and body.endswith("\n```"), "Unexpected admission note format.")
    payload = json.loads(body[len(prefix):-4])
    require(isinstance(payload, dict), "Invalid admission note.")
    return payload


def run_proof(operation, challenge, *args):
    with tempfile.TemporaryDirectory() as directory:
        path = Path(directory) / "challenge.json"
        path.write_text(json.dumps(challenge), encoding="utf-8")
        return airc("identity", operation, str(path), *args)


def numeric_id(value):
    require(type(value) is int and 0 < value < 2**64, "Invalid GitLab ID.")
    return value


def unique_fields(pairs):
    values = {}
    for key, value in pairs:
        require(key not in values, "Duplicate field in intake configuration.")
        values[key] = value
    return values


def load_queue(path):
    queue = json.loads(path.read_text(encoding="utf-8"), object_pairs_hook=unique_fields)
    require(isinstance(queue, dict) and set(queue) == {"version", "instance", "intake_project", "reviewers", "channels"}
            and type(queue["version"]) is int and queue["version"] == 1,
            "Expected a version 1 intake configuration.")
    queue["instance"] = instance_url(queue["instance"])
    numeric_id(queue["intake_project"])
    reviewers = queue["reviewers"]
    require(isinstance(reviewers, list) and reviewers, "Configure at least one GitLab reviewer.")
    queue["reviewers"] = frozenset(numeric_id(reviewer) for reviewer in reviewers)
    channels = queue["channels"]
    require(isinstance(channels, dict) and channels, "Configure at least one channel for the intake project.")
    tokens = set()
    for label, policy in channels.items():
        require(re.fullmatch(LABEL, label) and isinstance(policy, dict)
                and set(policy) <= {"channel", "group", "proof", "independent_confirmation"},
                "Invalid channel label or admission policy.")
        token = policy["channel"]
        require(re.fullmatch(r"ch:(?:[0-9a-f]{2})+", token) and token not in tokens,
                "Each label needs a distinct, full AiRC channel token.")
        tokens.add(token)
        require(type(policy.get("proof", True)) is bool
                and type(policy.get("independent_confirmation", False)) is bool,
                "Proof and independent confirmation policy values must be boolean.")
        if "group" in policy:
            group = policy["group"]
            require(isinstance(group, dict) and set(group) == {"id", "membership"}
                    and group["membership"] in ("direct", "effective"),
                    "Choose direct or effective membership for the configured company group.")
            numeric_id(group["id"])
    return queue


def scope(project_url, issue_iid, channel, instance=None, queue=None):
    instance, path = project_location(project_url, instance)
    project = gitlab(instance, "projects/" + quote(path, safe=""))
    private_project(project)
    project_id = numeric_id(project["id"])
    require(project_location(project["web_url"], instance) == (instance, path),
            "The intake lookup returned a different GitLab project.")
    if queue is not None:
        require(project_id == queue["intake_project"], "Use the intake project in the operator configuration.")
    route = f"projects/{project_id}/issues/{issue_iid}"
    issue = gitlab(instance, route)
    require(issue["iid"] == issue_iid and issue["state"] == "opened" and issue["confidential"] is True,
            "The request must be open and confidential.")
    title = issue["title"]
    label = title.removeprefix(ISSUE_TITLE)
    require(title == ISSUE_TITLE + label and re.fullmatch(LABEL, label),
            "The issue title must name a published admission label.")
    policy = queue["channels"].get(label) if queue is not None else None
    if queue is not None:
        require(policy is not None and policy["channel"] == channel,
                "The issue label does not map to the selected AiRC channel.")
    context = dict(instance=instance, intake_project=project_id, issue=issue_iid,
                   requester=numeric_id(issue["author"]["id"]), channel=channel,
                   **signed_fields(issue["description"]))
    return context, route, policy


def active_member(member, requester):
    expires = member.get("expires_at")
    today = datetime.now(timezone.utc).date()
    return (member["id"] == requester and member.get("state") == "active"
            and member.get("access_level", 0) >= 10 and (expires is None or today < date.fromisoformat(expires)))


def configured_project(context, policy):
    channels = airc("channel", "list")["channels"]
    current = next((c for c in channels if c["channel"] == context["channel"]
                    and c["kind"] == "group" and c["member"]), {})
    forge = current.get("forge") or {}
    require(forge.get("provider") == "gitlab" and forge.get("repository"), "Channel needs a configured GitLab project.")
    instance = instance_url(forge["base_url"])
    require(instance == context["instance"], "Intake and configured forge must use the same GitLab instance.")
    _, path = project_location(instance + "/" + forge["repository"], instance)
    project = gitlab(instance, "projects/" + quote(path, safe=""))
    require(project_location(project["web_url"], instance) == (instance, path),
            "The forge lookup returned a different GitLab project.")
    project_id = numeric_id(project["id"])
    requester = context["requester"]
    member = gitlab(instance, f"projects/{project_id}/members/all/{requester}")
    require(active_member(member, requester), "Requester lacks current access to the channel's configured project.")
    if group := policy.get("group"):
        members = "members" if group["membership"] == "direct" else "members/all"
        membership = gitlab(instance, f"groups/{group['id']}/{members}/{requester}")
        require(active_member(membership, requester), "Requester lacks the required company group membership.")
    return project_id


def challenge_matches(challenge, context):
    if challenge.get("version") == 1:
        instance = urlsplit(context["instance"])
        return (not instance.path and challenge.get("host") == instance.netloc
                and all(challenge.get(k) == v for k, v in context.items() if k != "instance"))
    return challenge.get("version") == 2 and all(challenge.get(k) == v for k, v in context.items())


def challenge_data(note):
    label = CHALLENGE_V2 if note["body"].startswith(CHALLENGE_V2 + "\n") else CHALLENGE
    challenge = note_data(note, label)
    require(challenge.get("version") == (2 if label == CHALLENGE_V2 else 1),
            "Challenge note and format versions differ.")
    return challenge


def unchanged_since(instance, route, note_id):
    # GitLab makes a system note when the description is edited, including an edit later undone.
    for page in range(1, 101):
        notes = gitlab(instance, f"{route}/notes?sort=desc&order_by=created_at&per_page=100&page={page}")
        for note in notes:
            if note["id"] == note_id:
                return
            if note.get("system") and note["body"].startswith("changed the description"):
                raise ValueError("Request description was edited. Issue a fresh challenge.")
        require(len(notes) == 100, "Issued challenge note was removed.")
    raise ValueError("Too many issue notes to confirm the challenge. Issue a fresh challenge.")


def operator_scope(args):
    queue = load_queue(args.config)
    user = numeric_id(gitlab(queue["instance"], "user")["id"])
    require(user in queue["reviewers"], "Use an authorized reviewer account.")
    context, route, policy = scope(args.project, args.issue, args.channel, queue["instance"], queue)
    require(context["requester"] != user, "Use a reviewer account distinct from the issue author.")
    return context, route, policy, user


def review_again(args, context, policy, operator):
    current, _, current_policy, current_operator = operator_scope(args)
    require(current_operator == operator and current_policy == policy
            and all(context.get(key) == value for key, value in current.items()),
            "Request or admission policy changed during review. Review it again.")
    require(configured_project(current, current_policy) == context["forge_project"],
            "The configured project changed during review. Review it again.")


def challenge_ledger(args, context, route, policy, user):
    instance = context["instance"]
    # Root-mounted instance keys retain the pilot's ledger key. Version 2
    # challenges use the full GitLab base in their signed context.
    parts = urlsplit(instance)
    ledger_scope = instance if parts.path else parts.netloc
    key = json.dumps([ledger_scope, context["intake_project"], args.issue, args.channel])
    # One operator ledger per queue. The transaction serializes replacement and consumption.
    with closing(sqlite3.connect(args.ledger, timeout=15)) as db, db:
        db.execute("CREATE TABLE IF NOT EXISTS pending (request TEXT PRIMARY KEY, note INTEGER, challenge TEXT, operator INTEGER)")
        db.execute("BEGIN IMMEDIATE")
        if args.action == "issue":
            now = int(time.time())
            challenge = dict(version=2, **context, issued=now, expires=now+VALIDITY_SECONDS,
                             nonce=secrets.token_hex(32))
            note = gitlab(instance, route + "/notes", {"body": note_body(CHALLENGE_V2, challenge)})
            db.execute("INSERT OR REPLACE INTO pending VALUES (?, ?, ?, ?)",
                       (key, numeric_id(note["id"]), json.dumps(challenge), user))
            return {"challenge_note": note["id"], "operator": user}

        row = db.execute("SELECT note,challenge,operator FROM pending WHERE request=?", (key,)).fetchone()
        require(row is not None, "No pending challenge. It was consumed, not issued here, or replaced.")
        note_id, data, operator = row
        challenge = json.loads(data)
        require(operator == user and challenge_matches(challenge, context),
                "Operator, configured project or request changed. Issue a fresh challenge.")
        source = gitlab(instance, f"{route}/notes/{note_id}")
        require(source["author"]["id"] == operator and challenge_data(source) == challenge,
                "Challenge note changed.")
        reply = gitlab(instance, f"{route}/notes/{args.response_note}")
        require(reply["author"]["id"] == context["requester"], "Response must come from the original GitLab author.")
        proof = note_data(reply, RESPONSE)
        require(proof.get("challenge_note") == note_id, "Response refers to another challenge.")
        unchanged_since(instance, route, note_id)
        signature = proof["signature"]
        require(isinstance(signature, str) and len(signature) <= 32768
                and re.fullmatch(r"(?:[0-9a-fA-F]{2})+", signature), "Invalid admission signature.")
        result = run_proof("verify-admission", challenge, signature)
        require(result.get("verified") is True, "Signature verification failed.")
        review_again(args, context, policy, user)
        require(int(time.time()) < challenge["expires"], "Challenge expired during review. Issue a fresh challenge.")
        db.execute("DELETE FROM pending WHERE request=?", (key,))
        return dict(ready=True, verified=True, expires=challenge["expires"],
                    challenge_note=note_id, response_note=args.response_note, **context)


def run(args):
    if args.action == "respond":
        context, route, _ = scope(args.project, args.issue, args.channel, args.instance)
        instance = context["instance"]
        user = numeric_id(gitlab(instance, "user")["id"])
        require(context["requester"] == user, "Sign in as the issue author.")
        source = gitlab(instance, f"{route}/notes/{args.challenge_note}")
        require(source["author"]["id"] == args.operator and args.operator != user, "Unexpected challenge author.")
        challenge = challenge_data(source)
        require(challenge_matches(challenge, context), "Challenge differs from the selected request.")
        unchanged_since(instance, route, args.challenge_note)
        sig = run_proof("sign-admission", challenge)["signature"]
        reply = {"challenge_note": args.challenge_note, "signature": sig}
        return {"response_note": gitlab(instance, route + "/notes", {"body": note_body(RESPONSE, reply)})["id"]}

    context, route, policy, user = operator_scope(args)
    context["forge_project"] = configured_project(context, policy)
    if args.action == "verify":
        if policy.get("independent_confirmation", False):
            require(args.confirmed_contact == context["contact"],
                    "Confirm the exact contact through the independently trusted route first.")
        if args.response_note is None:
            require(not policy.get("proof", True), "This admission policy requires a signed response.")
            review_again(args, context, policy, user)
            return dict(ready=True, verified=False, **context)
    require(args.ledger is not None, "Use the operator's persistent challenge ledger.")
    return challenge_ledger(args, context, route, policy, user)


def positive(text):
    value = int(text)
    if value < 1:
        raise argparse.ArgumentTypeError("expected a positive GitLab ID")
    return value


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    actions = parser.add_subparsers(dest="action", required=True)
    for name in ("issue", "respond", "verify"):
        p = actions.add_parser(name)
        p.add_argument("project", help="private intake project HTTPS URL")
        p.add_argument("issue", type=positive, help="issue number in that project")
        p.add_argument("channel", help="expected AiRC group channel token")
        if name == "respond":
            p.add_argument("--instance", help="GitLab HTTPS base URL, required for a deployment under a path")
            p.add_argument("--challenge-note", type=positive, required=True)
            p.add_argument("--operator", type=positive, required=True, help="expected GitLab operator user ID")
        else:
            p.add_argument("--config", type=Path, required=True, help="operator-owned intake configuration")
            p.add_argument("--ledger", type=Path, help="private SQLite file shared by this queue's operator processes")
        if name == "verify":
            p.add_argument("--response-note", type=positive)
            p.add_argument("--confirmed-contact", help="contact the operator confirmed through a trusted route")
    args = parser.parse_args()
    try:
        os.umask(0o077)
        print(json.dumps(run(args)))
    except (OSError, ValueError, TypeError, KeyError, sqlite3.Error, subprocess.TimeoutExpired) as error:
        parser.exit(1, f"admission-challenge: {error}\n")


if __name__ == "__main__":
    main()
