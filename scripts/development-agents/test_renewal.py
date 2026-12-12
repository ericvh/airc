"""Fresh, group-only time grants for expired, independent assignments."""

import tempfile
import time
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

import launch
import renewal
import runtime as r


class Renewal(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.d = Path(tmp.name)
        self.now = int(time.time())
        self.args = SimpleNamespace(
            approve="codex", until=self.now + 1800, handover=self.d / "brief"
        )
        self.args.handover.write_text("Group only")
        with patch("runtime.images", return_value={}):
            self.s = r.assignment("a" * 40, "codex")
        self.s.update(
            scope=launch.SCOPE,
            owner="owner",
            identity="worker",
            channel="group",
            service={"end": self.now - 1, "in_turn": True},
            deadline=self.now - 1,
            run_deadline=self.now - 1,
            phase="interrupted",
            used=True,
            checkpoint="previous",
            volume_pins={"state": "pin"},
            read_channels=["private"],
            push_approved=False,
            push_target=None,
        )

    def test_no_revival_without_fresh_authority(self):
        with patch("handover.volumes") as volumes:
            for changes in (
                {"phase": "retired"},
                {"phase": "cancelled"},
                {"delivery": "pending"},
                {"service": {"end": self.now + 300}},
                {"helper": True},
                {"host": "claude"},
            ):
                with self.subTest(changes=changes), self.assertRaises(RuntimeError):
                    renewal.extend(self.d, self.s | changes, self.args)
            for until in [self.now - 100, self.now + 87000]:
                self.args.until = until
                with self.assertRaises(RuntimeError):
                    renewal.extend(self.d, self.s, self.args)
            self.args.until = self.now + 1200
            (self.d / "cancel").touch()
            with self.assertRaises(RuntimeError):
                renewal.extend(self.d, self.s, self.args)
            volumes.assert_not_called()

    def test_pin_mismatch_fails_before_start(self):
        with (
            patch("handover.volumes", return_value={"state": "replacement"}),
            patch("runtime.start_dev") as start,
        ):
            with self.assertRaisesRegex(RuntimeError, "volumes"):
                renewal.extend(self.d, self.s, self.args)
            start.assert_not_called()

    def test_preserves_interrupted_checkout_and_removes_private_reads(self):
        with (
            patch("handover.volumes", return_value={"state": "pin"}),
            patch("participant.owner", return_value={"identity": "owner"}),
            patch("participant.membership", return_value=True),
            patch("runtime.start_dev") as start,
            patch("runtime.checkpoint", return_value="preserved"),
            patch("runtime.dev"),
            patch("runtime.worker", side_effect=["a" * 40, " M pending"]),
            patch("renewal.renew_identity"),
            patch("participant.start_node"),
            patch("coordination.provision"),
            patch("runtime.stop") as stop,
        ):
            renewal.extend(self.d, self.s, self.args)
        start.assert_called_once_with(self.s, online=False)
        stop.assert_called_once()
        saved = r.load(self.d)
        self.assertEqual(saved["read_channels"], [])
        self.assertFalse(saved["push_approved"])
        self.assertTrue(saved["service"]["recovery_snapshot"]["dirty"])
        self.assertEqual(saved["checkpoint"], "preserved")
        self.assertEqual(saved["service"]["extensions"][0]["previous"], self.now - 1)
        for limit in (saved["service"]["end"], saved["deadline"], saved["run_deadline"]):
            self.assertEqual(limit, self.args.until)

    def test_roadmap_cannot_displace_another_holder_or_pending_claimant(self):
        self.s["service"]["lease"] = ["contract", "roadmap", "17"]
        contract = {
            "id": "contract",
            "arbiter": "owner",
            "slots": 1,
            "complete": True,
            "arbiter_present": True,
        }
        for holder in [
            {"leases": [{"holder": "other"}], "waiting": []},
            {"leases": [], "waiting": [{"identity": "other"}]},
        ]:
            row = contract | {"tokens": {"roadmap": holder}}
            with (
                patch("participant.owner", return_value={"contracts": [row]}),
                patch("participant.agent") as agent,
            ):
                with self.assertRaisesRegex(RuntimeError, "claimant"):
                    renewal.reacquire(self.s)
                agent.assert_not_called()

    def test_roadmap_uses_the_new_grant_counter(self):
        self.s["service"]["lease"] = ["contract", "roadmap", "17"]
        grant = {
            "holder": "worker",
            "counter": 28,
            "released": None,
            "deadline_ms": (self.now + 7200) * 1000,
        }
        contract = {
            "id": "contract",
            "arbiter": "owner",
            "slots": 1,
            "complete": True,
            "arbiter_present": True,
        }
        row = contract | {"tokens": {"roadmap": {"leases": [grant], "waiting": []}}}
        with (
            patch("participant.owner", return_value={"contracts": [row]}),
            patch("participant.agent") as agent,
        ):
            renewal.reacquire(self.s)
            agent.assert_not_called()
        self.assertEqual(self.s["service"]["lease"], ["contract", "roadmap", "28"])
