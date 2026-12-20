"""Queue intake and failure classification without a live participant or forge."""

import tempfile
import threading
import time
import unittest
from pathlib import Path
from unittest.mock import Mock, patch

import diagnosis
import integration
import runtime as r
import service

BASE = "b" * 40
TIP = "c" * 40
HEAD = "d" * 40
COMMAND = "cargo test --offline --locked -p airc-cli --test cli"


class IntegrationTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.d = Path(tmp.name) / "runner"
        self.d.mkdir()
        self.job = {
            "number": 20,
            "candidate": TIP,
            "base": BASE,
            "state": "testing",
            "attempts": [{}],
        }
        end = time.time() + 900
        self.s = {
            "version": 2,
            "name": "airc-dev-" + "a" * 16,
            "pr_trial": {
                "integrator": "runner",
                "reviewer": "review",
                "uids": {"runner": "a" * 32},
            },
            "branch": "work",
            "channel": "group",
            "identity": "runner",
            "read_channels": [],
            "service": {"jobs": {TIP: self.job}, "end": end},
            "deadline": end,
            "run_deadline": end,
        }

    def test_intake_and_signed_decision_visible_before_slow_check_finishes(self):
        item = {"number": 27, "head": HEAD, "started": time.time() - 12}
        started = threading.Event()
        release = threading.Event()

        def test():
            started.set()
            self.assertTrue(release.wait(15))
            return "done"

        def status(*args):
            try:
                self.assertTrue(started.is_set())
                jobs = r.load(self.d)["service"]["jobs"]
                view = service.current_prs(jobs)
                self.assertEqual(view[20]["running_check"], COMMAND)
                self.assertEqual(view[27]["state"], "queued")
                self.assertEqual(view[27]["decision"], "approve")
                self.assertEqual(view[27]["report"], "signed")
                self.assertGreaterEqual(view[27]["wait_seconds"], 12)
                self.assertEqual(view[27]["next_action"], "test merge")
            finally:
                release.set()

        with (
            patch("pulls.entries", return_value=[("writer", item)]),
            patch("pulls.sibling"),
            patch("participant.membership", return_value=True),
            patch("participant.agent", return_value={"id": "request"}) as request,
            patch(
                "integration.accepted",
                return_value={
                    "report": "signed",
                    "decision": "approve",
                    "reviewed_at": time.time(),
                },
            ),
            patch("integration.deploy.push") as publish,
            patch("integration.lease") as lease,
            patch("service.status", side_effect=status),
        ):
            self.assertEqual(integration.run_check(self.d, self.s, self.job, COMMAND, test), "done")
            request.assert_called_once()
            publish.assert_not_called()
            lease.assert_not_called()
        self.assertNotIn("running_check", self.job)

    def test_pause_interrupts_the_build_without_recording_success(self):
        marker = r.trial_directory(self.d, self.s) / "paused"
        marker.parent.mkdir()
        release = threading.Event()

        def operation():
            marker.touch()
            release.wait(5)

        with patch("runtime.stop_container", side_effect=lambda *_: release.set()) as stop:
            with self.assertRaisesRegex(RuntimeError, "inactive"):
                integration.run_check(self.d, self.s, self.job, COMMAND, operation)
            stop.assert_called_once_with(self.s, "worker")
        self.assertNotIn("tested_base", self.job)
        self.assertNotIn("running_check", self.job)

    def test_repeat_failure_runs_only_the_named_test_and_cannot_promote_a_rerun(self):
        mirror = Mock()
        mirror.git.side_effect = ["lock", "crates/cli/tests/cli.rs"]
        with (
            patch("preflight.check"),
            patch("preflight.space"),
            patch("participant.check_disk"),
            patch(
                "integration.worker",
                side_effect=["", "", "exit 0", "exit 0", "pairing::test\nexit 101"],
            ),
            patch("diagnosis.probe", side_effect=["failed", "passed"]) as probe,
        ):
            failure = integration.test_candidate(self.d, self.s, mirror, BASE, TIP, self.job)
        self.assertIn("did not reproduce", failure)
        self.assertIn("pairing::test", failure)
        self.assertEqual(
            [c.args[1:] for c in probe.call_args_list],
            [(BASE, COMMAND, "pairing::test"), (TIP, COMMAND, "pairing::test")],
        )
        self.assertNotIn("tested_base", self.job)
        self.assertEqual(self.job["diagnosis"]["candidate"], "passed")

    def test_no_matching_test_or_infrastructure_error_is_inconclusive(self):
        with (
            patch("runtime.mount", return_value="volume"),
            patch("runtime.development_limits", return_value=[]),
            patch(
                "runtime.container",
                side_effect=[
                    "exit 0",
                    "exit 101",
                    "FAILED\nexit 124",
                    RuntimeError("worker stopped"),
                ],
            ) as run,
        ):
            for _ in range(4):
                self.assertEqual(diagnosis.probe(self.s, BASE, COMMAND, "pairing"), "inconclusive")
            self.assertIn("--network=none", run.call_args.args)
            self.assertIn("volume,readonly", run.call_args.args)
            self.assertEqual(run.call_args.kwargs["command"][-2:], ["--test", "cli"])
            self.assertIn("pairing", run.call_args.kwargs["command"])
            for name in ("-h", "delim\n", "foo bar", "a" * 181):
                with self.assertRaises(RuntimeError):
                    diagnosis.probe(self.s, BASE, COMMAND, name)
            self.assertEqual(run.call_count, 4)
        self.assertIn("both", diagnosis.conclusion("failed", "failed"))
        self.assertIn("only", diagnosis.conclusion("passed", "failed"))
        self.assertIn("Inconclusive", diagnosis.conclusion("inconclusive", "failed"))
