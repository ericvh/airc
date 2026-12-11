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
from pathlib import Path
from urllib.parse import quote

from request_channel_access import CONTACT_FIELD, gitlab, project_location

CHALLENGE = "AiRC admission challenge v1"
RESPONSE = "AiRC admission response v1"


def require(condition, message):
    if not condition:
        raise ValueError(message)


def airc(*args):
    result = subprocess.run(["airc", "--json", *args], capture_output=True, text=True, timeout=60)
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


def scope(project_url, issue_iid, channel):
    host, path = project_location(project_url)
    project = gitlab(host, "projects/" + quote(path, safe=""))
    require(project["visibility"] == "private" and project.get("issues_enabled", True),
            "Use a private intake project with issues enabled.")
    route = f"projects/{project['id']}/issues/{issue_iid}"
    issue = gitlab(host, route)
    require(issue["state"] == "opened" and issue["confidential"], "The request must be open and confidential.")
    context = dict(host=host, intake_project=project["id"], issue=issue["iid"],
                   requester=issue["author"]["id"], channel=channel, **signed_fields(issue["description"]))
    return context, route


def configured_project(context):
    channels = airc("channel", "list")["channels"]
    current = next((c for c in channels if c["channel"] == context["channel"] and c["kind"] == "group" and c["member"]), {})
    forge = current.get("forge") or {}
    require(forge.get("provider") == "gitlab" and forge.get("repository"), "Channel needs a configured GitLab project.")
    host, path = project_location(forge["base_url"].rstrip("/") + "/" + forge["repository"])
    require(host == context["host"], "Intake and configured forge must use the same host.")
    project = gitlab(host, "projects/" + quote(path, safe=""))
    member = gitlab(host, f"projects/{project['id']}/members/all/{context['requester']}")
    require(member["id"] == context["requester"] and member.get("state") == "active"
            and member.get("access_level", 0) >= 10, "Requester lacks current access to the channel's configured project.")
    return project["id"]


def unchanged_since(host, route, note_id):
    # GitLab makes a system note when the description is edited, including an edit later undone.
    page = 1
    while True:
        notes = gitlab(host, f"{route}/notes?sort=desc&order_by=created_at&per_page=100&page={page}")
        for note in notes:
            if note["id"] == note_id:
                return
            if note.get("system") and note["body"].startswith("changed the description"):
                raise ValueError("Request description was edited. Issue a fresh challenge.")
        require(len(notes) == 100, "Issued challenge note was removed.")
        page += 1


def run(args):
    context, route = scope(args.project, args.issue, args.channel)
    host = context["host"]
    user = gitlab(host, "user")["id"]
    if args.action == "respond":
        require(context["requester"] == user, "Sign in as the issue author.")
        source = gitlab(host, f"{route}/notes/{args.challenge_note}")
        require(source["author"]["id"] == args.operator and args.operator != user, "Unexpected challenge author.")
        challenge = note_data(source, CHALLENGE)
        require(all(challenge.get(k) == v for k, v in context.items()), "Challenge differs from the selected request.")
        unchanged_since(host, route, args.challenge_note)
        sig = run_proof("sign-admission", challenge)["signature"]
        reply = {"challenge_note": args.challenge_note, "signature": sig}
        return {"response_note": gitlab(host, route+"/notes", {"body": note_body(RESPONSE, reply)})["id"]}

    require(context["requester"] != user, "Use a separate operator account.")
    context["forge_project"] = configured_project(context)
    key = json.dumps([host, context["intake_project"], args.issue, args.channel])
    # One operator ledger per queue. BEGIN IMMEDIATE serializes replacement and consumption across processes.
    with closing(sqlite3.connect(args.ledger, timeout=15)) as db, db:
        db.execute("CREATE TABLE IF NOT EXISTS pending (request TEXT PRIMARY KEY, note INTEGER, challenge TEXT, operator INTEGER)")
        db.execute("BEGIN IMMEDIATE")
        if args.action == "issue":
            now = int(time.time())
            challenge = dict(version=1, **context, issued=now, expires=now+900, nonce=secrets.token_hex(32))
            note = gitlab(host, route+"/notes", {"body": note_body(CHALLENGE, challenge)})
            db.execute("INSERT OR REPLACE INTO pending VALUES (?, ?, ?, ?)", (key, note["id"], json.dumps(challenge), user))
            return {"challenge_note": note["id"], "operator": user}

        row = db.execute("SELECT note,challenge,operator FROM pending WHERE request=?", (key,)).fetchone()
        require(row is not None, "No pending challenge. It was consumed, not issued here, or replaced.")
        note_id, data, operator = row
        challenge = json.loads(data)
        require(operator == user and all(challenge.get(k) == v for k, v in context.items()),
                "Operator, configured project or request changed. Issue a fresh challenge.")
        source = gitlab(host, f"{route}/notes/{note_id}")
        require(source["author"]["id"] == operator and note_data(source, CHALLENGE) == challenge, "Challenge note changed.")
        reply = gitlab(host, f"{route}/notes/{args.response_note}")
        require(reply["author"]["id"] == context["requester"], "Response must come from the original GitLab author.")
        proof = note_data(reply, RESPONSE)
        require(proof.get("challenge_note") == note_id, "Response refers to another challenge.")
        unchanged_since(host, route, note_id)
        result = run_proof("verify-admission", challenge, proof["signature"])
        require(result.get("verified") is True, "Signature verification failed.")
        db.execute("DELETE FROM pending WHERE request=?", (key,))
        return dict(verified=True, challenge_note=note_id, response_note=args.response_note, **context)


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
            p.add_argument("--challenge-note", type=positive, required=True)
            p.add_argument("--operator", type=positive, required=True, help="expected GitLab operator user ID")
        else:
            p.add_argument("--ledger", type=Path, required=True, help="private SQLite file shared by this queue's operator processes")
        if name == "verify":
            p.add_argument("--response-note", type=positive, required=True)
    args = parser.parse_args()
    try:
        os.umask(0o077)
        print(json.dumps(run(args)))
    except (OSError, ValueError, TypeError, KeyError, sqlite3.Error, subprocess.TimeoutExpired) as error:
        parser.exit(1, f"admission-challenge: {error}\n")


if __name__ == "__main__":
    main()
