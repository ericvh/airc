import unittest
from unittest.mock import patch
from urllib.parse import parse_qs, urlsplit

import gitlab_admission as gitlab
import request_channel_access as intake


class AdmissionRequestTest(unittest.TestCase):
    project = {"id": 31, "web_url": "https://git.example/team/intake", "visibility": "private",
               "issues_access_level": "private"}

    def test_shareable_link_prefills_confidential_form_without_identity_or_invitation(self):
        with patch.object(gitlab, "call", return_value=self.project) as get:
            url = intake.request_link(self.project["web_url"], "design-review")
        get.assert_called_once_with("https://git.example", "projects/team%2Fintake")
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
        with patch.object(gitlab, "call", side_effect=[self.project, [almost] * 100, [match]]) as get:
            url = intake.request_link(self.project["web_url"], "design", resume=True)
        self.assertEqual(url, self.project["web_url"] + "/-/issues/92")
        for page, call in enumerate(get.call_args_list[1:], 1):
            query = parse_qs(urlsplit(call.args[1]).query)
            self.assertEqual(query["scope"], ["created_by_me"])
            self.assertEqual(query["state"], ["opened"])
            self.assertEqual(query["confidential"], ["true"])
            self.assertEqual(query["page"], [str(page)])

    def test_no_pending_request_returns_form(self):
        with patch.object(gitlab, "call", side_effect=[self.project, []]):
            url = intake.request_link(self.project["web_url"], "design", resume=True)
        self.assertTrue(url.startswith(self.project["web_url"] + "/-/work_items/new?"))

    def test_inaccessible_intake_refuses_to_return_a_form(self):
        with patch.object(gitlab, "call", side_effect=ValueError("Access denied")):
            with self.assertRaisesRegex(ValueError, "Access denied"):
                intake.request_link(self.project["web_url"], "design")

    def test_intake_visibility_and_issue_availability(self):
        for change in ({"visibility": "public"}, {"visibility": "internal"},
                       {"issues_access_level": "disabled"}, {"issues_enabled": False}):
            with self.subTest(change=change), patch.object(gitlab, "call", return_value={**self.project, **change}):
                with self.assertRaisesRegex(ValueError, "private GitLab project with issues"):
                    intake.request_link(self.project["web_url"], "design")

    def test_link_cannot_contain_an_invitation_or_credentials(self):
        for url, channel in ((self.project["web_url"], "invite:example"),
                             ("https://user:password@git.example/team/intake", "design"),
                             (self.project["web_url"] + "?token=example", "design")):
            with self.subTest(url=url, channel=channel), patch.object(gitlab, "call") as get:
                with self.assertRaises(ValueError):
                    intake.request_link(url, channel)
                get.assert_not_called()

    def test_lookup_refuses_a_different_project_on_the_same_instance(self):
        other = {**self.project, "web_url": "https://git.example/team/other"}
        with patch.object(gitlab, "call", return_value=other):
            with self.assertRaisesRegex(ValueError, "different GitLab project"):
                intake.request_link(self.project["web_url"], "design")

    def test_the_deployment_prefix_is_separate_from_the_repository(self):
        instance = "https://git.example/gitlab"
        project = {**self.project, "web_url": instance + "/team/intake"}
        with patch.object(gitlab, "call", return_value=project) as get:
            link = intake.request_link(project["web_url"], "design", instance=instance)
        get.assert_called_once_with(instance, "projects/team%2Fintake")
        self.assertEqual(urlsplit(link).path, "/gitlab/team/intake/-/work_items/new")

    def test_api_request_uses_the_full_instance_base(self):
        instance = "https://git.example:8443/gitlab"
        with patch.dict("os.environ", {"AIRC_GITLAB_TOKEN": "fixture", "AIRC_GITLAB_INSTANCE": instance}), \
             patch.object(gitlab, "build_opener") as build:
            opener = build.return_value
            opener.open.return_value.__enter__.return_value.read.return_value = b'{"id":20}'
            self.assertEqual(gitlab.call(instance, "user"), {"id": 20})
        request = opener.open.call_args.args[0]
        self.assertEqual(request.full_url, instance + "/api/v4/user")
        self.assertEqual(request.get_header("Private-token"), "fixture")
        self.assertIsInstance(build.call_args.args[0], gitlab.NoRedirect)

    def test_credentials_are_bound_to_the_exact_instance_path(self):
        instance = "https://git.example/gitlab"
        with patch.dict("os.environ", {"AIRC_GITLAB_TOKEN": "fixture", "AIRC_GITLAB_INSTANCE": instance}), \
             patch.object(gitlab, "build_opener") as opener:
            with self.assertRaisesRegex(ValueError, "exact GitLab instance"):
                gitlab.call("https://git.example/another", "user")
        opener.assert_not_called()


if __name__ == "__main__":
    unittest.main()
