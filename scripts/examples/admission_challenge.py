#!/usr/bin/env python3
"""Issue, answer or consume a GitLab admission challenge. Granting access is a separate decision."""
import argparse
import json
import os
import re
import secrets
import sqlite3
import subprocess
import tempfile
import time
from contextlib import closing, contextmanager
from dataclasses import asdict, dataclass
from datetime import date, datetime, timezone
from pathlib import Path
from urllib.parse import urlsplit

import gitlab_admission as gitlab
from admission_config import AdmissionPolicy, IntakeConfig


CHALLENGE_V1 = "AiRC admission challenge v1"
CHALLENGE_V2 = "AiRC admission challenge v2"
RESPONSE = "AiRC admission response v1"
NOTE_OPEN = "\n\n```json\n"
NOTE_CLOSE = "\n```"
CONTACT_TOKEN = r"contact:[0-9a-fA-F]+"
VALIDITY_SECONDS = 15 * 60
NO_PENDING_CHALLENGE = "No pending challenge. It was consumed, not issued here, or replaced."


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
    label = re.escape(gitlab.CONTACT_FIELD)
    role = re.escape(gitlab.ROLE_FIELD)
    contacts = re.findall(rf"^{label}[ \t]*\n(?:[ \t]*\n)*[ \t]*({CONTACT_TOKEN})[ \t]*$", description, re.M)
    roles = re.findall(rf"^{role}[ \t]*(reader|writer)[ \t]*$", description, re.M)
    all_contacts = re.findall(rf"^[ \t]*({CONTACT_TOKEN})[ \t]*$", description, re.M)
    require(len(contacts) == len(roles) == 1 and contacts == all_contacts,
            "Expected one contact in the contact field and one requested role.")
    return {"contact": contacts[0], "role": roles[0], "history": "new"}


def note_body(label, payload):
    return label + NOTE_OPEN + json.dumps(payload, separators=(",", ":")) + NOTE_CLOSE


def note_data(note, label):
    require(note["created_at"] == note["updated_at"], "Use a newly posted, unedited admission note.")
    prefix = label + NOTE_OPEN
    body = note["body"]
    require(body.startswith(prefix) and body.endswith(NOTE_CLOSE), "Unexpected admission note format.")
    payload = json.loads(body.removeprefix(prefix).removesuffix(NOTE_CLOSE))
    require(isinstance(payload, dict), "Invalid admission note.")
    return payload


def run_proof(operation, challenge, *args):
    with tempfile.TemporaryDirectory() as directory:
        path = Path(directory) / "challenge.json"
        path.write_text(json.dumps(challenge), encoding="utf-8")
        return airc("identity", operation, str(path), *args)


@dataclass(frozen=True)
class AdmissionRequest:
    instance: str
    intake_project: int
    issue: int
    requester: int
    channel: str
    contact: str
    role: str
    history: str

    @property
    def ledger_key(self):
        # Preserve the ledger key for root-mounted version 1 challenges.
        base = urlsplit(self.instance)
        key = self.instance if base.path else base.netloc
        return json.dumps([key, self.intake_project, self.issue, self.channel])

    def issue_api(self, suffix="", body=None):
        return gitlab.call(self.instance, f"projects/{self.intake_project}/issues/{self.issue}{suffix}", body)

    def post_note(self, label, payload):
        note = self.issue_api("/notes", {"body": note_body(label, payload)})
        return gitlab.numeric_id(note["id"])


@dataclass(frozen=True)
class Review:
    request: AdmissionRequest
    policy: AdmissionPolicy
    operator: int
    # Compare the full text locally without putting the reason in the signed challenge.
    description: str


def read_request(args, instance, intake_id=None):
    location = gitlab.ProjectLocation.from_url(args.project, instance)
    project = gitlab.read_project(location, private=True)
    if intake_id is not None:
        require(project.id == intake_id, "Use the intake project in the operator configuration.")
    issue = gitlab.call(location.instance, f"projects/{project.id}/issues/{args.issue}")
    require(issue["iid"] == args.issue and issue["state"] == "opened" and issue["confidential"] is True,
            "The request must be open and confidential.")
    title = issue["title"]
    label = title.removeprefix(gitlab.TITLE_PREFIX)
    require(label != title and gitlab.LABEL.fullmatch(label),
            "The issue title must name a published admission label.")
    return AdmissionRequest(
        instance=location.instance, intake_project=project.id, issue=args.issue,
        requester=gitlab.numeric_id(issue["author"]["id"]), channel=args.channel,
        **signed_fields(issue["description"]),
    ), label, issue["description"]


def active_member(member, requester):
    expires = member.get("expires_at")
    today = datetime.now(timezone.utc).date()
    return (member["id"] == requester and member.get("state") == "active"
            and member.get("access_level", 0) >= 10 and (expires is None or today < date.fromisoformat(expires)))


def configured_project(review):
    request = review.request
    channels = airc("channel", "list")["channels"]
    current = next((c for c in channels if c["channel"] == request.channel
                    and c["kind"] == "group" and c["member"]), {})
    forge = current.get("forge") or {}
    require(forge.get("provider") == "gitlab" and forge.get("repository"), "Channel needs a configured GitLab project.")
    instance = gitlab.instance_url(forge["base_url"])
    require(instance == request.instance, "Intake and configured forge must use the same GitLab instance.")
    location = gitlab.ProjectLocation.from_url(instance + "/" + forge["repository"], instance)
    project = gitlab.read_project(location)
    membership = gitlab.call(instance, f"projects/{project.id}/members/all/{request.requester}")
    require(active_member(membership, request.requester), "Requester lacks current access to the channel's configured project.")
    if group := review.policy.group:
        membership = gitlab.call(instance, f"{group.members_route}/{request.requester}")
        require(active_member(membership, request.requester), "Requester lacks the required company group membership.")
    return project.id


def challenge_matches(challenge, context):
    if challenge.get("version") == 1:
        instance = urlsplit(context["instance"])
        if instance.path:
            return False
        context = {key: value for key, value in context.items() if key != "instance"}
        context["host"] = instance.netloc
    elif challenge.get("version") != 2:
        return False
    return all(challenge.get(key) == value for key, value in context.items())


def challenge_data(note):
    label = CHALLENGE_V2 if note["body"].startswith(CHALLENGE_V2 + "\n") else CHALLENGE_V1
    challenge = note_data(note, label)
    require(challenge.get("version") == (2 if label == CHALLENGE_V2 else 1),
            "Challenge note and format versions differ.")
    return challenge


def unchanged_since(request, note_id):
    # GitLab makes a system note when the description is edited, including an edit later undone.
    for page in range(1, 101):
        notes = request.issue_api(f"/notes?sort=desc&order_by=created_at&per_page=100&page={page}")
        for note in notes:
            if note["id"] == note_id:
                return
            if note.get("system") and note["body"].startswith("changed the description"):
                raise ValueError("Request description was edited. Issue a fresh challenge.")
        require(len(notes) == 100, "Issued challenge note was removed.")
    raise ValueError("Too many issue notes to confirm the challenge. Issue a fresh challenge.")


def account_id(instance):
    return gitlab.numeric_id(gitlab.call(instance, "user")["id"])


def read_review(args):
    queue = IntakeConfig.load(args.config)
    operator = account_id(queue.instance)
    require(operator in queue.reviewers, "Use an authorized reviewer account.")
    request, label, description = read_request(args, queue.instance, queue.project)
    require(request.requester != operator, "Use a reviewer account distinct from the issue author.")
    policy = queue.channels.get(label)
    require(policy is not None and policy.channel == request.channel,
            "The issue label does not map to the selected AiRC channel.")
    return Review(request, policy, operator, description)


def review_again(args, review, forge_project):
    current = read_review(args)
    require(current == review, "Request or admission policy changed during review. Review it again.")
    require(configured_project(current) == forge_project,
            "The configured project changed during review. Review it again.")


@contextmanager
def ledger(path):
    require(path is not None, "Use the operator's persistent challenge ledger.")
    with closing(sqlite3.connect(path, timeout=15)) as db, db:
        db.execute("CREATE TABLE IF NOT EXISTS pending (request TEXT PRIMARY KEY, note INTEGER, challenge TEXT, operator INTEGER)")
        yield db


def issue(args, review, forge_project):
    request = review.request
    key = request.ledger_key
    with ledger(args.ledger) as db:
        # Retire the old proof durably before GitLab can publish its replacement.
        # A lost response or crash then requires fresh issuance. A competing
        # issuer may have posted a new challenge while we reacquired the lock.
        db.execute("DELETE FROM pending WHERE request = ?", (key,))
        db.commit()
        db.execute("BEGIN IMMEDIATE")
        require(db.execute("SELECT 1 FROM pending WHERE request = ?", (key,)).fetchone() is None,
                "Another reviewer issued a challenge. Check the pending request.")
        now = int(time.time())
        challenge = dict(version=2, **asdict(request), forge_project=forge_project,
                         issued=now, expires=now + VALIDITY_SECONDS, nonce=secrets.token_hex(32))
        note_id = request.post_note(CHALLENGE_V2, challenge)
        db.execute("INSERT INTO pending VALUES (?, ?, ?, ?)",
                   (key, note_id, json.dumps(challenge), review.operator))
        return {"challenge_note": note_id, "operator": review.operator}


def respond(args):
    request, _, _ = read_request(args, args.instance)
    user = account_id(request.instance)
    require(request.requester == user, "Sign in as the issue author.")
    source = request.issue_api(f"/notes/{args.challenge_note}")
    require(source["author"]["id"] == args.operator and args.operator != user, "Unexpected challenge author.")
    challenge = challenge_data(source)
    require(challenge_matches(challenge, asdict(request)), "Challenge differs from the selected request.")
    unchanged_since(request, args.challenge_note)
    signature = run_proof("sign-admission", challenge)["signature"]
    note_id = request.post_note(RESPONSE, {"challenge_note": args.challenge_note, "signature": signature})
    return {"response_note": note_id}


def verify_response(request, note_id, response_id, challenge):
    reply = request.issue_api(f"/notes/{response_id}")
    require(reply["author"]["id"] == request.requester, "Response must come from the original GitLab author.")
    proof = note_data(reply, RESPONSE)
    require(proof.get("challenge_note") == note_id, "Response refers to another challenge.")
    signature = proof["signature"]
    require(isinstance(signature, str) and len(signature) <= 32768
            and re.fullmatch(r"(?:[0-9a-fA-F]{2})+", signature), "Invalid admission signature.")
    result = run_proof("verify-admission", challenge, signature)
    require(result.get("verified") is True, "Signature verification failed.")


def verify(args, review, forge_project):
    request = review.request
    if review.policy.independent_confirmation:
        require(args.confirmed_contact == request.contact,
                "Confirm the exact contact through the independently trusted route first.")
    context = dict(**asdict(request), forge_project=forge_project)
    if args.response_note is None:
        require(not review.policy.proof, "This admission policy requires a signed response.")
        review_again(args, review, forge_project)
        return dict(ready=True, verified=False, **context)

    key = request.ledger_key
    with ledger(args.ledger) as db:
        row = db.execute("SELECT note, challenge, operator FROM pending WHERE request = ?", (key,)).fetchone()
    require(row is not None, NO_PENDING_CHALLENGE)
    note_id, data, operator = row
    challenge = json.loads(data)
    require(operator == review.operator and challenge_matches(challenge, context),
            "Operator, configured project or request changed. Issue a fresh challenge.")
    source = request.issue_api(f"/notes/{note_id}")
    require(source["author"]["id"] == operator and challenge_data(source) == challenge,
            "Challenge note changed.")
    verify_response(request, note_id, args.response_note, challenge)
    review_again(args, review, forge_project)
    # GitLab records edits even when the author restores the original text.
    unchanged_since(request, note_id)
    with ledger(args.ledger) as db:
        # Network and signature checks can run without a write lock. Consume only the row reviewed.
        changed = db.execute(
            "DELETE FROM pending WHERE request = ? AND note = ? AND challenge = ? AND operator = ?",
            (key, note_id, data, operator),
        ).rowcount
        require(changed == 1, NO_PENDING_CHALLENGE)
        # Check expiry after acquiring the write lock. Raising here rolls the deletion back.
        require(int(time.time()) < challenge["expires"], "Challenge expired during review. Issue a fresh challenge.")
    return dict(ready=True, verified=True, expires=challenge["expires"],
                challenge_note=note_id, response_note=args.response_note, **context)


def run(args):
    if args.action == "respond":
        return respond(args)
    review = read_review(args)
    project = configured_project(review)
    return issue(args, review, project) if args.action == "issue" else verify(args, review, project)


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
