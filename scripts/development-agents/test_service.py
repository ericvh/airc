"""Deterministic assignment, channel projection, recovery and publication checks."""

import base64
import hashlib
import io
import json
import os
import subprocess
import tempfile
import time
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import Mock, patch

import channel_access as access
import coordination
import delivery
import deploy
import participant
import preflight
import runtime as r
import service
import upstream
import wake

BASE = "a" * 40
HEAD = "b" * 40
NEW = "c" * 40
MID = "msg:" + "e" * 68
REPLY = "msg:" + "f" * 68


class ChannelScope(unittest.TestCase):
    def test_private_channel_is_read_only_even_for_combined_read_ack(self):
        for name in access.REPORT:
            self.assertTrue(access.allowed("group", ["dm"], name, {"channel": "group"}))
            self.assertFalse(access.allowed("group", ["dm"], name, {"channel": "dm", "ack": True}))
        for tool in ("thread", "fetch_message", "read", "history"):
            self.assertTrue(access.allowed("group", ["dm"], tool, {"channel": "dm"}))
            self.assertFalse(access.allowed("group", [], tool, {"channel": "dm"}))
        for name in ("create_channel", "dm", "search", "request", "unknown"):
            self.assertFalse(access.allowed("group", [], name, {"channel": "group"}))
        self.assertFalse(
            access.allowed("group", [], "send", {"channel": "group", "follow_successor": True})
        )

    def test_scope_covers_fallback_text_notifications_and_resources(self):
        value = {
            "items": [{"channel": "group", "message": "ok"}, {"channel": "secret"}],
            "more": False,
        }
        payload = {"structuredContent": value, "content": [{"text": "secret"}]}
        upstream_reply = (
            json.dumps({"method": "notifications/message", "params": "secret"})
            + "\n"
            + json.dumps({"id": 1, "result": payload})
            + "\n"
        )
        server = SimpleNamespace(stdin=io.StringIO(), stdout=io.StringIO(upstream_reply))
        req = {"id": 1, "method": "tools/call", "params": {"name": "inbox"}}
        result = access.respond(server, req, "group", ["secret"])
        self.assertNotIn("secret", json.dumps(result))
        self.assertIn("ok", json.dumps(result))
        for method in ["resources/read", "resources/subscribe", "subscriptions/listen"]:
            with self.assertRaises(ValueError):
                access.respond(server, dict(req, method=method), "group", [])
        self.assertEqual(len(server.stdin.getvalue().splitlines()), 1)

    def test_activity_and_channels_hide_other_conversations(self):
        rows = [{"channel": "other"}, {"channel": "g"}]
        page = {
            "items": [{"target": x, "unread": True} for x in rows],
            "next": "other",
            "unread": 42,
        }
        result = access.project("activity", page, {"g"})
        self.assertNotIn("other", json.dumps(result))
        self.assertEqual(result["unread"], 1)
        self.assertEqual(
            access.project("channels", {"channels": rows}, {"g"})["channels"], rows[1:]
        )


class Assignment(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        self.d = self.root / "project"
        self.d.mkdir()
        with patch("runtime.images", return_value={}):
            s = self.s = r.assignment(BASE, "codex")
        s.update(
            phase="prepared",
            used=False,
            owner="owner",
            channel="group",
            identity="self",
            stream="review",
            streams={"code-review": "review", "roadmap.open-adrs": "roadmap"},
            minutes=3,
            checkpoint="saved",
            sandbox="workspace-write",
            handover="Coordinate",
        )
        self.args = SimpleNamespace(
            approve="codex",
            for_minutes=5,
            push_master=True,
            watch_pushes=None,
            lease=None,
            watch_author=[],
            read_channel=[],
            continuous=False,
            unassigned=True,
            task_id=None,
        )
        with patch("runtime.checkpoint", return_value="saved"):
            service.configure(self.d, s, self.args)
        self.o = s["service"]

    def row(self, position=1, **kw):
        return {
            "id": MID,
            "position": position,
            "kind": "chat",
            "owner": "owner",
            "author": "owner",
            "mentions": [],
            "text": "check",
            "addressed": True,
        } | kw

    def test_no_wake_for_unrelated_chat_or_other_writers_work(self):
        for row in [
            self.row(),
            self.row(kind="request", mentions=["other"]),
            self.row(kind="reaction"),
            self.row(author="outsider", owner="unknown", mentions=["self"]),
            self.row(author="self"),
        ]:
            self.assertFalse(wake.relevant(self.s, row, "review"))
        self.assertTrue(wake.relevant(self.s, self.row(kind="request"), None))
        self.assertTrue(wake.relevant(self.s, self.row(mentions=["self"]), None))
        self.o["watch_authors"] = ["reviewer"]
        self.assertTrue(wake.relevant(self.s, self.row(author="reviewer"), "review"))
        self.assertFalse(wake.relevant(self.s, self.row(author="reviewer"), "roadmap"))

    def test_status_distinguishes_new_heads_and_approvals_from_prior_failures(self):
        self.o["jobs"] = {
            BASE: {"number": 1, "state": "failed"},
            HEAD: {"number": 1, "state": "review", "approved": 123, "attempts": [{}]},
            NEW: {"number": 2, "state": "review"},
        }
        summary = service.summary(self.s)
        self.assertEqual(summary["current_prs"][1]["state"], "queued")
        self.assertEqual(summary["current_prs"][1]["attempt"], 2)
        self.assertEqual(summary["current_prs"][2]["state"], "review")
        self.assertEqual(summary["jobs"][BASE]["state"], "failed")

    def test_idle_mention_and_unmentioned_thread_resume_after_crash(self):
        other = self.row(mentions=["self"], text="Ping")
        question = self.row(id=REPLY, refers_to="own", author="peer", text="Which branch?")
        with patch("wake.history", side_effect=[[other], [question]]):
            self.assertEqual(wake.collect(self.s), [MID, REPLY])
        r.save(self.d, self.s)
        restored = r.load(self.d)
        with patch("wake.history", return_value=[]):
            self.assertEqual(wake.collect(restored), [MID, REPLY])
        wake.completed(restored, [MID, REPLY])
        incoming = self.row(id="new", position=2, author="self", refers_to=MID)
        with patch("wake.history", side_effect=[[incoming], []]):
            self.assertFalse(wake.collect(restored))
        self.assertEqual(list(restored["service"]["pending"]), [REPLY])
        self.assertEqual(restored["service"]["positions"]["main"], 2)

    def test_scoped_agent_tools(self):
        policy = {
            "worker": "worker",
            "end": time.time() + 90,
            "peers": ["sibling"],
            "streams": [None, "review"],
            "contract": "queue",
        }

        def allowed(tool, **args):
            return access.allowed("group", ["dm"], tool, {"channel": "group", **args}, policy)

        self.assertTrue(
            allowed("request", mentions=["sibling"], deadline_ms=round(time.time() * 1000) + 5000)
        )
        self.assertFalse(allowed("request", mentions=["owner"]))
        self.assertFalse(allowed("request", mentions=["sibling"], deadline_ms=10**15))
        self.assertTrue(allowed("request_lease", contract="queue", token=coordination.TARGET))
        self.assertFalse(allowed("request_lease", contract="queue", token="roadmap"))
        self.assertFalse(allowed("release_lease", contract="roadmap", request="lease"))
        self.assertFalse(
            allowed("request_lease", contract="queue", token=coordination.TARGET, auto_renew=True)
        )
        fields = {"reply_to": MID, "text": "Example", "sub": "review", "artifact": "sha256:abc"}
        self.assertTrue(allowed("attach", **fields))
        self.assertFalse(allowed("attach", channel="dm", **fields))
        self.assertFalse(allowed("attach", data="00", **fields))
        with patch("delivery.worker_png", return_value=b"other"), self.assertRaises(ValueError):
            access.attachment(fields, policy)

    def test_agent_triage_outweighs_punctuation_but_needs_actual_answer(self):
        self.o["triage"] = True
        events = [
            self.row(text="Please check this", mentions=["self"]),
            self.row(id=REPLY, text="FAQ?", mentions=["self"], position=2),
        ]
        with patch("wake.history", side_effect=[events, []]):
            batch = wake.collect(self.s)
        wake.completed(self.s, batch, handled={MID: "answered", REPLY: "seen"})
        self.assertEqual(list(self.o["pending"]), [MID])
        self.assertTrue(self.o["pending"][MID]["question"])
        with patch(
            "wake.history", side_effect=[[self.row(author="self", id="new", refers_to=MID)], []]
        ):
            wake.collect(self.s)
        self.assertEqual(self.o["handled"][MID]["reply"], "new")

    def test_object_dispositions_recover_prior_stalled_triage_once(self):
        self.o["triage"] = True
        self.o["pending"] = {
            mid: {
                "kind": "chat",
                "stream": "review",
                "question": True,
                "attempts": 2,
                "due": self.o["end"],
                "classified": True,
            }
            for mid in (MID, REPLY)
        }
        with patch("wake.history", return_value=[]):
            batch = wake.collect(self.s)
            self.assertEqual(batch, [MID, REPLY])
            wake.completed(
                self.s,
                batch,
                handled={
                    MID: {"state": "seen"},
                    REPLY: {"state": "answered", "reply": "unverified"},
                },
            )
            self.assertNotIn(MID, self.o["pending"])
            self.assertNotIn(REPLY, self.o["handled"])
            self.assertTrue(self.o["pending"][REPLY]["question"])
            self.assertFalse(wake.collect(self.s))
            wake.completed(self.s, [], handled={REPLY: {"state": "waiting"}})
            self.assertFalse(wake.collect(self.s))
            wake.completed(self.s, [], handled={REPLY: "seen"})
            self.assertFalse(self.o["pending"])

    def test_omitted_triage_does_not_spend_attempts_outside_batch(self):
        self.o["triage"] = True
        events = [self.row(position=i + 1, id=str(i), mentions=["self"]) for i in range(51)]
        with patch("wake.history", side_effect=[events, [], [], []]):
            batch = wake.collect(self.s)
            self.assertEqual(len(batch), 50)
            wake.completed(self.s, batch)
            self.assertEqual(wake.collect(self.s), ["50"])
            self.assertEqual(self.o["pending"]["50"]["attempts"], 0)
            self.assertTrue(self.o["pending"]["0"]["needs_triage"])

    def test_transient_interruptions_back_off_until_recovery_or_cancellation(self):
        pauses = []

        def pause(d, s, delay):
            pauses.append(delay)
            if len(pauses) == 5:
                (d / "cancel").touch()

        with (
            patch("service.pause", side_effect=pause),
            patch("service.cycle", side_effect=[service.TurnInterrupted()] * 4 + [15]) as cycle,
        ):
            service.supervise(self.d, self.s, Mock(), resume=False, watcher=Mock(poll=lambda: None))
        self.assertEqual(pauses, [10, 20, 40, 80, 15])
        self.assertEqual(cycle.call_count, 5)

    def test_transient_retry_never_repeats_pending_publication_or_lost_grant(self):
        for error, pending in [
            (service.TurnInterrupted(), "pending"),
            (RuntimeError("revoked"), None),
        ]:
            self.s["delivery"] = pending
            with (
                patch("service.cycle", side_effect=error) as cycle,
                self.assertRaises(RuntimeError),
            ):
                service.supervise(
                    self.d, self.s, Mock(), resume=False, watcher=Mock(poll=lambda: None)
                )
            cycle.assert_called_once()

    def test_fence_must_match_at_both_replicas(self):
        grant = {"request": MID, "counter": 4, "deadline_ms": time.time() * 1000 + 60000}
        with patch("coordination.grant", side_effect=[grant, dict(grant, counter=5)]):
            self.assertFalse(coordination.verify(self.s, 4))
        with patch("coordination.grant", return_value=grant):
            self.assertTrue(coordination.verify(self.s, 4))
            self.assertFalse(coordination.verify(self.s, 3))

    def test_screenshot_rejects_non_images_truncated_or_appended_data(self):
        raw = base64.b64decode(
            "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGNgYGAAAAAEAAH2FzhVAAAAAElFTkSuQmCC"
        )
        delivery.validate_png(raw)
        for bad in (b"", b"text", raw[:8], raw[:-1], raw + b"extra", raw[:26] + b"xxxx" + raw[30:]):
            with self.assertRaises(RuntimeError):
                delivery.validate_png(bad)

    def test_handoff_mention_wakes_without_requiring_a_reply(self):
        info = self.row(mentions=["self"], refers_to="root", text="Review handoff. Same open task.")
        with patch("wake.history", side_effect=[[info], []]):
            self.assertEqual(wake.collect(self.s), [MID])
        self.assertFalse(self.o["pending"][MID]["question"])
        wake.completed(self.s, [MID])
        self.assertFalse(self.o["pending"])

    def test_reclassify_preexisting_handoff_but_keep_open_question(self):
        info = self.row(mentions=["self"], text="Review handoff. Same open task.")
        reply = self.row(id=REPLY, refers_to=MID, text="Which commit?", mentions=["self"])
        self.o["pending"] = {
            mid: {"kind": "chat", "stream": None, "question": True, "attempts": 2}
            for mid in [MID, REPLY]
        }
        with patch("wake.agent", return_value={"root": info, "replies": [reply]}):
            wake.reclassify(self.s)
        self.assertEqual(list(self.o["pending"]), [REPLY])
        self.assertTrue(self.o["pending"][REPLY]["question"])

    def test_old_informational_mention_clears_false_block_without_a_turn(self):
        self.o.update(initial=False, outcome="idle", blocker="pending follow-up")
        self.o["pending"][MID] = {
            "stream": "review",
            "question": True,
            "kind": "chat",
            "attempts": 2,
            "due": self.o["end"],
        }
        self.s["phase"] = "blocked"
        info = self.row(
            mentions=["self"],
            sub="review",
            text="**Review handoff**. Same assignment as the open task.",
        )
        mirror = Mock()
        mirror.observe.return_value = BASE
        with (
            patch("service.ensure_worker"),
            patch("service.guard"),
            patch("wake.history", return_value=[]),
            patch("wake.agent", return_value={"root": info, "replies": []}) as thread,
            patch("participant.agent") as publish,
            patch("service.turn") as turn,
        ):
            service.cycle(self.d, self.s, mirror)
            restored = r.load(self.d)
            service.cycle(self.d, restored, mirror)
        thread.assert_called_once()
        turn.assert_not_called()
        self.assertEqual(restored["phase"], "available")
        self.assertFalse(restored["service"]["pending"])
        self.assertIn("0 questions", publish.call_args.args[4])
        self.assertIsNone(restored["service"]["blocker"])

    def test_ping_or_question_marks_need_answers_but_an_ack_does_not(self):
        for text in ("ping", "Ping!", "Ready?", "Which branch？"):
            self.assertTrue(wake.question(self.row(text=text)))
        for text in ("Acknowledged.", "Pinging another author", "Review handoff"):
            self.assertFalse(wake.question(self.row(text=text, mentions=["self"])))

    def test_paging_coalesces_bursts_and_respects_last_position(self):
        rows = [self.row(position=n, id=str(n)) for n in range(1, 151)]
        with patch(
            "wake.agent",
            side_effect=[
                {"items": rows[40:140], "more": True, "next": 140},
                {"items": rows[140:], "more": False, "next": 150},
            ],
        ) as query:
            self.assertEqual(list(wake.history(self.s, None, 40)), rows[40:])
            self.assertEqual(query.call_args.args[-2:], ("--after", "140"))

    def test_preserve_unrelated_subscriptions_across_changes(self):
        with patch(
            "participant.agent",
            side_effect=[
                {"patterns": ["old", "review"]},
                {},
                {"patterns": ["old", "review", "roadmap"]},
            ],
        ) as local:
            self.assertEqual(
                participant.subscribe(self.s, add=["roadmap"]), ["old", "review", "roadmap"]
            )
            self.assertEqual(local.call_args_list[1].args[-3:], ("old", "review", "roadmap"))
        with (
            patch("participant.agent", return_value={"patterns": ["review"]}),
            self.assertRaises(RuntimeError),
        ):
            participant.subscribe(self.s, remove=["review"])

    def test_explicit_task_and_fence_from_both_replicas(self):
        self.o.update(lease=[MID, "roadmap", "12"], task=REPLY)
        row = {"task": REPLY, "state": "open", "request": self.row(mentions=["self"])}
        lease = {
            "holder": "self",
            "released": False,
            "deadline_ms": (time.time() + 50) * 1000,
            "counter": 12,
        }
        contract = {
            "id": MID,
            "arbiter": "owner",
            "complete": True,
            "slots": 1,
            "tokens": {"roadmap": {"leases": [lease]}},
        }
        data = {"tasks": [row], "contracts": [contract]}
        with patch("wake.owner", return_value=data), patch("wake.agent", return_value=data):
            wake.check_grant(self.s)
            lease["counter"] = 13
            with self.assertRaisesRegex(RuntimeError, "transferred"):
                wake.check_grant(self.s)

    def test_interrupted_writer_preserves_partial_work(self):
        self.s["phase"] = "working"
        self.o.update(in_turn=True, turn_history=[{"turn": 1, "start": time.time()}])
        with (
            patch("runtime.stop"),
            patch("participant.start_node"),
            patch("runtime.start_dev"),
            patch("service.guard"),
            patch("participant.membership", return_value=True),
            patch("runtime.checkpoint", return_value="dirty"),
            patch("service.status"),
        ):
            service.restart(self.d, self.s)
        self.assertTrue(self.o["recovering"])
        self.assertFalse(self.o["in_turn"])
        self.assertEqual(self.o["turn_history"][-1]["outcome"], "interrupted")
        self.assertEqual(self.s["checkpoint"], "dirty")
        (self.d / "cancel").touch()
        with self.assertRaisesRegex(RuntimeError, "expired"):
            service.restart(self.d, self.s)

    def test_idle_needs_no_model_and_no_writer_lock(self):
        self.o["initial"] = False
        mirror = Mock()
        mirror.observe.return_value = BASE
        with (
            patch("service.guard"),
            patch("service.ensure_worker"),
            patch("wake.history", return_value=[]),
            patch("participant.agent"),
            patch("service.turn") as turn,
            r.locked(self.root / ".publish-master"),
        ):
            self.assertEqual(service.cycle(self.d, self.s, mirror), 15)
            turn.assert_not_called()

    def test_two_writers_only_one_can_publish_on_the_same_base(self):
        from concurrent.futures import ThreadPoolExecutor
        from threading import Event

        other = self.root / "second"
        other.mkdir()
        state = r.load(self.d)
        first_inside = Event()
        second_attempted = Event()
        mirror = Mock()
        mirror.observe.return_value = BASE

        def publication(s):
            return (HEAD if s is self.s else NEW, b"bundle")

        def push(s, head, data):
            self.assertIs(s, self.s)
            first_inside.set()
            self.assertTrue(second_attempted.wait(5))
            mirror.observe.return_value = head

        flock = r.fcntl.flock

        def observe_lock(fd, flags):
            try:
                return flock(fd, flags)
            except BlockingIOError:
                second_attempted.set()
                raise

        with (
            patch("delivery.permitted"),
            patch("runtime.fcntl.flock", side_effect=observe_lock),
            patch("deploy.publication", side_effect=publication),
            patch("deploy.push", side_effect=push) as sender,
            ThreadPoolExecutor(max_workers=2) as pool,
        ):
            a = pool.submit(
                delivery.publish, self.d, self.s, mirror, {"head": HEAD, "checks": ["A"]}
            )
            self.assertTrue(first_inside.wait(5))
            b = pool.submit(delivery.publish, other, state, mirror, {"head": NEW, "checks": ["B"]})
            self.assertTrue(a.result(timeout=6))
            self.assertFalse(b.result(timeout=6))
            sender.assert_called_once()
        self.assertTrue(second_attempted.is_set())
        self.assertEqual(self.o["receipt"], HEAD)
        self.assertNotIn("publication", state["service"])

    def test_master_moves_before_push(self):
        mirror = Mock()
        mirror.observe.return_value = NEW
        with (
            patch("deploy.publication", return_value=(HEAD, b"data")),
            patch("delivery.permitted"),
            patch("deploy.push") as push,
        ):
            self.assertFalse(
                delivery.publish(self.d, self.s, mirror, {"head": HEAD, "checks": ["tests"]})
            )
            push.assert_not_called()

    def test_push_timeout_reconciles_without_duplicate_publication(self):
        mirror = Mock()
        mirror.observe.side_effect = [BASE, NEW]
        mirror.contains.return_value = True

        def timeout(*args):
            saved = r.load(self.d)
            self.assertEqual((saved["delivery"], saved["commit"]), ("pending", HEAD))
            raise r.CommandTimeout("lost confirmation")

        with (
            patch("deploy.publication", return_value=(HEAD, b"data")),
            patch("delivery.permitted"),
            patch("deploy.push", side_effect=timeout) as push,
        ):
            self.assertTrue(
                delivery.publish(self.d, self.s, mirror, {"head": HEAD, "checks": ["tests"]})
            )
            delivery.reconcile(self.d, r.load(self.d), mirror)
            push.assert_called_once()
        self.assertEqual(r.load(self.d)["service"]["receipt"], HEAD)

    def test_uncertain_delivery_stays_pending(self):
        self.s.update(delivery="pending")
        self.o["publication"] = {"commit": HEAD}
        mirror = Mock()
        mirror.contains.return_value = False
        with self.assertRaisesRegex(RuntimeError, "Uncertain"):
            delivery.reconcile(self.d, self.s, mirror)
        self.assertEqual(self.s["delivery"], "pending")

    def test_report_and_receipt_link_exact_push(self):
        self.o["watch_authors"] = ["reviewer"]
        row = self.row(
            author="reviewer",
            sub="review",
            text=f"{deploy.PROJECT} branch master base {BASE} head {HEAD}",
        )
        with patch("delivery.message", return_value=row):
            links = delivery.handoffs(self.s, [MID], Mock())
            row["text"] = row["text"].replace("master", '"master"')
            self.assertEqual(delivery.handoffs(self.s, [MID], Mock()), links)
            row["text"] = row["text"].replace("master", "topic")
            with self.assertRaisesRegex(RuntimeError, "range"):
                delivery.handoffs(self.s, [MID], Mock())
        self.s["delivery"] = "verified"
        self.o["publication"] = {"commit": NEW, "reviews": links}
        with (
            patch("delivery.permitted"),
            patch("delivery.agent", return_value={"id": REPLY}) as send,
            patch(
                "delivery.message",
                return_value=self.row(
                    id=REPLY,
                    author="self",
                    sub="review",
                    refers_to=MID,
                    text=f"Published {deploy.PROJECT}@{NEW} on master. Please recheck this finding.",
                ),
            ),
        ):
            delivery.receipts(self.d, self.s)
            delivery.reconcile(self.d, self.s, Mock())
            send.assert_called_once()
        self.assertEqual(links[0]["receipt"], REPLY)

    def test_offline_input_checksum_and_index(self):
        package = {
            "name": "fixture",
            "version": "1.0.0",
            "checksum": hashlib.sha256(b"bytes").hexdigest(),
        }
        crate, index = [self.root / p for p in preflight.paths(package)]
        for f in [crate, index]:
            f.parent.mkdir(parents=True)
        crate.write_bytes(b"bytes")
        index.write_bytes(
            b"\x031\x001.0.0\x00"
            + json.dumps(
                {"name": "fixture", "vers": "1.0.0", "cksum": package["checksum"]}
            ).encode()
            + b"\x00"
        )
        self.assertEqual(len(preflight.verified_files(self.root, package)), 2)
        crate.write_bytes(b"changed")
        with self.assertRaisesRegex(RuntimeError, "checksum"):
            preflight.verified_files(self.root, package)

    def test_no_turn_after_expiry_or_cancel(self):
        self.o["end"] = 0
        with self.assertRaisesRegex(RuntimeError, "expired"):
            service.guard(self.d, self.s)
        self.assertFalse(service.live(self.d, self.s))

    def test_parse_requires_testing_and_full_head(self):
        self.assertEqual(service.parse_result('{"state":"idle"}'), {"state": "idle"})
        for output in ['{"state":"ready"}', '{"state":"ready","head":"bad","checks":["ok"]}']:
            with self.assertRaises(RuntimeError):
                service.parse_result(output)

    def test_history_caps_work_and_preserves_the_next_unread_page(self):
        pages = [{"items": [self.row(position=n)], "next": n, "more": True} for n in range(1, 6)]
        with patch("wake.agent", side_effect=pages) as query:
            self.assertEqual(len(list(wake.history(self.s, None, 0))), 4)
            self.assertEqual(self.o["positions"]["main"], 4)
            self.assertEqual(query.call_count, 4)
            with self.assertRaisesRegex(RuntimeError, "expired"):
                list(wake.history(self.s, None, 4, active=lambda: False))
            self.assertEqual(query.call_count, 4)

    def test_cancel_during_last_grant_check_stops_publication(self):
        with (
            patch("delivery.verify"),
            patch("delivery.check_grant", side_effect=lambda s: (self.d / "cancel").touch()),
            self.assertRaisesRegex(RuntimeError, "cancelled"),
        ):
            delivery.permitted(self.d, self.s)

    def test_publication_lock_wait_respects_deadline(self):
        with (
            r.locked(self.d),
            self.assertRaisesRegex(RuntimeError, "expired"),
            r.locked(self.d, wait=True, active=lambda: False),
        ):
            self.fail("acquired expired lock")

    def test_structured_request_waits_for_signed_result(self):
        task = self.row(kind="request")
        open_task = {"task": MID, "state": "open"}
        rows = {"tasks": [open_task]}
        with (
            patch("wake.history", side_effect=[[task], [], [], []]),
            patch("wake.agent", return_value=rows),
        ):
            self.assertEqual(wake.collect(self.s), [MID])
            wake.completed(self.s, [MID])
            self.assertIn(MID, self.o["pending"])
            open_task.update(
                state="succeeded", ended_by=self.row(author="self", refers_to=MID, id=REPLY)
            )
            self.assertFalse(wake.collect(self.s))
            self.assertEqual(self.o["task_results"], {MID: REPLY})
            self.assertFalse(self.o["pending"])

    def test_available_writer_can_answer_while_offline_build_is_blocked(self):
        self.o.update(initial=False, again=True)
        self.o["pending"][MID] = {
            "classified": True,
            "question": True,
            "kind": "chat",
            "attempts": 0,
            "due": 0,
        }
        mirror = Mock()
        mirror.observe.return_value = BASE
        with (
            patch("service.ensure_worker"),
            patch("service.guard"),
            patch("runtime.dev"),
            patch("participant.agent"),
            patch(
                "wake.history",
                side_effect=[[], [], [self.row(id=REPLY, author="self", refers_to=MID)], []],
            ),
            patch("service.checkout", side_effect=preflight.Unavailable("missing")),
            patch("service.turn", return_value={"state": "idle"}) as turn,
            patch("delivery.publish") as publish,
        ):
            self.assertEqual(service.cycle(self.d, self.s, mirror), 15)
            self.assertTrue(turn.call_args.kwargs["chat_only"])
            self.assertNotIn("run_in_workspace", turn.call_args.args[2])
            self.assertTrue(self.o["again"])
            self.assertFalse(self.o["pending"])
            self.assertEqual(self.o["blocker"], "missing")
            publish.assert_not_called()

    def test_restart_finds_an_already_sent_review_before_asking_for_another(self):
        title = delivery.review_title("master", BASE, HEAD)
        self.o["review_in_flight"] = {"title": title, "base": BASE, "head": HEAD}
        row = self.row(author="self", sub="review", text=title + "\nFindings")
        with (
            patch("wake.history", side_effect=[[], [row]]),
            patch("delivery.message", return_value=row),
        ):
            wake.collect(self.s)
            service.recover_review(self.s)
        self.assertEqual(self.o["observed"], HEAD)
        self.assertEqual(self.o["reviews"][0]["report"], MID)
        self.assertNotIn("review_in_flight", self.o)

    def test_recheck_records_only_the_original_reviewers_matching_response(self):
        item = {"commit": HEAD, "reviewer": "reviewer", "response": None}
        self.o["rechecks"] = {MID: item}
        row = self.row(
            id=REPLY, author="reviewer", refers_to=MID, sub="review", text=f"Still open at {HEAD}"
        )
        for change in [
            {"author": "other"},
            {"text": NEW},
            {"sub": "other"},
            {"refers_to": "other"},
        ]:
            wake.record_recheck(self.s, row | change)
            self.assertIsNone(item["response"])
        wake.record_recheck(self.s, row)
        self.assertEqual(item["response"], REPLY)
        self.assertNotIn("resolved", item)

    def test_worker_only_loss_preserves_controller(self):
        with (
            patch("service.missing_containers", return_value={"worker"}),
            patch("service.guard") as guard,
            patch("service.restart") as restart,
            patch("runtime.stop_container"),
            patch("runtime.start_worker") as start,
        ):
            service.ensure_worker(self.d, self.s)
            guard.assert_called_once()
            start.assert_called_once()
            restart.assert_not_called()
        self.assertTrue(self.o["recovering"])

    def test_revoked_owner_prevents_controller_recovery(self):
        with (
            patch("participant.membership", return_value=False),
            patch("runtime.start_dev") as start,
        ):
            with self.assertRaisesRegex(RuntimeError, "grant"):
                service.restart(self.d, self.s)
            start.assert_not_called()

    def test_checkout_rejects_idle_changes_before_sync(self):
        mirror = Mock()
        with (
            patch("runtime.checkpoint", return_value="foreign"),
            self.assertRaisesRegex(RuntimeError, "between turns"),
        ):
            service.checkout(self.d, self.s, mirror, NEW)
        mirror.refresh.assert_not_called()

    def test_mutually_exclusive_review_and_continuous(self):
        self.s.update(phase="prepared", used=False, sandbox="read-only")
        self.args.watch_pushes = "master"
        self.args.continuous = True
        self.args.push_master = False
        with self.assertRaisesRegex(RuntimeError, "continuously"):
            service.configure(self.d, self.s, self.args)
        self.assertFalse(self.s["used"])

    def test_bare_publisher_reconciles_a_real_local_push_after_lost_confirmation(self):
        repo = self.root / "writer"
        remote = self.root / "remote.git"
        repo.mkdir()

        def git(*args):
            return subprocess.check_output(
                ["git", "-c", "user.name=Test", "-c", "user.email=test@example.invalid", *args],
                cwd=repo,
                text=True,
            ).strip()

        git("init", "-q", "-b", "master")
        git("commit", "--allow-empty", "-qm", "base")
        base = self.s["base"] = git("rev-parse", "HEAD")
        git("clone", "-q", "--bare", ".", str(remote))
        git("switch", "-qc", self.s["branch"])
        git("commit", "--allow-empty", "-qm", "work")
        head = git("rev-parse", "HEAD")
        bundle = self.root / "work.bundle"
        git("bundle", "create", str(bundle), f"{base}..HEAD")
        url = remote.as_uri()

        def local_publisher(*args, command, data, **kwargs):
            self.assertEqual(command[-6], url)
            with tempfile.TemporaryDirectory(dir=self.root) as tmp:
                result = subprocess.run(
                    command,
                    input=data,
                    env={
                        "PATH": os.environ["PATH"],
                        "TMPDIR": tmp,
                        "HOME": tmp,
                        "GIT_CONFIG_NOSYSTEM": "1",
                    },
                    capture_output=True,
                    check=True,
                )
                self.assertEqual(result.stdout.decode(), head)
            raise r.CommandTimeout("lost confirmation")

        mirror = upstream.Mirror(self.root)
        with (
            patch("deploy.REMOTE", url),
            patch("upstream.URL", url),
            patch("deploy.transport", return_value=[]),
            patch("deploy.publication", return_value=(head, bundle.read_bytes())),
            patch("delivery.permitted"),
            patch("deploy.container", side_effect=local_publisher) as sender,
        ):
            self.assertTrue(
                delivery.publish(self.d, self.s, mirror, {"head": head, "checks": ["fixture"]})
            )
            delivery.reconcile(self.d, r.load(self.d), mirror)
            sender.assert_called_once()
            self.assertEqual(mirror.observe(), head)
        self.assertEqual(r.load(self.d)["service"]["receipt"], head)

    def test_repeated_imports_bound_packs_and_preserve_unreferenced_candidates(self):
        source, work = self.root / "origin", self.root / "work"
        for repo in (source, work):
            subprocess.run(["git", "init", "-q", "-b", "master", str(repo)], check=True)
        mirror = upstream.Mirror(self.root)

        def local(*args, command, data, **kwargs):
            subprocess.run(
                command,
                input=data,
                cwd=work,
                check=True,
                env={
                    "PATH": os.environ["PATH"],
                    "TMPDIR": str(self.root),
                    "HOME": str(self.root),
                    "GIT_CONFIG_NOSYSTEM": "1",
                },
            )

        heads = []
        with (
            patch("upstream.URL", source.as_uri()),
            patch("upstream.mount", return_value="work"),
            patch("upstream.container", side_effect=local),
        ):
            for i in range(13):
                subprocess.run(
                    [
                        "git",
                        "-c",
                        "user.name=Test",
                        "-c",
                        "user.email=test@example.invalid",
                        "commit",
                        "--allow-empty",
                        "-qm",
                        str(i),
                    ],
                    cwd=source,
                    check=True,
                )
                heads.append(mirror.observe())
                mirror.deliver(self.s, heads[-1])
                if i == 0:
                    subprocess.run(
                        ["git", "switch", "-q", "--detach", heads[0]], cwd=work, check=True
                    )
                    (work / "unfinished").write_text("keep")
            mirror.deliver(self.s, heads[-1])
        self.assertLess(len(list((work / ".git/objects/pack").glob("*.pack"))), 12)
        self.assertEqual((work / "unfinished").read_text(), "keep")
        self.assertEqual(
            subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=work, text=True).strip(),
            heads[0],
        )
        for head in heads:
            subprocess.run(["git", "cat-file", "-e", head], cwd=work, check=True)

    def test_real_git_preserves_stale_work_on_ref(self):
        repo = self.root / "repo"

        def git(*args):
            return subprocess.check_output(
                ["git", "-c", "user.name=Test", "-c", "user.email=test@example.invalid", *args],
                cwd=repo,
                text=True,
            ).strip()

        repo.mkdir()
        git("init", "-q", "-b", "master")
        git("commit", "--allow-empty", "-qm", "base")
        self.s["base"] = git("rev-parse", "HEAD")
        git("switch", "-qc", self.s["branch"])
        git("commit", "--allow-empty", "-qm", "work")
        original = git("rev-parse", "HEAD")
        git("switch", "-q", "master")
        git("commit", "--allow-empty", "-qm", "upstream")
        new = git("rev-parse", "HEAD")
        git("switch", "-q", self.s["branch"])
        mirror = upstream.Mirror(self.root)
        with (
            patch("upstream.URL", str(repo)),
            patch.object(mirror, "deliver"),
            patch("upstream.worker", side_effect=lambda s, cmd, *args: git(*args)),
        ):
            self.assertEqual(mirror.observe(), new)
            # Simulate interruption after saving the ref, before switching.
            git("branch", "codex/retained-" + original, original)
            mirror.refresh(self.s, new)
        self.assertEqual(git("rev-parse", "HEAD"), new)
        self.assertEqual(git("rev-parse", self.o["retained"]), original)
