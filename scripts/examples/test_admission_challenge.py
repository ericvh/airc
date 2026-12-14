import json
import os
import sqlite3
import subprocess
import tempfile
import time
import unittest
from concurrent.futures import ThreadPoolExecutor
from contextlib import closing
from pathlib import Path
from threading import Barrier
from types import SimpleNamespace
from unittest.mock import patch
from urllib.parse import urlsplit

import admission_challenge as admission
import gitlab_admission as gitlab


REAL_AIRC = admission.airc
REAL_PROOF = admission.run_proof


class AdmissionReviewTest(unittest.TestCase):
    instance = "https://git.example/gitlab"
    channel = "ch:abcd"
    contact = "contact:aa"

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        root = Path(self.tmp.name)
        self.args = SimpleNamespace(
            action="issue", project=self.instance + "/group/intake", issue=2,
            channel=self.channel, ledger=root / "ledger", config=root / "intake.json",
            instance=self.instance, confirmed_contact=None, response_note=None,
        )
        self.queue = {
            "version": 1, "instance": self.instance, "intake_project": 1, "reviewers": [10],
            "channels": {"design": {"channel": self.channel}},
        }
        self.write_queue()
        self.intake = {"id": 1, "visibility": "private", "web_url": self.args.project}
        self.project = {"id": 45, "web_url": self.instance + "/group/design"}
        self.author = {"id": 20, "state": "active", "access_level": 10}
        self.group_member = self.author.copy()
        self.issue = {
            "iid": 2, "state": "opened", "confidential": True, "title": "AiRC access request for design",
            "author": {"id": 20},
            "description": f"Requested role (reader or writer): reader\n\n{gitlab.CONTACT_FIELD}\n{self.contact}",
        }
        self.forge = {"provider": "gitlab", "base_url": self.instance, "repository": "group/design"}
        self.user = 10
        self.notes = []
        self.routes = []
        self.before_verify = lambda: None
        self.start(gitlab, "call", self.gitlab)
        self.start(admission, "airc", self.airc)
        self.start(admission, "run_proof", self.run_proof)

    def write_queue(self):
        self.args.config.write_text(json.dumps(self.queue))

    def start(self, module, name, replacement):
        mocked = patch.object(module, name, replacement)
        mocked.start()
        self.addCleanup(mocked.stop)

    def airc(self, *args):
        self.assertEqual(args, ("channel", "list"))
        return {"channels": [{"channel": self.channel, "kind": "group", "member": True, "forge": self.forge}]}

    def run_proof(self, action, challenge, *sig):
        if action == "sign-admission":
            return {"signature": "abcd"}
        self.assertEqual(action, "verify-admission")
        self.before_verify()
        return {"verified": sig == ("abcd",)}

    def gitlab(self, instance, route, body=None):
        self.assertEqual(instance, self.instance)
        self.routes.append(route)
        if route == "user":
            return {"id": self.user}
        if route == "projects/group%2Fintake":
            return self.intake
        if route == "projects/group%2Fdesign":
            return self.project
        if route == f"projects/{self.project['id']}/members/all/20":
            return self.author
        if route in {"groups/77/members/20", "groups/77/members/all/20"}:
            return self.group_member
        if route == "projects/1/issues/2":
            return self.issue
        if body is not None:
            self.assertEqual(route, "projects/1/issues/2/notes")
            note = dict(body, id=len(self.notes)+1, author={"id": self.user}, created_at="T", updated_at="T")
            self.notes.append(note)
            return note
        if "/notes?" in route:
            return self.notes[::-1]
        self.assertTrue(route.startswith("projects/1/issues/2/notes/"), route)
        return self.notes[int(route.rsplit("/", 1)[1]) - 1]

    def answer(self, issued, requester_env=None):
        self.args.challenge_note, self.args.operator = issued["challenge_note"], issued["operator"]
        self.user = 20
        self.args.action = "respond"
        with patch.dict(os.environ, requester_env or {}):
            self.args.response_note = admission.run(self.args)["response_note"]
        self.user = 10
        self.args.action = "verify"

    def respond(self):
        self.args.action = "issue"
        self.user = 10
        self.answer(admission.run(self.args))

    def test_verify_once_for_the_configured_channel_and_project(self):
        self.respond()
        self.assertIn("projects/45/members/all/20", self.routes)
        self.project["id"] = 46
        with self.assertRaisesRegex(ValueError, "project or request changed"):
            admission.run(self.args)
        self.project["id"] = 45
        self.notes[-1]["author"]["id"] = 10
        with self.assertRaisesRegex(ValueError, "original GitLab author"):
            admission.run(self.args)
        self.notes[-1]["author"]["id"] = 20
        verdict = admission.run(self.args)
        self.assertTrue(verdict["ready"] and verdict["verified"])
        self.assertEqual(verdict["contact"], self.contact)
        self.assertEqual(verdict["channel"], self.channel)
        self.assertEqual(verdict["instance"], self.instance)
        with self.assertRaisesRegex(ValueError, "No pending"):
            admission.run(self.args)

    def test_concurrent_verifiers_consume_a_response_once(self):
        self.respond()
        start = Barrier(2)

        def verify():
            start.wait(timeout=5)
            try:
                return admission.run(self.args)["verified"]
            except ValueError as error:
                self.assertIn("No pending", str(error))
                return False

        with ThreadPoolExecutor(max_workers=2) as workers:
            first = workers.submit(verify)
            second = workers.submit(verify)
            self.assertCountEqual([first.result(timeout=20), second.result(timeout=20)], [True, False])

    def test_reissuing_during_review_keeps_the_new_challenge_pending(self):
        self.respond()
        replacement = None

        def reissue():
            nonlocal replacement
            args = SimpleNamespace(**vars(self.args))
            args.action = "issue"
            replacement = admission.run(args)

        self.before_verify = reissue
        with self.assertRaisesRegex(ValueError, "No pending challenge"):
            admission.run(self.args)
        self.assertIsNotNone(replacement)
        self.before_verify = lambda: None
        self.answer(replacement)
        self.assertTrue(admission.run(self.args)["verified"])

    def test_lost_reply_to_reissue_leaves_no_usable_proof(self):
        self.respond()
        old = self.args.response_note
        post = admission.AdmissionRequest.post_note

        def lose_reply(*args):
            post(*args)
            raise TimeoutError("GitLab saved the note but the reply was lost")

        self.args.action = "issue"
        with patch.object(admission.AdmissionRequest, "post_note", lose_reply):
            with self.assertRaises(TimeoutError):
                admission.run(self.args)
        self.answer({"challenge_note": self.notes[-1]["id"], "operator": self.user})
        for response in (old, self.args.response_note):
            self.args.response_note = response
            with self.assertRaisesRegex(ValueError, "No pending challenge"):
                admission.run(self.args)
        self.respond()
        self.assertTrue(admission.run(self.args)["verified"])

    def test_changed_reason_stops_final_review_even_without_an_edit_note(self):
        self.respond()

        def revise_reason():
            self.issue["description"] += "\nProject work requiring access: revised purpose"

        self.before_verify = revise_reason
        with self.assertRaisesRegex(ValueError, "changed during review"):
            admission.run(self.args)

    def test_edit_undone_during_verification_requires_fresh_proof(self):
        self.respond()

        def edit_and_restore():
            # The final description matches the original. GitLab records both edits.
            for _ in range(2):
                self.notes.append({"id": len(self.notes)+1, "system": True, "body": "changed the description"})

        self.before_verify = edit_and_restore
        with self.assertRaisesRegex(ValueError, "edited"):
            admission.run(self.args)
        self.before_verify = lambda: None
        self.respond()
        self.assertTrue(admission.run(self.args)["verified"])

    def test_edit_and_reissue_retire_first_response(self):
        self.respond()
        old = self.args.response_note
        self.notes.append({"id": len(self.notes)+1, "system": True, "body": "changed the description"})
        with self.assertRaisesRegex(ValueError, "edited"):
            admission.run(self.args)
        self.respond()
        new = self.args.response_note
        self.args.response_note = old
        with self.assertRaisesRegex(ValueError, "another challenge"):
            admission.run(self.args)
        self.args.response_note = new
        self.assertTrue(admission.run(self.args)["verified"])

    def test_refuse_other_intake_title_and_a_different_instance_path(self):
        self.queue["channels"]["release"] = {"channel": "ch:beef"}
        self.write_queue()
        for title in ("Unrelated confidential issue", "AiRC access request for release"):
            with self.subTest(title=title):
                self.issue["title"] = title
                with self.assertRaisesRegex(ValueError, "issue title|issue label"):
                    admission.run(self.args)
        self.issue["title"] = "AiRC access request for design"
        self.forge["base_url"] = "https://git.example/another"
        with self.assertRaisesRegex(ValueError, "same GitLab instance"):
            admission.run(self.args)
        self.assertNotIn("projects/group%2Fdesign", self.routes)

    def test_refuse_an_unconfigured_reviewer(self):
        self.user = 21
        with self.assertRaisesRegex(ValueError, "authorized reviewer"):
            admission.run(self.args)
        self.assertEqual(self.routes, ["user"])
        self.assertEqual(self.notes, [])

    def test_refuse_public_or_closed_issues(self):
        original = self.issue.copy()
        for changed in ({"confidential": False}, {"state": "closed"}):
            with self.subTest(changed=changed):
                self.issue = {**original, **changed}
                with self.assertRaisesRegex(ValueError, "open and confidential"):
                    admission.run(self.args)

    def test_recheck_lost_eligibility_before_consuming_a_valid_proof(self):
        self.respond()
        self.before_verify = lambda: self.author.update(state="blocked")
        with self.assertRaisesRegex(ValueError, "lacks current access"):
            admission.run(self.args)
        self.before_verify = lambda: None
        self.author["state"] = "active"
        self.assertTrue(admission.run(self.args)["verified"])

    def test_recheck_the_issue_author_and_contact_after_signing(self):
        previous = self.issue.copy()
        for changed in (
            {"author": {"id": 21}},
            {"description": previous["description"].replace(self.contact, "contact:bb")},
            {"state": "closed"},
        ):
            with self.subTest(changed=changed):
                self.issue = previous.copy()
                self.before_verify = lambda: self.issue.update(changed)
                self.respond()
                with self.assertRaisesRegex(ValueError, "during review|open and confidential|lacks current access"):
                    admission.run(self.args)

    def test_refuse_expired_membership(self):
        self.author["expires_at"] = "2000-01-01"
        with self.assertRaisesRegex(ValueError, "lacks current access"):
            admission.run(self.args)

    def test_expiry_after_final_recheck_keeps_the_proof_pending(self):
        self.respond()
        original = admission.review_again
        def recheck(*args):
            original(*args)
            clock.return_value = 2**32
        with patch.object(admission, "review_again", side_effect=recheck), patch.object(admission.time, "time") as clock:
            with self.assertRaisesRegex(ValueError, "expired during review"):
                admission.run(self.args)
        self.assertTrue(admission.run(self.args)["verified"])

    def test_require_the_designated_group_even_with_project_access(self):
        policy = self.queue["channels"]["design"]
        for mode, route in (("direct", "groups/77/members/20"), ("effective", "groups/77/members/all/20")):
            with self.subTest(mode=mode):
                self.routes.clear()
                policy["group"] = {"id": 77, "membership": mode}
                self.write_queue()
                self.group_member["state"] = "blocked"
                with self.assertRaisesRegex(ValueError, "company group membership"):
                    admission.run(self.args)
                self.assertIn(route, self.routes)

    def test_independent_confirmation_applies_even_with_a_valid_signature(self):
        self.queue["channels"]["design"]["independent_confirmation"] = True
        self.write_queue()
        self.respond()
        for contact in (None, "contact:bb"):
            self.args.confirmed_contact = contact
            with self.assertRaisesRegex(ValueError, "independently trusted"):
                admission.run(self.args)
        self.args.confirmed_contact = self.contact
        self.assertTrue(admission.run(self.args)["verified"])

    def test_admin_policy_can_allow_review_without_a_signed_response(self):
        self.args.action = "verify"
        with self.assertRaisesRegex(ValueError, "requires a signed response"):
            admission.run(self.args)
        self.queue["channels"]["design"]["proof"] = False
        self.write_queue()
        self.args.ledger = None
        verdict = admission.run(self.args)
        self.assertTrue(verdict["ready"])
        self.assertFalse(verdict["verified"])

    def test_root_instance_consumes_a_legacy_challenge_from_the_existing_ledger(self):
        old = self.instance
        self.instance = "https://git.example"
        self.queue["instance"] = self.args.instance = self.instance
        self.args.project = self.args.project.replace(old, self.instance)
        self.intake["web_url"] = self.args.project
        self.project["web_url"] = self.project["web_url"].replace(old, self.instance)
        self.forge["base_url"] = self.instance
        self.write_queue()
        issued = admission.run(self.args)
        challenge = admission.challenge_data(self.notes[0])
        challenge.pop("instance")
        challenge.update(version=1, host=urlsplit(self.instance).netloc)
        self.notes[0]["body"] = admission.note_body(admission.CHALLENGE_V1, challenge)
        with closing(sqlite3.connect(self.args.ledger)) as db, db:
            db.execute("UPDATE pending SET challenge=?", [json.dumps(challenge)])
        self.answer(issued)
        self.assertTrue(admission.run(self.args)["verified"])

    def daemon(self, binary, state):
        process = subprocess.Popen(
            [binary, "--state-dir", str(state), "daemon", "run", "--no-relay", "--loopback"],
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
        )
        self.addCleanup(process.wait, 10)
        self.addCleanup(process.terminate)

        def status():
            return REAL_AIRC("daemon", "status")
        return self.wait_for(status)

    def wait_for(self, check):
        deadline = time.monotonic() + 12
        while time.monotonic() < deadline:
            try:
                if result := check():
                    return result
            except ValueError:
                pass
            time.sleep(0.05)
        self.fail("AiRC result did not arrive before the deadline")

    @unittest.skipUnless(os.environ.get("AIRC_ADMISSION_TEST_BIN"), "requires a built airc binary")
    def test_adapter_and_real_cli_grant_with_private_history(self):
        binary = os.environ["AIRC_ADMISSION_TEST_BIN"]
        root = Path(self.tmp.name)
        operator = root / "operator"
        requester = root / "requester"
        passphrase = root / "passphrase"
        passphrase.write_text("local admission test", encoding="utf-8")
        env = {
            "AIRC": binary, "AIRC_STATE_DIR": str(operator),
            "AIRC_PASSPHRASE_FILE": str(passphrase),
        }
        with patch.dict(os.environ, env), patch.object(admission, "airc", REAL_AIRC), \
             patch.object(admission, "run_proof", REAL_PROOF):
            REAL_AIRC("init", "--suite", "hybrid")
            address = self.daemon(binary, operator)["addr"]
            self.channel = REAL_AIRC("channel", "create", "design")["channel"]
            self.args.channel = self.channel
            self.queue["channels"]["design"]["channel"] = self.channel
            self.write_queue()
            REAL_AIRC("channel", "forge", self.channel, "--gitlab", "group/design", "--url", self.instance)
            REAL_AIRC("message", "send", self.channel, "Before admission")
            with patch.dict(os.environ, {"AIRC_STATE_DIR": str(requester)}):
                identity = REAL_AIRC("init", "--suite", "hybrid", "--protect", "--passphrase-file", str(passphrase))
                self.contact = identity["contact"]
            self.issue["description"] = self.issue["description"].replace("contact:aa", self.contact)

            self.answer(admission.run(self.args), {"AIRC_STATE_DIR": str(requester)})
            verdict = admission.run(self.args)
            self.assertTrue(verdict["ready"] and verdict["verified"])

            def roles():
                return {member["identity"]: member["role"]
                        for member in REAL_AIRC("channel", "members", self.channel)["members"]}
            self.assertNotIn(identity["identity"], roles())
            REAL_AIRC("channel", "grant", verdict["channel"], verdict["contact"], "--role", "reader", "--history", "new")
            self.assertEqual(roles()[identity["identity"]], "reader")

            with patch.dict(os.environ, {"AIRC_STATE_DIR": str(requester)}):
                self.daemon(binary, requester)
                REAL_AIRC("peer", "add", address)
                REAL_AIRC("channel", "join", self.channel)
            REAL_AIRC("message", "send", self.channel, "After admission")
            with patch.dict(os.environ, {"AIRC_STATE_DIR": str(requester)}):
                def messages():
                    result = REAL_AIRC("message", "read", self.channel, "--after", "0")
                    return [item["text"] for item in result["items"] if item.get("kind", "chat") == "chat"]
                self.assertEqual(self.wait_for(messages), ["After admission"])
                denied = subprocess.run(
                    [binary, "--json", "message", "send", self.channel, "Reader write"],
                    text=True, capture_output=True, check=False, timeout=15,
                )
                self.assertEqual(denied.returncode, 1)
                self.assertFalse(json.loads(denied.stdout)["ok"])
            self.author["state"] = "blocked"
            self.assertEqual(roles()[identity["identity"]], "reader")
            REAL_AIRC("channel", "revoke", self.channel, identity["identity"])
            self.assertNotIn(identity["identity"], roles())

    def test_form_has_one_role_and_one_contact(self):
        form = self.issue["description"]
        self.assertEqual(admission.signed_fields(form), {"contact": self.contact, "role": "reader", "history": "new"})
        self.assertEqual(admission.signed_fields(form.replace("\n", "\r\n")), admission.signed_fields(form))
        with self.assertRaises(ValueError):
            admission.signed_fields(form + "\ncontact:bb")
