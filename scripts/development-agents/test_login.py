"""Controller sign-in selection, isolation and lifecycle without a provider."""

import tempfile
import time
import unittest
from pathlib import Path
from unittest.mock import patch

import launch
import runtime


class ControllerLogin(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.directory = self.root / "repair"
        self.directory.mkdir()
        end = time.time() + 600
        with patch("runtime.images", return_value={"development": "image"}):
            self.s = runtime.assignment("a" * 40, "codex")
        self.s.update(phase="trial_login", trial={"end": end}, run_deadline=end)
        runtime.save(self.directory, self.s)
        self.info = {"Image": "image", "State": {"Running": True}, "Id": "controller"}

    def test_unique_waiter_and_ambiguity(self):
        other = self.root / "review"
        other.mkdir()
        with patch.object(launch, "ROOT", self.root):
            self.assertEqual(launch.waiting_assignment(), "repair")
            runtime.save(other, self.s)
            with self.assertRaisesRegex(RuntimeError, "Choose"):
                launch.waiting_assignment()
            (other / "cancel").touch()
            self.assertEqual(launch.waiting_assignment(), "repair")
            runtime.save(self.directory, dict(self.s, trial={"end": 0}))
            with self.assertRaisesRegex(RuntimeError, "No agent"):
                launch.waiting_assignment()

    def test_sign_in_during_supervision_never_consumes_or_replaces_assignment(self):
        with (
            runtime.locked(self.directory),
            patch.object(launch, "ROOT", self.root),
            patch("launch.local_engine"),
            patch("launch.owned", return_value=self.info),
            patch("launch.subprocess.call", return_value=0) as cli,
            patch("sys.argv", ["airc-dev", "login", "--check"]),
        ):
            self.assertEqual(launch.main(), 0)
            cli.assert_not_called()
            with patch("sys.argv", ["airc-dev", "login", "repair"]):
                self.assertEqual(launch.main(), 0)
            cli.assert_called_once_with(
                [
                    "docker",
                    "exec",
                    "-it",
                    "controller",
                    "codex",
                    "login",
                    "--device-auth",
                ]
            )
            self.assertEqual(runtime.load(self.directory), self.s)

    def test_never_sign_in_after_a_change(self):
        with (
            patch("launch.login") as login,
            patch("launch.owned", return_value=self.info),
        ):
            for change in (
                {"phase": "running"},
                {"trial": {"end": 0}},
                {"run_deadline": 0},
                {"fixture": True},
                {"images": {"development": "replaced"}},
            ):
                runtime.save(self.directory, dict(self.s, **change))
                with self.assertRaises(RuntimeError):
                    launch.controller_login(self.directory, waiting=True, check=False)
            runtime.save(self.directory, self.s)
            (self.directory / "cancel").touch()
            with self.assertRaisesRegex(RuntimeError, "Cancelled"):
                launch.controller_login(self.directory, waiting=True, check=False)
            login.assert_not_called()

    def test_only_controller_mounts_codex_home(self):
        self.s.update(sandbox="workspace-write")
        self.s["volumes"].append("codex")
        with (
            patch("runtime.owned", return_value={"Driver": "local", "Options": None}),
            patch("runtime.docker", return_value=""),
            patch("runtime.container") as spawn,
            patch("runtime.worker", return_value=self.s["base"]),
        ):
            runtime.start_dev(self.s)
            worker, controller = spawn.call_args_list
            self.assertEqual(worker.args[1], "worker")
            self.assertEqual(controller.args[1], "dev")
            mounts = [a for a in controller.args[3:] if "/home/agent/.codex" in a]
            self.assertEqual(len(mounts), 1)
            self.assertIn("src=" + self.s["name"] + "-codex,", mounts[0])
            self.assertNotIn(mounts[0], worker.args)
            for change in ({"helper": True}, {"host": "claude"}):
                self.assertEqual(runtime.controller_storage(dict(self.s, **change)), [])

    def test_no_foreign_driver_or_duplicate_attachment(self):
        self.s["volumes"].append("codex")
        with (
            patch("runtime.owned", return_value={"Driver": "other"}),
            self.assertRaisesRegex(RuntimeError, "local"),
        ):
            runtime.controller_storage(self.s)
        with (
            patch("runtime.owned", return_value={"Driver": "local"}),
            patch("runtime.docker", return_value="other"),
            self.assertRaisesRegex(RuntimeError, "already attached"),
        ):
            runtime.controller_storage(self.s)
