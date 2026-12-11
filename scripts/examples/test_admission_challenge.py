import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

import admission_challenge as pilot


class AdmissionProofTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.args = SimpleNamespace(action="issue", project="https://git.example/group/intake", issue=2,
                                    channel="ch:abc", ledger=Path(self.tmp.name)/"ledger")
        self.context = dict(host="git.example", intake_project=1, issue=2, requester=20,
                            channel="ch:abc", contact="contact:aa", role="reader", history="new")
        self.user = 10
        self.project = 45
        self.notes = []
        self.start("scope", lambda *unused: (dict(self.context), "projects/1/issues/2"))
        self.start("configured_project", lambda unused: self.project)
        self.start("gitlab", self.gitlab)
        self.start("run_proof", lambda action, challenge, *sig: {"signature": "abcd"} if action=="sign-admission"
                   else {"verified": sig == ("abcd",)})

    def start(self, name, replacement):
        mocked = patch.object(pilot, name, replacement)
        mocked.start()
        self.addCleanup(mocked.stop)

    def gitlab(self, host, route, body=None):
        if route == "user":
            return {"id": self.user}
        if body is not None:
            note = dict(body, id=len(self.notes)+1, author={"id":self.user}, created_at="T", updated_at="T")
            self.notes.append(note)
            return note
        if "/notes?" in route:
            return self.notes[::-1]
        return self.notes[int(route.rsplit("/",1)[1])-1]

    def respond(self):
        self.args.action = "issue"
        self.user = 10
        issued = pilot.run(self.args)
        self.args.challenge_note, self.args.operator = issued["challenge_note"], issued["operator"]
        self.user = 20
        self.args.action = "respond"
        self.args.response_note = pilot.run(self.args)["response_note"]
        self.user = 10
        self.args.action = "verify"

    def test_verify_once_and_reject_other_author_and_project(self):
        self.respond()
        self.project = 46
        with self.assertRaisesRegex(ValueError, "project or request changed"):
            pilot.run(self.args)
        self.project = 45
        self.notes[-1]["author"]["id"] = 10
        with self.assertRaisesRegex(ValueError, "original GitLab author"):
            pilot.run(self.args)
        self.notes[-1]["author"]["id"] = 20
        self.assertTrue(pilot.run(self.args)["verified"])
        with self.assertRaisesRegex(ValueError,"No pending"):
            pilot.run(self.args)

    def test_edit_and_reissue_retire_first_response(self):
        self.respond()
        old = self.args.response_note
        self.notes.append({"id":len(self.notes)+1,"system":True,"body":"changed the description"})
        with self.assertRaisesRegex(ValueError,"edited"):
            pilot.run(self.args)
        self.respond()
        new = self.args.response_note
        self.args.response_note = old
        with self.assertRaisesRegex(ValueError,"another challenge"):
            pilot.run(self.args)
        self.args.response_note = new
        self.assertTrue(pilot.run(self.args)["verified"])

    def test_form_has_one_role_and_one_contact(self):
        form = f"Requested role (reader or writer): reader\n\n{pilot.CONTACT_FIELD}\ncontact:aa"
        self.assertEqual(pilot.signed_fields(form), {"contact":"contact:aa","role":"reader","history":"new"})
        self.assertEqual(pilot.signed_fields(form.replace("\n", "\r\n")), pilot.signed_fields(form))
        with self.assertRaises(ValueError):
            pilot.signed_fields(form+"\ncontact:bb")

    def test_note_round_trip(self):
        doc = {"v": 1, "role": "reader"}
        self.assertEqual(pilot.note_data({"body":pilot.note_body(pilot.CHALLENGE,doc),"created_at":"T","updated_at":"T"},pilot.CHALLENGE),doc)


class ConfiguredProjectTest(unittest.TestCase):
    context = {"host": "git.example", "channel": "ch:abc", "requester": 20}
    channel = {
        "channel": "ch:abc",
        "kind": "group",
        "member": True,
        "forge": {
            "provider": "gitlab",
            "base_url": "https://git.example",
            "repository": "group/design",
        },
    }

    def test_checks_membership_in_the_channels_project(self):
        project = {"id": 45}
        member = {"id": 20, "state": "active", "access_level": 10}
        with patch.object(pilot, "airc", return_value={"channels": [self.channel]}), \
             patch.object(pilot, "gitlab", side_effect=[project, member]) as api:
            self.assertEqual(pilot.configured_project(self.context), 45)
        self.assertEqual([call.args for call in api.call_args_list], [
            ("git.example", "projects/group%2Fdesign"),
            ("git.example", "projects/45/members/all/20"),
        ])

    def test_refuses_membership_from_a_different_host(self):
        with patch.object(pilot, "airc", return_value={"channels": [self.channel]}), \
             patch.object(pilot, "gitlab") as api:
            with self.assertRaisesRegex(ValueError, "must use the same host"):
                pilot.configured_project({**self.context, "host": "other.example"})
        api.assert_not_called()

    def test_refuses_an_inactive_or_ineligible_member(self):
        valid = {"id": 20, "state": "active", "access_level": 10}
        for changed in ({"id": 21}, {"state": "blocked"}, {"access_level": 5}):
            with self.subTest(changed=changed), \
                 patch.object(pilot, "airc", return_value={"channels": [self.channel]}), \
                 patch.object(pilot, "gitlab", side_effect=[{"id": 45}, {**valid, **changed}]):
                with self.assertRaisesRegex(ValueError, "lacks current access"):
                    pilot.configured_project(self.context)
