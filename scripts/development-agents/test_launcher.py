"""Local approval, recovery and lifecycle checks. No Docker or model login required."""

import json
import os
import subprocess
import tempfile
import time
import tomllib
import unittest
from pathlib import Path
from unittest.mock import Mock, patch

import deploy
import launch
import participant
import runtime
import source
import workspace


class LauncherTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        with patch("runtime.images", return_value={}):
            self.state = runtime.assignment("a" * 40, "codex")
        self.state.update(
            phase="prepared",
            used=False,
            scope=launch.SCOPE,
            handover="Read only",
            checkpoint="clean",
            minutes=1,
            channel="ch",
            stream="sub",
            owner="owner",
            identity="agent",
        )

    def test_direct_questions_survive_an_empty_inbox_and_need_a_real_answer(self):
        parent = {
            "id": "review",
            "kind": "chat",
            "author": "agent",
            "owner": "owner",
            "sub": "sub",
            "addressed": False,
            "refers_to": None,
            "text": "Review",
            "timestamp_ms": 1,
        }
        question = dict(
            parent,
            id="question",
            author="peer",
            refers_to="review",
            addressed=True,
            mentions=[],
            text="Which branch?",
            timestamp_ms=2,
        )
        items = [parent, question]
        with patch("participant.agent", return_value={"items": items}) as read:
            self.assertEqual(participant.thread_questions(self.state), [("question", "review")])
            read.assert_called_once_with(
                self.state, "message", "history", "ch", "--sub", "sub", "--limit", "100"
            )
            self.assertEqual(participant.thread_questions(self.state, handled={"question"}), [])
            self.assertEqual(participant.thread_questions(self.state, since_ms=3), [])
            items.append(dict(parent, id="answer", refers_to="question"))
            self.assertEqual(participant.thread_questions(self.state), [])

    def test_follow_up_requires_the_right_parent_and_scope(self):
        question = {
            "id": "question",
            "kind": "chat",
            "author": "peer",
            "owner": "owner",
            "sub": "sub",
            "addressed": True,
            "refers_to": "older",
            "text": "Which branch?",
            "timestamp_ms": 2,
        }
        root = dict(question, id="older", author="agent", refers_to=None)
        page = {"items": [question]}
        thread = {"root": root, "replies": [question]}
        with patch("participant.agent", side_effect=[page, thread, page, thread]):
            self.assertEqual(participant.thread_questions(self.state), [("question", "older")])
            root["author"] = "someone-else"
            self.assertEqual(participant.thread_questions(self.state), [])
        for change in (
            {"owner": "unrelated"},
            {"sub": "unrelated"},
            {"addressed": False},
            {"author": "agent"},
            {"text": "Thanks"},
            {"kind": "reaction"},
            {"refers_to": None},
        ):
            with patch("participant.agent", return_value={"items": [dict(question, **change)]}):
                self.assertEqual(participant.thread_questions(self.state), [])

    def test_agent_names_are_stable_and_skip_taken_names(self):
        name = participant.agent_name("new agent", [])
        self.assertEqual(name, participant.agent_name("new agent", ["Hugo"]))
        adjective, thinker = name.split()
        self.assertIn(adjective, participant.ADJECTIVES)
        self.assertIn(thinker, participant.THINKERS)
        self.assertNotEqual(name, participant.agent_name("new agent", [name.upper()]))
        with (
            patch("participant.ADJECTIVES", ["Jolly"]),
            patch("participant.THINKERS", ["Gödel"]),
        ):
            self.assertEqual(participant.agent_name("new agent", []), "Jolly Gödel")
            with self.assertRaisesRegex(RuntimeError, "in use"):
                participant.agent_name("new agent", ["JOLLY GÖDEL"])

    def test_existing_card_is_preserved(self):
        self.state.update(helper=True, fixture=True, owner_dir=str(self.root))
        card = {
            "identity": self.state["identity"],
            "owner": self.state["owner"],
            "kind": "agent",
            "kind_verified": True,
            "display_name": "A custom name",
        }
        with (
            patch("participant.membership", return_value=True),
            patch("participant.owner", side_effect=[{"cards": [card]}, card]) as owner,
        ):
            participant.ensure_card(self.state)
        self.assertEqual(self.state["display_name"], card["display_name"])
        self.assertEqual([c.args[2] for c in owner.call_args_list], ["list", "show"])

    def test_record_roundtrip_and_version(self):
        runtime.save(self.root, self.state)
        self.assertEqual(runtime.load(self.root), self.state)
        old = {k: v for k, v in self.state.items() if k not in ("follow", "read_channels")}
        old["version"] = 1
        runtime.save(self.root, old)
        migrated = runtime.load(self.root)
        self.assertEqual(migrated, self.state)
        runtime.save(self.root, migrated)
        self.assertEqual(json.loads((self.root / "record.v1.json").read_text()), old)
        runtime.save(self.root, {**self.state, "version": 3})
        with self.assertRaisesRegex(RuntimeError, "version"):
            runtime.load(self.root)

    def test_one_session(self):
        with (
            runtime.locked(self.root),
            self.assertRaises(BlockingIOError),
            runtime.locked(self.root),
        ):
            self.fail("Second writer acquired the lock")

    def test_retry_read_only_membership_timeout_once_from_the_owner(self):
        with (
            patch(
                "participant.membership", side_effect=[True, runtime.CommandTimeout(), True, True]
            ) as grant,
            patch("participant.agent", return_value={}),
            patch("participant.check_identity") as identity,
            patch("participant.stream_active", return_value=True),
            patch("participant.check_disk") as disk,
        ):
            participant.verify(self.state, directory=self.root)
            self.assertEqual(grant.call_count, 4)
            self.assertEqual(identity.call_count, 2)
            disk.assert_called_once()

    def test_timeout_does_not_hide_revocation_or_repeat_forever(self):
        for second in [False, runtime.CommandTimeout()]:
            with (
                patch(
                    "participant.membership", side_effect=[runtime.CommandTimeout(), second]
                ) as grant,
                self.assertRaises(RuntimeError),
            ):
                participant.verify(self.state, directory=self.root)
            self.assertEqual(grant.call_count, 2)
        (self.root / "cancel").touch()
        with (
            patch("participant.membership", side_effect=runtime.CommandTimeout()) as grant,
            self.assertRaisesRegex(RuntimeError, "Cancelled"),
        ):
            participant.verify(self.state, directory=self.root)
        grant.assert_called_once()

    def test_approval_is_not_reusable(self):
        with self.assertRaisesRegex(RuntimeError, "unused approval"):
            launch.supervise(self.root, {**self.state, "used": True})

    def test_patch_stages_offline_and_records_tree(self):
        with (
            patch("runtime.mount", return_value="work"),
            patch("runtime.container", return_value="b" * 40) as stage,
        ):
            runtime.stage_patch(self.state, b"reviewed diff")
        self.assertIn("--network=none", stage.call_args.args)
        self.assertEqual(stage.call_args.kwargs["data"], b"reviewed diff")
        self.assertEqual(self.state["tree"], "b" * 40)
        self.assertEqual(self.state["base"], "a" * 40)

    def test_invalid_patch_size(self):
        for data in (b"", b"x" * (2 * 1024 * 1024 + 1)):
            with self.assertRaisesRegex(RuntimeError, "public diff"):
                runtime.stage_patch(self.state, data)

    def test_changed_provider_scope(self):
        with self.assertRaisesRegex(RuntimeError, "scope"):
            launch.supervise(self.root, {**self.state, "destinations": ["other"]})

    def test_changed_checkpoint(self):
        with (
            patch("launch.checkpoint", return_value="dirty"),
            self.assertRaisesRegex(RuntimeError, "Checkout changed"),
        ):
            launch.supervise(self.root, self.state)

    def test_cancel_and_expiry_interrupt_active_job(self):
        job = Mock()
        job.poll.return_value = None
        for remaining in (-1, 30):
            if remaining > 0:
                (self.root / "cancel").touch()
            self.state["run_deadline"] = time.time() + remaining
            with self.assertRaisesRegex(RuntimeError, "Cancelled"):
                launch.monitor(job, self.root, self.state)

    def test_missing_membership_interrupts_active_job(self):
        job = Mock()
        job.poll.return_value = None
        self.state["run_deadline"] = time.time() + 30
        with (
            patch("participant.membership", return_value=False),
            self.assertRaisesRegex(RuntimeError, "grant"),
        ):
            launch.monitor(job, self.root, self.state)

    def test_interruption_consumes_approval_and_stops_assignment(self):
        with (
            patch("launch.checkpoint", return_value="clean"),
            patch("launch.verify"),
            patch("launch.thread_questions", return_value=[]),
            patch("launch.dev"),
            patch("launch.probe", return_value="ready"),
            patch("launch.relay", side_effect=RuntimeError("lost relay")),
            patch("launch.stop") as stop,
        ):
            with self.assertRaisesRegex(RuntimeError, "lost relay"):
                launch.supervise(self.root, self.state)
            stop.assert_called_once()
        record = runtime.load(self.root)
        self.assertTrue(record["used"])
        self.assertEqual(record["phase"], "interrupted")

    def test_missing_or_replaced_volume(self):
        with (
            patch("runtime.docker", return_value=json.dumps([{"Labels": {}}])),
            self.assertRaisesRegex(RuntimeError, "resource"),
        ):
            runtime.mount(self.state, "work")

    def test_source_pages_only_indexed_regular_files(self):
        with patch(
            "source.git", return_value=b"100644 blob abc\tdoc\0" + b"120000 blob def\tlink\0"
        ):
            index = source.files(self.state["base"])
        self.assertEqual(index, {"doc": "abc"})
        with patch("source.git", side_effect=[b"16001", b"a" * 16001]):
            page = source.read(index, {"path": "doc", "offset": 16000})
        self.assertEqual(page, {"text": "a", "next": None})
        for path in ("link", ".git/config", "../private"):
            with self.assertRaises(KeyError):
                source.read(index, {"path": path})

    def test_default_codex_profile(self):
        command = launch.host_command(self.state)
        self.assertIn("read-only", command)
        self.assertEqual(command[command.index("--disable") + 1], "apps")
        self.assertIn('web_search="disabled"', command)

    def test_noninteractive_task_reporting_uses_only_named_tools(self):
        reporting = {"send", "read", "ack", "progress", "result", "react"}
        for sandbox in ("read-only", "workspace-write"):
            command = launch.host_command({**self.state, "sandbox": sandbox})
            overrides = [command[i + 1] for i, arg in enumerate(command) if arg == "-c"]
            config = tomllib.loads("\n".join(overrides))
            self.assertEqual(
                config["mcp_servers"],
                {"airc": {"tools": {tool: {"approval_mode": "approve"} for tool in reporting}}},
            )
            self.assertNotIn("approval_policy", config)
            self.assertEqual(command[-1], "-")
        claude = launch.host_command({**self.state, "host": "claude"})
        allowed = claude[claude.index("--allowedTools") + 1].split(",")
        reads = {
            "status",
            "channels",
            "members",
            "cards",
            "channel_guide",
            "inbox",
            "tasks",
            "fetch_message",
            "timeline",
            "thread",
            "activity",
        }
        self.assertCountEqual(allowed, [f"mcp__airc__{name}" for name in reporting | reads])

    def test_workspace_has_its_own_commands(self):
        self.state["sandbox"] = "workspace-write"
        self.assertIn("read-only", launch.host_command(self.state))
        self.assertIn("run_in_workspace", launch.instructions(self.state))
        self.assertIn("No remote push", launch.instructions(self.state))
        self.assertNotIn("run_in_workspace", launch.instructions({"base": "abc"}))
        for seconds in (0, 1501, True):
            with self.assertRaises(ValueError):
                workspace.execute({"command": "true", "seconds": seconds})

    def test_key_is_durable_and_missing_half_is_not_replaced(self):
        key = self.root / "deploy" / "id_ed25519"
        with patch.object(deploy, "KEY", key):
            info = deploy.key_info(create=True)
            self.assertEqual(info, deploy.key_info(create=True))
            public = key.with_suffix(".pub")
            public.unlink()
            with self.assertRaisesRegex(RuntimeError, "Missing"):
                deploy.key_info(create=True)
            self.assertFalse(public.exists())

    def test_registration_is_idempotent(self):
        key = "ssh-ed25519 public"
        existing = {"key": key, "title": deploy.TITLE, "read_only": False}
        with patch("deploy.run", return_value=json.dumps([[existing]])) as gh:
            deploy.register(key + " label")
            self.assertEqual(gh.call_count, 1)
            with self.assertRaisesRegex(RuntimeError, "different"):
                deploy.register("ssh-ed25519 other")

    def test_branch_push_requires_authorisation_and_fixed_branch(self):
        head = "b" * 40
        with self.assertRaisesRegex(RuntimeError, "approval"):
            deploy.push(self.state, head, b"bundle")
        self.state.update(push_approved=True, fixture=True)
        with self.assertRaisesRegex(RuntimeError, "approval"):
            deploy.push(self.state, head, b"bundle")
        self.state.update(fixture=False, branch="master")
        with self.assertRaisesRegex(RuntimeError, "branch"):
            deploy.push(self.state, head, b"bundle")

    def test_push_approval_is_limited_to_one_coding_session(self):
        self.state.update(fixture=False, sandbox="workspace-write")
        with patch("deploy.check_access"), patch("launch.checkpoint", return_value="dirty"):
            for mode, target in (
                ("master", "master"),
                ("branch", self.state["branch"]),
                (None, None),
            ):
                with self.assertRaisesRegex(RuntimeError, "Checkout changed"):
                    launch.supervise(self.root, self.state, push=mode)
                self.assertEqual(self.state["push_target"], target)
                self.assertEqual(self.state["push_approved"], target is not None)
                if target:
                    self.assertIn(f"publish to {target}", launch.instructions(self.state))
        for sandbox, fixture in (("read-only", False), ("workspace-write", True)):
            self.state.update(sandbox=sandbox, fixture=fixture)
            with self.assertRaisesRegex(RuntimeError, "live coding"):
                launch.supervise(self.root, self.state, push="master")

    def test_master_requires_explicit_destination(self):
        head = "b" * 40
        self.state.update(sandbox="workspace-write", fixture=False, push_target="master")
        with self.assertRaisesRegex(RuntimeError, "approval"):
            deploy.push(self.state, head, b"bundle")
        self.state.update(push_approved=True, push_target="other")
        with self.assertRaisesRegex(RuntimeError, "destination"):
            deploy.push(self.state, head, b"bundle")

    def test_publication_fast_forwards_master_once_and_preserves_competing_work(self):
        remote = self.root / "remote.git"
        runtime.run("git", "init", "-q", "--bare", "-b", "master", remote)
        git = ["git", "-C", remote, "-c", "user.name=Test", "-c", "user.email=test@example.org"]
        tree = runtime.run(*git, "mktree", data=b"")
        base = runtime.run(*git, "commit-tree", tree, "-m", "Base")
        runtime.run(*git, "update-ref", "refs/heads/master", base)
        self.state.update(base=base, sandbox="workspace-write", fixture=False, push_approved=True)
        intermediate = None

        def local_delivery(*args, command, data, **kwargs):
            with tempfile.TemporaryDirectory() as tmp, patch.dict(os.environ, TMPDIR=tmp):
                if intermediate:
                    # Advance master after the preflight lookup, just before Git opens the push.
                    os.environ.update(TEST_REMOTE=str(remote), TEST_TIP=intermediate)
                    command[2] = """
                    git() {
                        if test "$1" = push; then
                            command git -C "$TEST_REMOTE" update-ref refs/heads/master "$TEST_TIP"
                        fi
                        command git "$@"
                    }
                    """ + command[2]
                return runtime.run(*command, data=data)

        def publish(message, destination="master", dry_run=False):
            head = runtime.run(*git, "commit-tree", tree, "-p", intermediate or base, "-m", message)
            runtime.run(*git, "update-ref", "refs/heads/topic", head)
            bundle = subprocess.check_output([*git, "bundle", "create", "-", f"{base}..topic"])
            self.state["push_target"] = destination
            return deploy.push(self.state, head, bundle, dry_run=dry_run)

        with (
            patch.object(deploy, "REMOTE", remote.as_uri()),
            patch("deploy.transport", return_value=[]),
            patch("deploy.container", side_effect=local_delivery),
        ):
            publish("Preview", dry_run=True)
            self.assertEqual(runtime.run(*git, "rev-parse", "master"), base)
            first = publish("First")
            with self.assertRaisesRegex(RuntimeError, "differs"):
                publish("Concurrent")
            branch = self.state["branch"]
            second = publish("Second", branch)
            with self.assertRaises(RuntimeError):
                publish("Duplicate", branch)
            self.assertEqual(runtime.run(*git, "rev-parse", "master"), first)
            self.assertEqual(runtime.run(*git, "rev-parse", branch), second)
            self.state["base"] = base = first
            intermediate = runtime.run(*git, "commit-tree", tree, "-p", base, "-m", "Intermediate")
            with self.assertRaises(RuntimeError):
                publish("Includes intermediate")
            self.assertEqual(runtime.run(*git, "rev-parse", "master"), intermediate)

    def test_dirty_checkout_is_never_published(self):
        with (
            patch("deploy.worker", side_effect=[self.state["branch"], " M file"]),
            self.assertRaisesRegex(RuntimeError, "Uncommitted"),
        ):
            deploy.publication(self.state)

    def test_uncertain_delivery_records_commit_for_review(self):
        head = "b" * 40
        self.state["run_deadline"] = time.time() + 100
        with (
            patch("deploy.publication", return_value=(head, b"bundle")),
            patch("launch.verify"),
            patch("deploy.push", side_effect=RuntimeError("interrupted")),
            self.assertRaisesRegex(RuntimeError, "interrupted"),
        ):
            launch.publish(self.root, self.state)
        record = runtime.load(self.root)
        self.assertEqual(record["delivery"], "pending")
        self.assertEqual(record["commit"], head)


if __name__ == "__main__":
    unittest.main()
