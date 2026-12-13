import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import Mock, patch

import forge_bridge as bridge


OWNER = "0001:aa"
AGENT = "0001:bb"


class BridgeTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.path = Path(directory.name) / "state.json"
        self.config = bridge.Config(
            "team/project", "ch:room", AGENT, directory.name,
            authors=(OWNER,), actions=("comment", "merge"),
        )
        self.state = bridge.State(self.path)
        self.airc = Mock()
        self.github = Mock()
        self.github.call.return_value = (None, None)

    def task(self, author=OWNER, repo="team/project", mentioned=True):
        request = {
            "author": author,
            "text": json.dumps({
                "repository": repo, "recipient": AGENT, "forge_action": "comment",
                "number": 7, "body": "a comment",
            }),
        }
        # API version 2 leaves `addressed` out when false and `mentions`
        # when empty.
        if mentioned:
            request.update(addressed=True, mentions=[AGENT])
        return {"task": "msg:task", "request": request}

    def test_requires_an_authorized_author_recipient_and_repository(self):
        for task in [self.task(author="other"), self.task(repo="else/where"), self.task(mentioned=False)]:
            self.airc.call.return_value = {"tasks": [task]}
            bridge.handle_tasks(self.config, self.state, self.airc, self.github)
        self.github.call.assert_not_called()

        self.airc.call.return_value = {"tasks": [self.task()]}
        bridge.handle_tasks(self.config, self.state, self.airc, self.github)
        self.github.call.assert_called_once_with("POST", "/issues/7/comments", {"body": "a comment"})
        self.assertEqual(self.airc.call.call_args.kwargs["text"], "GitHub comment accepted for team/project#7")
        # A result can disappear after later membership or fork evidence.
        # The retained result is retried without doing the GitHub action again.
        self.airc.call.return_value = {"tasks": []}
        bridge.handle_tasks(self.config, bridge.State(self.path), self.airc, self.github)
        self.airc.call.return_value = {"tasks": [self.task()]}
        bridge.handle_tasks(self.config, bridge.State(self.path), self.airc, self.github)
        self.github.call.assert_called_once()

    def test_cli_json_envelope_and_stdin(self):
        response = Mock(returncode=0, stdout='{"ok":true,"result":{"identity":"agent"}}')
        with patch.dict(bridge.os.environ, {"GITHUB_TOKEN": "secret", "GITLAB_TOKEN": "secret"}):
            with patch.object(bridge.subprocess, "run", return_value=response) as run:
                self.assertEqual(bridge.Airc(self.config).call("daemon", "status"), {"identity": "agent"})
        self.assertEqual(run.call_args.args[0][-2:], ["daemon", "status"])
        self.assertNotIn("GITHUB_TOKEN", run.call_args.kwargs["env"])
        self.assertNotIn("GITLAB_TOKEN", run.call_args.kwargs["env"])

    def test_restart_reports_an_uncertain_action_without_retrying_it(self):
        self.state.value["tasks"]["msg:task"] = [False, "Previous attempt is uncertain."]
        self.state.store()
        recovered = bridge.State(self.path)
        self.airc.call.return_value = {"tasks": [self.task()]}
        bridge.handle_tasks(self.config, recovered, self.airc, self.github)
        self.github.call.assert_not_called()
        args, kwargs = self.airc.call.call_args
        self.assertIn("--failed", args)
        self.assertEqual(kwargs["text"], "Previous attempt is uncertain.")

    def test_event_baseline_and_replay_do_not_repost(self):
        bridge.publish(self.config, self.state, self.airc, "repository", [("1", "already there")])
        self.airc.call.assert_not_called()
        records = [("1", "already there"), ("2", "new event")]
        bridge.publish(self.config, self.state, self.airc, "repository", records)
        bridge.publish(self.config, bridge.State(self.path), self.airc, "repository", records)
        self.airc.call.assert_called_once()
        self.assertEqual(self.airc.call.call_args.kwargs["text"], "new event")

    def test_configuration_rejects_a_string_allowlist(self):
        with self.assertRaises(bridge.BridgeError):
            bridge.Config("team/project", "ch:room", AGENT, "/tmp", authors=OWNER, actions=["comment"])

    def test_cancellation_visible_before_dispatch_prevents_the_action(self):
        self.airc.call.side_effect = [{"tasks": [self.task()]}, {"tasks": []}]
        bridge.handle_tasks(self.config, self.state, self.airc, self.github)
        self.github.call.assert_not_called()

    def test_origin_binding_prevents_cross_forge_dispatch(self):
        config = bridge.Config(
            "team/project", "ch:room", AGENT, "/tmp", provider="gitlab",
            actions=["comment"], authors=[OWNER],
        )
        payload = {
            "repository": config.repo, "recipient": AGENT, "provider": "github",
            "api": "https://api.github.com", "forge_action": "comment",
        }
        self.assertFalse(bridge.targets_bridge(dict(payload), config))
        payload["provider"] = "gitlab"
        self.assertFalse(bridge.targets_bridge(dict(payload), config))
        payload["api"] = "https://gitlab.com/api/v4"
        self.assertTrue(bridge.targets_bridge(payload, config))

    def test_gitlab_event_retry_keys_distinguish_instance_paths(self):
        keys = []
        for path in ("A", "a"):
            config = bridge.Config(
                "team/project", "ch:room", AGENT, "/tmp", provider="gitlab",
                api=f"https://gitlab.example/{path}/api/v4",
            )
            self.state.value["events"].clear()
            bridge.publish(config, self.state, self.airc, "project", [])
            bridge.publish(config, self.state, self.airc, "project", [("1", "event")])
            args = self.airc.call.call_args.args
            keys.append(args[args.index("--idem") + 1])
        self.assertNotEqual(*keys)

    def test_rate_limit_defers_the_action_without_recording_a_failure(self):
        self.airc.call.return_value = {"tasks": [self.task()]}
        self.github.ready.return_value = False
        bridge.handle_tasks(self.config, self.state, self.airc, self.github)
        self.github.call.assert_not_called()
        self.assertEqual(self.state.value["tasks"], {})

        self.github.ready.return_value = True
        bridge.handle_tasks(self.config, self.state, self.airc, self.github)
        self.github.call.assert_called_once()

    def test_gitlab_routes_nested_projects_actions_and_events(self):
        config = bridge.Config(
            "team/platform/project", "ch:room", AGENT, "/tmp", provider="gitlab",
            actions=["comment"], authors=[OWNER],
        )
        client = bridge.ForgeClient(config, "keep-private")
        self.assertEqual(client.base, "https://gitlab.com/api/v4/projects/team%2Fplatform%2Fproject")
        self.assertEqual(client.headers["PRIVATE-TOKEN"], "keep-private")
        plan = bridge.action_plan({
            "forge_action": "comment", "number": 19, "target": "merge_request", "body": "approved",
        }, config.actions, config.provider)
        self.assertEqual(plan, ("POST", "/merge_requests/19/notes", {"body": "approved"}))
        self.assertEqual(
            bridge.action_plan({"forge_action": "rerun", "number": 98}, ["rerun"], "gitlab"),
            ("POST", "/pipelines/98/retry", None),
        )
        caption = bridge.describe_gitlab({
            "target_type": "MergeRequest", "target_iid": 19,
            "action_name": "opened", "target_title": "Update CI",
        }, config.repo)
        self.assertIn("team/platform/project!19", caption)

    def test_merge_requires_expected_sha(self):
        with self.assertRaises(bridge.BridgeError):
            bridge.action_plan({"forge_action": "merge", "number": 12}, ("merge",))
        head = "a" * 40
        plan = bridge.action_plan({"forge_action": "merge", "number": 12, "head": head}, ("merge",))
        self.assertEqual(plan, ("PUT", "/pulls/12/merge", {"sha": head}))


if __name__ == "__main__":
    unittest.main()
