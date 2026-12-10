import unittest
from unittest.mock import patch
from urllib.parse import parse_qs, urlsplit

import request_channel_access as pilot


class AdmissionRequestTest(unittest.TestCase):
    project = {"id": 31, "web_url": "https://git.example/team/intake", "visibility": "private",
               "issues_access_level": "private"}

    def test_shareable_link_prefills_confidential_form_without_identity_or_invitation(self):
        with patch.object(pilot, "get", return_value=self.project) as get:
            url = pilot.request_link(self.project["web_url"], "design-review")
        get.assert_called_once_with("git.example", "projects/team%2Fintake")
        form = urlsplit(url)
        self.assertEqual(form.path, "/team/intake/-/work_items/new")
        query = parse_qs(form.query)
        self.assertEqual(query["issue[confidential]"], ["true"])
        self.assertEqual(query["issue[title]"], ["AiRC access request for design-review"])
        self.assertIn("airc identity show", query["issue[description]"][0])
        self.assertNotIn("contact:", form.query)
        self.assertNotIn("invite:", form.query)

    def test_retry_returns_own_open_confidential_issue(self):
        almost = {"iid": 21, "title": "AiRC access request for design-tools", "confidential": True}
        match = {"iid": 92, "title": "AiRC access request for design", "confidential": True}
        with patch.object(pilot, "get", side_effect=[self.project, [almost] * 100, [match]]) as get:
            url = pilot.request_link(self.project["web_url"], "design", resume=True)
        self.assertEqual(url, self.project["web_url"] + "/-/issues/92")
        for page, call in enumerate(get.call_args_list[1:], 1):
            query = parse_qs(urlsplit(call.args[1]).query)
            self.assertEqual(query["scope"], ["created_by_me"])
            self.assertEqual(query["state"], ["opened"])
            self.assertEqual(query["confidential"], ["true"])
            self.assertEqual(query["page"], [str(page)])

    def test_no_pending_request_returns_form(self):
        with patch.object(pilot, "get", side_effect=[self.project, []]):
            url = pilot.request_link(self.project["web_url"], "design", resume=True)
        self.assertTrue(url.startswith(self.project["web_url"] + "/-/work_items/new?"))

    def test_inaccessible_intake_refuses_to_return_a_form(self):
        with patch.object(pilot, "get", side_effect=ValueError("Access denied")):
            with self.assertRaisesRegex(ValueError, "Access denied"):
                pilot.request_link(self.project["web_url"], "design")

    def test_intake_visibility_and_issue_availability(self):
        for change in ({"visibility": "public"}, {"visibility": "internal"},
                       {"issues_access_level": "disabled"}, {"issues_enabled": False}):
            with self.subTest(change=change), patch.object(pilot, "get", return_value={**self.project, **change}):
                with self.assertRaisesRegex(ValueError, "private GitLab project with issues"):
                    pilot.request_link(self.project["web_url"], "design")

    def test_link_cannot_contain_an_invitation_or_credentials(self):
        for url, channel in ((self.project["web_url"], "invite:example"),
                             ("https://user:password@git.example/team/intake", "design"),
                             (self.project["web_url"] + "?token=example", "design")):
            with self.subTest(url=url, channel=channel), patch.object(pilot, "get") as get:
                with self.assertRaises(ValueError):
                    pilot.request_link(url, channel)
                get.assert_not_called()


if __name__ == "__main__":
    unittest.main()
