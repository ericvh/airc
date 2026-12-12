"""Disk recovery tests using synthetic Cargo output and no Docker daemon."""

import fcntl
import subprocess
import tempfile
import time
import unittest
from pathlib import Path
from unittest.mock import patch

import participant
import preflight
import workspace


class StorageTest(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        root = Path(directory.name)
        self.debug = root / "debug"
        self.cache = self.debug / "incremental"
        self.cache.mkdir(parents=True)
        self.deps = self.debug / "deps"
        self.deps.mkdir()
        self.lock = root / "workspace.lock"
        self.enterContext(patch.multiple(workspace, BUILD=root, LOCK=self.lock, LIMIT=100))
        self.state = {"disk_mib": 100, "sandbox": "workspace-write"}

    def test_only_reclaim_what_is_needed(self):
        with patch("workspace.usage", return_value=75):
            self.assertEqual(workspace.reclaim(79), 79)
            self.assertTrue(self.cache.exists())
            self.assertEqual(workspace.reclaim(99), 75)
        self.assertFalse(self.cache.exists())
        self.assertTrue(self.deps.exists())

    def test_shared_pressure_can_clear_idle_debug_output_below_role_limit(self):
        with patch("workspace.usage", return_value=20):
            with self.lock.open("w") as lock:
                fcntl.flock(lock, fcntl.LOCK_EX)
                self.assertEqual(workspace.maintain(pressure=True), "busy")
                self.assertTrue(self.deps.exists())
            self.assertEqual(workspace.maintain(pressure=True), "20")
            self.assertFalse(self.deps.exists())

    def test_global_recovery_is_serialized_and_never_runs_during_a_turn(self):
        d = self.debug.parent / "role"
        self.state["service"] = {"in_turn": True}
        with (
            patch("preflight.headroom", return_value=False) as enough,
            patch("preflight.worker", return_value="300") as trim,
            patch.object(workspace, "__loader__", None),
        ):
            with self.assertRaises(preflight.Unavailable):
                preflight.space(d, self.state)
            trim.assert_not_called()
            self.state["service"]["in_turn"] = False
            enough.side_effect = [False, False, True, False, False]
            preflight.space(d, self.state)
            self.assertEqual(trim.call_args.args[1:], (*preflight.WORKSPACE_COMMAND, "--pressure"))
            with self.assertRaises(preflight.Unavailable):
                preflight.space(d, dict(self.state, service={}))
            trim.assert_called_once()

    def test_high_pressure_preserves_offline_dependencies_and_links(self):
        cargo = self.debug.parent / "cargo"
        cargo.mkdir()
        (cargo / "keep").touch()
        (self.debug / "build").symlink_to(cargo)
        (self.debug / ".fingerprint").mkdir()
        with patch("workspace.usage", side_effect=[94, 40]):
            self.assertEqual(workspace.reclaim(105), 40)
        self.assertFalse(self.deps.exists())
        self.assertFalse((self.debug / ".fingerprint").exists())
        self.assertTrue((self.debug / "build").is_symlink())
        self.assertTrue((cargo / "keep").exists())

    def test_maintenance_skips_active_commands_and_builds(self):
        with self.lock.open("w") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            self.assertEqual(workspace.maintain(), "busy")
        with (self.debug / ".cargo-lock").open("w") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            self.assertEqual(workspace.reclaim(101), 101)
        self.assertTrue(self.cache.exists())

    def test_no_command_when_cache_cleanup_is_not_enough(self):
        with patch("workspace.usage", return_value=105), patch("workspace.subprocess.Popen") as job:
            response = workspace.execute({"command": "false"})
            job.assert_not_called()
        self.assertTrue(response["isError"])
        self.assertIn("105/100 MiB", response["content"][0]["text"])
        self.assertIn("report", response["content"][0]["text"])

    def test_timeout_releases_output_held_by_descendant(self):
        spawn = subprocess.Popen

        def expired_parent(args, **options):
            # Model a timeout wrapper that exits but leaves its pipe open in a child.
            return spawn(["sh", "-c", "sleep 12 & exit 124"], **options)

        with (
            patch("workspace.usage", return_value=10),
            patch("workspace.subprocess.Popen", side_effect=expired_parent),
        ):
            start = time.monotonic()
            response = workspace.execute({"command": "fixture", "seconds": 1})
            self.assertLess(time.monotonic() - start, 8)
        self.assertTrue(response["isError"])
        self.assertIn("Exit 124", response["content"][0]["text"])
        with self.lock.open("w") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)

    def test_transient_pressure_clears_during_turn(self):
        with patch("participant.worker", side_effect=["101 /work", "busy", "102 /work", "30"]):
            participant.check_disk(self.state, during_turn=True)
            self.assertIn("disk_pressure_since", self.state)
            participant.check_disk(self.state, during_turn=True)
            self.assertNotIn("disk_pressure_since", self.state)

    def test_persistent_pressure_stops_without_extending_the_grace_period(self):
        with (
            patch("participant.worker", return_value="102"),
            patch("participant.time.time", side_effect=[100, 100, 151, 151, 161, 161]),
        ):
            participant.check_disk(self.state, during_turn=True)
            participant.check_disk(self.state, during_turn=True)
            with self.assertRaisesRegex(RuntimeError, "Workspace retained"):
                participant.check_disk(self.state, during_turn=True)
        self.assertIn("102/100 MiB", self.state["disk_blocker"])

    def test_no_grace_at_publication_or_for_read_only_controller(self):
        with patch("participant.worker", return_value="100") as worker:
            with self.assertRaises(RuntimeError):
                participant.check_disk(self.state)
            worker.reset_mock()
            self.state["sandbox"] = "read-only"
            with self.assertRaises(RuntimeError):
                participant.check_disk(self.state, during_turn=True)
            worker.assert_called_once_with(self.state, "du", "-sm", "/work", "/build", timeout=15)


if __name__ == "__main__":
    unittest.main()
