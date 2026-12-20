"""Trial authority, interruption and recovery without a provider or a running daemon."""

import tempfile
import time
import unittest
from pathlib import Path
from unittest.mock import patch

import handover
import launch
import runtime as r
import service


class Transfer(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        with patch(
            "runtime.images",
            return_value={"development": "dev", "daemon": "node", "proxy": "proxy"},
        ):
            self.s = r.assignment("a" * 40, "codex")
        self.end = int(time.time()) + 900
        self.s.update(
            phase="interrupted",
            used=True,
            scope=launch.SCOPE,
            deadline=self.end,
            run_deadline=self.end - 100,
            sandbox="workspace-write",
            push_approved=False,
            push_target=None,
            owner="operator",
            trial={"role": "contributor", "end": self.end, "turns": 8},
        )

    def test_reboot_cannot_be_treated_as_idle(self):
        self.assertEqual(handover.validate(self.s, reboot=True), "contributor")
        with self.assertRaises(RuntimeError):
            handover.validate(self.s)
        for changes in (
            {"phase": "running"},
            {"phase": "cancelled"},
            {"delivery": "pending"},
            {"push_approved": True, "push_target": "master"},
            {"deadline": self.end + 1},
            {"destinations": ["other"]},
            {"run_deadline": self.end + 1},
        ):
            with self.subTest(changes=changes), self.assertRaises(RuntimeError):
                handover.validate(self.s | changes, reboot=True)

    def test_shutdown_requires_all_pinned_containers_to_have_exited(self):
        def owned(state, kind, name):
            suffix = name.split("-")[-1]
            image = {"worker": "dev", "dev": "dev", "node": "node", "proxy": "proxy"}[suffix]
            return {
                "Image": image,
                "State": {"Running": False, "ExitCode": 255, "Status": "exited"},
            }

        with (
            patch("runtime.owned", side_effect=owned),
            patch("handover.volumes", return_value={"test": "pin"}),
        ):
            self.assertEqual(handover.verify_shutdown(self.s), {"test": "pin"})
        for change in [{"Running": True}, {"ExitCode": 0}, {"Status": "paused"}]:
            info = owned(self.s, "container", "node")
            info["State"].update(change)
            with patch("runtime.owned", return_value=info), self.assertRaises(RuntimeError):
                handover.verify_shutdown(self.s)

    def test_changed_retained_ref_prevents_resume(self):
        self.s.update(
            checkpoint="same",
            service={"retained": "codex/retained-" + "a" * 40, "retained_head": "a" * 40},
        )
        with (
            patch("runtime.checkpoint", return_value="same"),
            patch("runtime.worker", return_value="b" * 40),
            self.assertRaisesRegex(RuntimeError, "retained"),
        ):
            handover.checkpoint(self.s)

    def test_timeout_does_not_give_a_different_owner_authority(self):
        self.s["service"] = {"end": self.end}
        with (
            patch("runtime.stop") as stop,
            patch("service.pause"),
            patch("participant.owner", return_value={"identity": "other"}),
            patch("service.restart") as restart,
            self.assertRaisesRegex(RuntimeError, "Owner changed"),
        ):
            service.await_owner(self.root, self.s)
        stop.assert_called_once()
        restart.assert_not_called()

    def test_owner_restart_waits_with_connections_closed(self):
        self.s["service"] = {"end": self.end}
        sequence = []
        with (
            patch("runtime.stop", side_effect=lambda s: sequence.append("stop")),
            patch("service.pause", side_effect=lambda *args: sequence.append("wait")),
            patch("participant.owner", side_effect=[r.OwnerOffline(), {"identity": "operator"}]),
            patch("service.restart", side_effect=lambda *args: sequence.append("resume")),
        ):
            service.await_owner(self.root, self.s)
        self.assertEqual(sequence, ["stop", "wait", "wait", "resume"])
        self.assertEqual(self.s["service"]["end"], self.end)
