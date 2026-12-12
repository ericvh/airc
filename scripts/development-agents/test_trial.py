"""Cooperative pause, offline verification and group resume with synthetic records."""

import io
import tempfile
import threading
import time
import unittest
from contextlib import redirect_stdout
from pathlib import Path
from unittest.mock import Mock, patch

import delivery
import launch
import runtime as r
import service
import trial


class TrialControl(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.leader = self.root / "integrator"
        self.end = int(time.time()) + 1800
        ids = {"integrator": "a" * 32, "review": "b" * 32, "writer": "c" * 32}
        roster = {
            "uids": ids,
            "end": self.end,
            "integrator": "integrator",
            "reviewer": "review",
            "writers": ["writer"],
            "reviewer_id": "review",
        }
        for name, uid in ids.items():
            folder = self.root / name
            folder.mkdir()
            reviewer = name == "review"
            integrator = name == "integrator"
            o = {"end": self.end, "review": reviewer}
            if integrator:
                o.update(
                    publication_contract="slot", jobs={"head": {"state": "testing", "number": 20}}
                )
            elif reviewer:
                o.update(review_in_flight={"head": "incoming"}, in_turn=True)
            else:
                o.update(in_turn=True, lease=["task", "roadmap", "4"])
            r.save(
                folder,
                {
                    "version": 2,
                    "disk_mib": 512,
                    "name": "airc-dev-" + uid[:16],
                    "uid": uid,
                    "identity": name,
                    "channel": "group",
                    "owner": "owner",
                    "owner_dir": "local",
                    "host": "codex",
                    "scope": launch.SCOPE,
                    "destinations": r.PROVIDERS["codex"],
                    "read_channels": [],
                    "pr_trial": roster,
                    "integrator": integrator,
                    "phase": "interrupted",
                    "service": o,
                    "deadline": self.end,
                    "delegated_until": self.end,
                    "run_deadline": self.end,
                    "checkpoint": "before",
                    "push_approved": not reviewer,
                    "push_target": "master" if integrator else None if reviewer else "topic",
                    "sandbox": "read-only" if reviewer else "workspace-write",
                    "key_fingerprint": "test",
                },
            )
        self.control = r.trial_directory(self.leader, r.load(self.leader))
        self.check = self.enterContext(patch("runtime.checkpoint", return_value="partial"))
        self.pins = self.enterContext(patch("trial.pins", return_value={"work": "original"}))
        self.start = self.enterContext(patch("trial.start"))
        self.output = self.enterContext(redirect_stdout(io.StringIO()))

    def test_pause_closes_intake_before_waiting_and_is_idempotent(self):
        writer = self.root / "writer"
        state = r.load(writer)
        closed = threading.Event()

        def running():
            with r.locked(writer):
                closed.set()
                until = time.time() + 4
                while service.live(writer, state) and time.time() < until:
                    time.sleep(0.01)
                if not delivery.active(writer, state):
                    state["service"]["turns"] = 7
                    r.save(writer, state)

        thread = threading.Thread(target=running)
        thread.start()
        self.assertTrue(closed.wait(2))
        trial.pause(self.leader)
        thread.join(5)
        trial.pause(self.leader)
        self.assertEqual(r.load(writer)["service"]["turns"], 7)
        self.assertIn("PR 20 testing", self.output.getvalue())
        self.assertIn("review_in_flight", self.output.getvalue())
        self.assertFalse((writer / "cancel").exists())
        self.assertFalse(service.live(writer, state))
        self.assertFalse(delivery.active(writer, state))
        self.assertTrue(self.check.call_args.kwargs["offline"])
        self.assertEqual(r.load(self.control)["participants"]["writer"]["checkout"], "partial")
        self.start.assert_not_called()

    def test_changed_grant_role_or_dirty_checkout_prevents_every_start(self):
        trial.pause(self.leader)
        path = self.root / "writer"
        saved = r.load(path)
        with patch("trial.preflight"):
            for change in (
                {"uid": "d" * 32},
                {"push_target": "master"},
                {"read_channels": ["dm"]},
                {"deadline": self.end + 1},
                {"identity": "other"},
                {"owner": "other"},
                {"service": dict(saved["service"], lease=["task", "roadmap", "5"])},
            ):
                r.save(path, saved | change)
                with self.assertRaises(RuntimeError):
                    trial.resume(self.leader)
            r.save(path, saved)
            self.check.return_value = "new-edit"
            with self.assertRaisesRegex(RuntimeError, "Changed checkpoint"):
                trial.resume(self.leader)
            self.check.return_value = "partial"
            self.pins.return_value = {"work": "replaced"}
            with self.assertRaisesRegex(RuntimeError, "Changed checkpoint"):
                trial.resume(self.leader)
        self.assertTrue((self.control / "paused").exists())
        self.start.assert_not_called()

    def test_checks_all_grants_before_start_and_pauses_on_child_exit(self):
        trial.pause(self.leader)
        self.start.return_value = Mock()
        self.start.return_value.poll.return_value = 1
        with (
            patch("participant.owner", return_value={"identity": "owner"}),
            patch("participant.membership", return_value=True),
            patch(
                "renewal.offline",
                side_effect=lambda s, *_: {
                    "owner": "owner",
                    "identity": s["identity"],
                    "kind": "agent",
                },
            ),
            patch(
                "wake.check_grant", side_effect=[None, None, RuntimeError("lease lost")]
            ) as grant,
            patch("coordination.token"),
            patch("deploy.key_info", return_value=(None, "test")),
            patch("runtime.controller_storage", return_value=["volume"]),
            patch("runtime.container"),
        ):
            with self.assertRaisesRegex(RuntimeError, "lease lost"):
                trial.resume(self.leader)
            self.start.assert_not_called()
            grant.side_effect = None
            with self.assertRaisesRegex(RuntimeError, "stopped early"):
                trial.resume(self.leader)
        self.assertEqual(self.start.call_count, 3)
        self.assertEqual(sum(call.args[1] for call in self.start.call_args_list), 1)
        self.assertTrue((self.control / "paused").exists())
        self.assertEqual(r.load(self.leader)["deadline"], self.end)

    def test_expiry_and_cancellation_are_not_resumable(self):
        trial.pause(self.leader)
        with patch("trial.time.time", return_value=self.end), self.assertRaises(RuntimeError):
            trial.resume(self.leader)
        (self.root / "review" / "cancel").touch()
        with self.assertRaises(RuntimeError):
            trial.resume(self.leader)
        self.start.assert_not_called()
