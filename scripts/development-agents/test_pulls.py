"""PR handover, queue and fast-forward delivery with no live account or repository."""

import os
import subprocess
import tempfile
import time
import unittest
from pathlib import Path
from unittest.mock import Mock, patch

import deploy
import integration
import pulls
import upstream


class Trial(unittest.TestCase):
    def setUp(self):
        self.end = int(time.time()) + 3600
        self.s = {
            "version": 2,
            "channel": "group",
            "uid": "b" * 32,
            "identity": "writer",
            "owner": "owner",
            "phase": "interrupted",
            "images": {"daemon": "old"},
            "deadline": self.end,
            "host": "codex",
            "sandbox": "workspace-write",
            "streams": {"code-review": "sub"},
            "stream": "roadmap",
            "follow": [],
            "read_channels": [],
            "branch": "codex/airc-" + "b" * 12,
            "handover": "original",
            "fixture": False,
            "service": {
                "review": False,
                "end": self.end,
                "publication_contract": "old",
                "waiting_for_publication": True,
            },
        }
        self.trial = {
            "reviewer_id": "reviewer",
            "end": self.end,
            "integrator": "runner",
            "uids": {"runner": "a" * 32},
        }
        self.item = {
            "ref": self.s["branch"] + "-" + "a" * 12,
            "base": "b" * 40,
            "head": "a" * 40,
            "number": 42,
        }
        self.reviewer = dict(
            self.s,
            identity="reviewer",
            stream="sub",
            sandbox="read-only",
            service={"review": True, "end": self.end, "observed": "c" * 40, "reviews": []},
        )

    def test_public_pr_summary_uses_explicit_fields_only(self):
        public = {
            "problem": "A stale hover can show the wrong branch tip.",
            "change": "Invalidate the preview on the first reply.",
            "verification": "All eight preview tests passed.",
            "limits": "Offline tests only.",
        }
        result = {"pr": public, "checks": ["private log"], "reports": ["internal ID"]}
        body = pulls.description(result)
        for line in public.values():
            self.assertIn(line, body)
        self.assertIn("## Verification", body)
        self.assertNotIn("private log", body)
        self.assertNotIn("internal ID", body)
        self.assertIn("verification", pulls.instructions(self.s))
        self.assertIsNone(pulls.description({}))
        for bad in (
            None,
            "ok",
            "a" * 701,
            "Check /Users/test/work",
            "@maintainer please",
            "See msg:private",
            "token " + "a" * 40,
            "line one\nline two",
        ):
            self.assertIsNone(pulls.description({"pr": dict(public, problem=bad)}))

    def test_invalid_summary_preserves_work_without_publication(self):
        integration.migrate(self.s, self.trial, {})
        with tempfile.TemporaryDirectory() as d, patch("deploy.publication") as publish:
            with self.assertRaises(pulls.Retry):
                pulls.submit(Path(d), self.s, Mock(), {})
            publish.assert_not_called()
            self.assertTrue(self.s["service"]["again"])
            self.assertIn("missing or invalid", pulls.instructions(self.s))

    def test_standalone_base_repair_preserves_the_failed_revision(self):
        s = self.s
        integration.migrate(s, self.trial, {})
        s.update(base=self.item["base"])
        old = dict(self.item, state="failed")
        o = s["service"]
        o.update(revising=old["head"], pulls=[old], watch_authors=["reviewer"])
        result = {"head": "d" * 40, "checks": ["pairing test"]}
        with (
            tempfile.TemporaryDirectory() as d,
            patch("pulls.description", return_value="public"),
            patch("deploy.publication", return_value=(result["head"], b"data")),
            patch("pulls.worker", return_value=s["base"]) as ancestor,
            patch("pulls.delivery.handoffs", return_value=[]) as reports,
            patch("pulls.finish") as finish,
        ):
            with self.assertRaises(pulls.Retry):
                pulls.submit(Path(d), s, Mock(), result)
            result["new_pr"] = True
            with self.assertRaises(pulls.Retry):
                pulls.submit(Path(d), s, Mock(), result)
            reports.return_value = [{"report": "signed"}]
            ancestor.return_value = old["head"]
            with self.assertRaises(pulls.Retry):
                pulls.submit(Path(d), s, Mock(), result)
            ancestor.return_value = s["base"]
            old["state"] = "changes"
            with self.assertRaises(pulls.Retry):
                pulls.submit(Path(d), s, Mock(), result)
            finish.assert_not_called()
            old["state"] = "failed"
            pulls.submit(Path(d), s, Mock(), result)
            finish.assert_called_once()
            self.assertEqual(o["revising"], old["head"])
            self.assertEqual(o["submitting"]["ref"], s["branch"] + "-" + result["head"][:12])
            self.assertNotIn("previous", o["submitting"])
            self.assertEqual(o["submitting"]["links"], reports.return_value)
            self.assertNotIn("check_topic", o)

    def test_draft_revision_and_manual_edits(self):
        s = self.s
        integration.migrate(s, self.trial, {})
        s.update(base=self.item["base"])
        head = self.item["head"]
        topic = {"repo": {"full_name": deploy.PROJECT}, "ref": self.item["ref"], "sha": head}
        row = {"state": "open", "number": 42, "head": topic, "base": dict(topic, ref="master")}
        for current in (None, "old", "edited by maintainer", "updated"):
            item = dict(self.item, pushed=head, body="updated", previous_body="old")
            if current is None:
                item.pop("number")
                item.pop("previous_body")
            s["service"]["submitting"] = item
            with (
                tempfile.TemporaryDirectory() as d,
                patch("pulls.delivery.permitted"),
                patch("pulls.lookup", return_value=dict(row, body=current) if current else None),
                patch("pulls.api", return_value=dict(row, body="updated")) as api,
                patch("pulls.worker", side_effect=[s["base"], ""]),
                patch("pulls.r.checkpoint", return_value="saved"),
                patch("pulls.p.agent", return_value={"id": "notice"}),
            ):
                mirror = Mock()
                mirror.git.return_value = "Refresh the branch preview"
                pulls.finish(Path(d), s, mirror)
                if current is None:
                    self.assertTrue(api.call_args.args[1]["draft"])
                    self.assertEqual(api.call_args.args[1]["body"], "updated")
                elif current == "old":
                    api.assert_called_once_with("pulls/42", {"body": "updated"}, method="PATCH")
                else:
                    api.assert_not_called()

    def test_only_a_shared_failure_fixed_on_master_qualifies(self):
        green = {"patches": "success"}
        red = {"patches": "failure"}
        for states, expected in (
            ([green, red, red], True),
            ([green, red, green], False),
            ([green, red, {}], False),
            ([red], False),
            ([green, {**red, "extra": "failure"}], False),
            ([None], None),
        ):
            with patch("pulls.outcomes", side_effect=states):
                self.assertIs(pulls.shared_failure(self.item, "c" * 40), expected)

    def test_integration_failures_include_only_the_first_test_name(self):
        cmd = "cargo test --offline"
        with patch("integration.worker") as run:
            run.return_value = "exit 0"
            self.assertIsNone(integration.check_command(self.s, cmd, 60))
            run.return_value = "gui::pairing\nexit 101"
            reason = integration.check_command(self.s, cmd, 60)
            self.assertIn("gui::pairing", reason)
            self.assertIn("101", reason)
            run.return_value = "private output\nexit 0"
            self.assertIn("Unconfirmed", integration.check_command(self.s, cmd, 60))
            run.side_effect = RuntimeError("ignored details")
            self.assertIn("Worker failed", integration.check_command(self.s, cmd, 60))

    def test_author_has_no_master_path(self):
        integration.migrate(self.s, self.trial, {"daemon": "new"})
        self.assertEqual(self.s["push_target"], "topic")
        self.assertEqual(self.s["deadline"], self.end)
        self.assertEqual(self.s["previous_images"]["daemon"], "old")
        self.assertNotIn("publication_contract", self.s["service"])
        self.assertNotIn("waiting_for_publication", self.s["service"])
        for ref in (
            "master",
            "codex/airc-" + "e" * 12 + "-" + "a" * 12,
            self.s["branch"] + "-" + "f" * 12,
        ):
            with self.assertRaisesRegex(RuntimeError, "topic"):
                deploy.push(
                    dict(self.s, push_target=ref, base=self.item["base"]), self.item["head"], b""
                )
        integration.migrate(self.reviewer, self.trial, {})
        self.assertFalse(self.reviewer["push_approved"])

    def test_pr_snapshot_can_lag_the_verified_live_target(self):
        live = "c" * 40
        mirror = Mock()
        mirror.observe.return_value = live
        row = {
            "base": {
                "ref": "master",
                "repo": {"full_name": deploy.PROJECT},
                "sha": self.item["base"],
            }
        }
        ref = {"ref": "refs/heads/master", "object": {"type": "commit", "sha": live}}
        with patch("pulls.api", return_value=ref):
            self.assertEqual(integration.live_base(mirror, row), live)
            ref["object"]["sha"] = "d" * 40
            self.assertIsNone(integration.live_base(mirror, row))
            row["base"]["ref"] = "other"
            with self.assertRaises(RuntimeError):
                integration.live_base(mirror, row)

    def test_no_wider_deadline_active_turn_or_dm(self):
        for change in (
            {"read_channels": ["private"]},
            {"deadline": self.end + 1},
            {"delivery": "pending"},
            {"phase": "working"},
            {"service": dict(self.s["service"], in_turn=True)},
        ):
            with self.assertRaises(RuntimeError):
                integration.migrate(dict(self.s, **change), self.trial, {})

    def test_review_binds_signer_and_range(self):
        title = pulls.delivery.review_title(self.item["ref"], self.item["base"], self.item["head"])
        msg = {
            "author": "reviewer",
            "owner": "owner",
            "kind": "chat",
            "sub": "sub",
            "text": title + "\napprove hugoferreira/airc!42",
        }
        with patch("delivery.message", return_value=msg):
            self.assertEqual(pulls.verdict(self.reviewer, self.item, "id"), "approve")
            self.assertEqual(
                pulls.verdict(self.reviewer, dict(self.item, number=41), "id"), "changes"
            )
            for change in (
                {"author": "writer"},
                {"owner": "other"},
                {"sub": "other"},
                {"refers_to": "x"},
                {"text": title[:-1]},
            ):
                with (
                    patch("delivery.message", return_value=msg | change),
                    self.assertRaises(RuntimeError),
                ):
                    pulls.verdict(self.reviewer, self.item, "id")
            with self.assertRaises(RuntimeError):
                pulls.verdict(self.reviewer, dict(self.item, head="f" * 40), "id")

    def test_replaced_head_supersedes_approval(self):
        report = dict(
            self.item, branch=self.item["ref"], report="id", decision="approve", reviewer="reviewer"
        )
        self.reviewer["service"]["reviews"] = [report]
        new = dict(self.item, head="c" * 40)
        self.s.update(pr_trial=self.trial)
        self.s["service"]["pulls"] = [self.item, new]
        self.assertEqual(list(pulls.latest(self.s)), [new])
        self.assertIsNone(integration.accepted(None, self.s, self.reviewer, new))

    def test_different_repo_or_target_refused(self):
        good = {
            "repo": {"full_name": deploy.PROJECT},
            "ref": self.item["ref"],
            "sha": self.item["head"],
        }
        row = {"number": 42, "head": good, "base": dict(good, ref="master")}
        self.assertEqual(pulls.validate(row, self.item), row)
        for change in (
            {"head": dict(good, repo={"full_name": "fork"})},
            {"base": good},
            {"number": 44},
            {"head": dict(good, sha="c" * 40)},
        ):
            with self.assertRaises(RuntimeError):
                pulls.validate(row | change, self.item)

    def test_fifo_by_approval_not_author_or_pr(self):
        items = [("one", self.item), ("two", dict(self.item, head="f" * 40, number=43))]
        self.s.update(pr_trial=dict(self.trial, reviewer="other"))
        self.s["service"]["jobs"] = {x["head"]: {"task": "m", "state": "review"} for _, x in items}
        with (
            tempfile.TemporaryDirectory() as d,
            patch("pulls.sibling", return_value=self.reviewer),
            patch("participant.membership", return_value=True),
            patch("pulls.entries", return_value=items),
            patch(
                "integration.accepted",
                side_effect=[
                    {"decision": "approve", "report": "r", "reviewed_at": v} for v in (4, 2)
                ],
            ),
        ):
            self.assertEqual([k for k, _, _ in integration.queue(Path(d), self.s)], ["two", "one"])

    def test_stale_first_branch_does_not_hide_second_review(self):
        second = dict(self.item, number=43, head="c" * 40, ref="other", started=2)
        first = dict(self.item, started=1)
        mirror = Mock()
        mirror.observe.return_value = second["head"]
        mirror.contains.return_value = True
        with (
            patch("pulls.entries", return_value=[("one", first), ("two", second)]),
            patch("pulls.lookup", side_effect=[pulls.Retry("changed"), {"state": "open"}]),
        ):
            self.assertEqual(pulls.review_next(None, self.reviewer, mirror), second["head"])
            self.assertEqual(self.reviewer["service"]["pull_review"], 43)

    def test_ci_pending_failed_or_missing_cannot_pass(self):
        for state, conclusion, expected in [
            ("queued", None, "waiting"),
            ("completed", "failure", "failed"),
            ("completed", "success", "passed"),
        ]:
            with patch(
                "pulls.api",
                return_value={
                    "total_count": 1,
                    "check_runs": [
                        {"name": "patches (crypto)", "status": state, "conclusion": conclusion}
                    ],
                },
            ):
                self.assertEqual(integration.checks(self.item), expected)
        with patch("pulls.api", return_value={"total_count": 0, "check_runs": []}):
            self.assertEqual(integration.checks(dict(self.item, code=True)), "waiting")

    def test_retry_keeps_cancelled_task_and_requires_a_fresh_test(self):
        s = self.s
        integration.migrate(s, dict(self.trial, reviewer="other"), {})
        failed = {
            "number": 42,
            "state": "failed",
            "candidate": "d" * 40,
            "base": self.item["base"],
            "approved": 10,
            "report": "signed",
            "task": "first",
            "receipt": "old",
            "result": "cancel",
        }
        s["service"]["jobs"] = {self.item["head"]: failed}
        mirror = Mock()
        mirror.observe.return_value = self.item["base"]
        mirror.contains.side_effect = lambda a, b: a == b
        with (
            tempfile.TemporaryDirectory() as tmp,
            patch("pulls.sibling", return_value=self.reviewer),
            patch("participant.membership", return_value=True),
            patch("pulls.entries", return_value=[("one", self.item)]),
            patch("integration.accepted", return_value=None) as accepted,
            patch("pulls.lookup", return_value={"state": "open"}),
            patch("participant.agent", return_value={"id": "second"}) as task,
        ):
            d = Path(tmp)
            self.assertEqual(integration.queue(d, s, mirror), [])
            task.assert_not_called()
            accepted.return_value = {"decision": "approve", "reviewed_at": 10, "report": "signed"}
            ready = integration.queue(d, s, mirror)
            self.assertEqual(len(ready), 1)
            job = ready[0][-1]
            self.assertEqual(job["attempts"][0]["result"], "cancel")
            self.assertNotIn("candidate", job)
            self.assertNotIn("tested_base", job)
            self.assertEqual(job["task"], "second")
            key = task.call_args.args[-1]
            self.assertNotEqual(key, integration.coordination.key("integrate", self.item["head"]))
            integration.queue(d, s, mirror)
            task.assert_called_once()
            self.assertEqual(integration.attempt_id(job, "failed"), "failed/retry-1")
            self.assertEqual(integration.attempt_id(job["attempts"][0], "failed"), "failed")

    def test_retry_never_loops_on_the_same_base_or_bypasses_forge_failure(self):
        mirror = Mock()
        mirror.contains.side_effect = lambda a, b: b == self.item["base"]
        job = {
            "candidate": "c" * 40,
            "base": self.item["base"],
            "approved": 1,
            "result": "id",
            "receipt": "id",
        }
        self.assertFalse(
            integration.retryable(mirror, self.item, dict(job, failure_kind="ci"), "e" * 40)
        )
        self.assertFalse(
            integration.retryable(mirror, self.item, dict(job, retry_at=self.end), "e" * 40)
        )
        job["attempts"] = [{}]
        self.assertFalse(integration.retryable(mirror, self.item, job, self.item["base"]))
        mirror.git.side_effect = [
            "crates/gui/src/thread.rs",
            "docs/readme.md",
            "crates/gui/src/thread.rs",
            "crates/gui/src/app/tests.rs",
        ]
        self.assertFalse(integration.retryable(mirror, self.item, job, "e" * 40))
        self.assertTrue(integration.retryable(mirror, self.item, job, "e" * 40))

    def test_retest_and_merge_release_writer_revision_without_losing_work(self):
        s = self.s
        s["pr_trial"] = {"integrator": "runner"}
        item = dict(self.item, state="failed")
        o = s["service"]
        o.update(pulls=[item], revising=item["head"], retained="saved")
        job = {"state": "failed", "candidate": "c" * 40}
        other = {"service": {"jobs": {item["head"]: job}}}
        with patch("pulls.sibling", return_value=other):
            self.assertTrue(pulls.update(None, s))
            self.assertEqual(item["state"], "retesting")
            self.assertNotIn("revising", o)
            job.update(attempts=[{}])
            self.assertTrue(pulls.update(None, s))
            self.assertEqual(o["revising"], item["head"])
            job.update(state="merged", merged="f" * 40)
            self.assertTrue(pulls.update(None, s))
            self.assertNotIn("revising", o)
            self.assertEqual(o["retained"], "saved")

    def test_lost_receipt_replays_only_the_completion(self):
        s = self.s
        s["name"] = "airc-dev-" + "b" * 16
        integration.migrate(s, dict(self.trial, reviewer="other"), {})
        item = dict(self.item, author="writer", links=[])
        job = {"number": 42, "state": "testing", "task": "request"}
        s["service"]["jobs"] = {item["head"]: job}
        with (
            tempfile.TemporaryDirectory() as tmp,
            patch("integration.sign", return_value="receipt") as sign,
            patch("pulls.sibling", return_value=self.reviewer),
            patch("participant.membership", return_value=True),
            patch("pulls.entries", return_value=[("one", item)]),
            patch(
                "participant.agent", side_effect=[RuntimeError("lost"), {"id": "cancel"}]
            ) as task,
        ):
            d = Path(tmp)
            with self.assertRaisesRegex(RuntimeError, "lost"):
                integration.finish(d, s, item, job, "failed", "Test failed")
            restored = pulls.r.load(d)
            self.assertEqual(integration.queue(d, restored), [])
            self.assertEqual(sign.call_args_list[0].args[3:], sign.call_args_list[1].args[3:])
            self.assertEqual(task.call_args_list[0].args[-1], task.call_args_list[1].args[-1])
            self.assertEqual(restored["service"]["jobs"][item["head"]]["state"], "failed")

    def test_topic_retry_recovers_pr_and_resets_only_after_confirmation(self):
        s = self.s
        integration.migrate(s, self.trial, {})
        s.update(base=self.item["base"], run_deadline=self.end)
        s["service"]["submitting"] = dict(self.item)
        head = self.item["head"]
        with (
            tempfile.TemporaryDirectory() as d,
            patch("pulls.delivery.permitted"),
            patch("pulls.lookup", return_value={"state": "open", "number": 42}),
            patch("pulls.worker", side_effect=[head, "", s["branch"], ""]),
            patch("pulls.p.agent", return_value={"id": "notice"}),
            patch("pulls.r.checkpoint", return_value="checked"),
            patch("deploy.push") as push,
            patch("pulls.api") as api,
        ):
            mirror = upstream.Mirror(Path(d))
            with (
                patch.object(mirror, "git", return_value=head + " refs/heads/topic"),
                patch.object(mirror, "observe", return_value=head),
            ):
                pulls.finish(Path(d), s, mirror)
            api.assert_not_called()
            push.assert_not_called()
            self.assertNotIn("submitting", s["service"])
            self.assertEqual(s["service"]["pulls"][0]["notice"], "notice")

    def test_local_branch_review_merge_and_base_race(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            remote = root / "remote.git"

            def git(*args):
                return subprocess.check_output(
                    ["git", "-c", "user.name=Test", "-c", "user.email=test@example.invalid", *args],
                    cwd=tmp,
                    text=True,
                ).strip()

            git("init", "-q", "-b", "master")

            def commit(filename, content):
                (root / filename).write_text(content)
                git("add", filename)
                git("commit", "-qm", filename)
                return git("rev-parse", "HEAD")

            base = commit("base", "base")
            git("clone", "-q", "--bare", ".", str(remote))
            url = remote.as_uri()
            git("switch", "-qc", self.s["branch"])
            head = commit("work", "work")
            ref = self.s["branch"] + "-" + head[:12]
            mirror = upstream.Mirror(root)

            def local(*args, command, data, **kwargs):
                with tempfile.TemporaryDirectory(dir=root) as where:
                    return subprocess.check_output(
                        command,
                        input=data,
                        env={
                            "PATH": os.environ["PATH"],
                            "HOME": where,
                            "TMPDIR": where,
                            "GIT_CONFIG_NOSYSTEM": "1",
                        },
                    ).decode()

            def bundle(start):
                git("bundle", "create", "topic.bundle", start + "..HEAD")
                return (root / "topic.bundle").read_bytes()

            integration.migrate(self.s, self.trial, {})
            s = dict(self.s, base=base, push_target=ref)
            with (
                patch("upstream.URL", url),
                patch("deploy.REMOTE", url),
                patch("deploy.transport", return_value=[]),
                patch("deploy.container", side_effect=local),
            ):
                deploy.push(s, head, bundle(base))
                self.assertEqual(mirror.observe(ref), head)
                updated = commit("fix", "fix")
                deploy.push(dict(s, previous_topic_head=head), updated, bundle(base))
                git("switch", "-q", "master")
                tip = commit("other", "other")
                git("push", "-q", url, "master")
                self.assertEqual(mirror.observe(), tip)
                old = dict(
                    self.item,
                    ref=ref,
                    head=updated,
                    base=base,
                    author="writer",
                    links=[],
                    state="failed",
                    report="old",
                    body="Description",
                )
                writer = dict(self.s, base=base, checkpoint="saved")
                o = writer["service"]
                o.update(revising=updated, pulls=[old])
                with (
                    patch("pulls.worker", side_effect=[base, "", base, ""]),
                    patch("pulls.r.checkpoint", return_value="saved"),
                    patch("pulls.shared_failure", return_value=True),
                    patch("pulls.lookup", return_value={"number": 42, "state": "open"}),
                    patch("pulls.delivery.permitted"),
                    patch("pulls.p.agent", return_value={"id": "new"}),
                ):
                    self.assertTrue(pulls.refresh_failed(root, writer, mirror, tip))
                fresh = next(iter(pulls.latest(writer)))
                self.assertNotIn("report", fresh)
                self.assertEqual(fresh["state"], "review")
                self.assertEqual(fresh["body"], "Description")
                self.assertNotIn("revising", o)
                self.assertEqual(fresh["head"], mirror.observe(ref))
                self.assertEqual(
                    mirror.git("show", "-s", "--format=%P", fresh["head"]), updated + " " + tip
                )
                self.assertEqual(mirror.observe(), tip)
                updated = fresh["head"]
                candidate = integration.candidate(
                    mirror, {"ref": ref, "head": updated, "number": 42}, tip
                )
                self.assertEqual(
                    mirror.git("show", "-s", "--format=%P", candidate), tip + " " + updated
                )
                mirror.git("update-ref", "refs/airc/candidate", candidate)
                data = mirror.git(
                    "bundle", "create", "-", tip + "..refs/airc/candidate", binary=True
                )
                integ = dict(s, integrator=True, push_target="master")
                with self.assertRaises(deploy.BaseMoved):
                    deploy.push(integ, candidate, data)
                self.assertEqual(mirror.observe(), tip)
                deploy.push(dict(integ, base=tip), candidate, data)
                self.assertEqual(mirror.observe(), candidate)
                self.assertTrue(mirror.contains(candidate, updated))
