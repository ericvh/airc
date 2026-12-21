"""Deterministic controls for the serialized host adapter."""

import asyncio
import json
from dataclasses import replace
from unittest import IsolatedAsyncioTestCase
from unittest.mock import AsyncMock, Mock, patch

from airc_subscription import InboxSubscription, SUBSCRIPTION, URI
from airc_wake import Binding, ClaudeStream, Codex, SharedCodex, Wake
from isolated_mcp import Registration


class RegistrationTests(IsolatedAsyncioTestCase):
    async def test_early_or_implicit_ack_is_never_forwarded(self):
        relay = Registration("fixture", {"ack", "read"})
        relay.calls.append(("send", {}, {}))
        for name, args in [("ack", {}), ("read", {"ack": True})]:
            with self.subTest(name=name):
                frame = {"method": "tools/call", "id": 2,
                         "params": {"name": name, "arguments": args}}
                reader = asyncio.StreamReader()
                reader.feed_data(json.dumps(frame).encode() + b"\n")
                reader.feed_eof()
                writer = Mock(drain=AsyncMock())
                with self.assertRaises(AssertionError):
                    await relay._pipe(reader, writer, True)
                writer.write.assert_not_called()


class WakeTests(IsolatedAsyncioTestCase):
    def setUp(self):
        self.binding = Binding("session", "airc", "reader", "owner", "channel", "sender")
        self.allowed = True
        self.host = Codex(self.rpc, asyncio.Lock(), lambda b: b == self.binding and self.allowed)
        self.wake = Wake(self.binding)
        self.calls = []
        self.signals = []
        self.thread = "session"
        self.status = "idle"
        self.lose_reply = False
        self.now = 0
        self.clock = patch("airc_wake.time", **{"monotonic.side_effect": lambda: self.now})
        self.clock.start()
        self.addCleanup(self.clock.stop)

    async def rpc(self, method, params):
        self.assertEqual(params["threadId"], "session")
        waiting = params.get("tool") == "inbox_wait"
        self.assertEqual(self.host.submissions.locked(), not waiting)
        if method == "thread/read":
            return {"thread": {"id": self.thread, "status": {"type": self.status}}}
        if method == "turn/start":
            self.signals.append(params)
            if self.lose_reply:
                raise ConnectionError
            return {"turn": {"id": "turn"}}
        self.assertEqual(method, "mcpServer/tool/call")
        self.assertEqual(params["server"], "airc")
        if waiting:
            self.calls.append(params["arguments"])
            if not self.steps:
                raise ConnectionError
            self.current = self.steps.pop(0)
            self.status = self.current.pop("status", "idle")
            self.now = self.current.pop("time", self.now)
            self.thread = self.current.pop("thread", "session")
            return {"structuredContent": {"changed": True}}
        self.assertEqual(params["tool"], "inbox_arrival")
        source = (params["arguments"]["channel"], params["arguments"]["author"])
        self.assertIn(source, self.binding.sources)
        if source != self.binding.sources[0]:
            # Another watched sender: its sample for this cycle, if scripted.
            other = self.current.get("others", {}).get(source)
            if other is None:
                return {"structuredContent": self.sample(0, channel=source[0], author=source[1],
                                                         entry=None)}
            return {"structuredContent": other}
        self.allowed = self.current.pop("allowed", True)
        # A person can start a turn after this sample and before the signal.
        self.status = self.current.pop("person", self.status)
        if self.current.pop("error", False):
            return {"isError": True, "structuredContent": {}}
        return {"structuredContent": {k: v for k, v in self.current.items() if k != "others"}}

    def sample(self, seq, **extras):
        value = {"epoch": "epoch", "revision": f"r{seq}", "sequence": seq,
                 "channel": "channel", "identity": "reader", "owner": "owner",
                 "author": "sender", "entry": {"channel": "channel",
                                              "message": f"peer data {seq}"}}
        return {**value, **extras}

    def observer(self, seq, **extras):
        """A subscription whose baseline is `sample(seq)` for the first sender.

        Other senders get the quiet sample that `rpc` gives them.
        """
        async def tool(name, arguments):
            self.assertEqual(name, "inbox_arrival")
            source = (arguments["channel"], arguments["author"])
            if source == self.binding.sources[0]:
                return self.sample(seq, **extras)
            return self.sample(0, channel=source[0], author=source[1], entry=None)

        return AsyncMock(**{"tool.side_effect": tool})

    async def play(self, *steps, error=ConnectionError):
        self.current, *self.steps = steps
        with self.assertRaises(error):
            await self.wake.run(self.host)
        self.assertFalse(self.host.submissions.locked())

    async def test_fixed_signal_busy_coalescing_and_cooldown(self):
        await self.play(self.sample(1), self.sample(2, status="active"), self.sample(3),
                        self.sample(3), self.sample(4), self.sample(5, time=30))
        self.assertEqual([p["wait_ms"] for p in self.calls],
                         [10000, 1000, 10000, 10000, 1000, 10000])
        self.assertEqual(self.signals, [{
            "threadId": "session", "input": [],
            "toolOutput": {"name": "airc_inbox",
                           "output": "Addressed AiRC messages are ready."}
        }] * 2)

    async def test_disconnect_busy_ack_and_new_epoch_are_baselines(self):
        await self.play(self.sample(1), self.sample(2, status="active"))
        await self.play(self.sample(2), self.sample(3, status="active"),
                        self.sample(3, entry=None), self.sample(3),
                        self.sample(8, epoch="new"), self.sample(8, epoch="new"))
        self.assertEqual(self.signals, [])

    async def test_unknown_outcome_never_replays(self):
        self.lose_reply = True
        await self.play(self.sample(1), self.sample(2))
        self.lose_reply = False
        self.now = 90
        await self.play(self.sample(2), self.sample(2))
        self.assertEqual(len(self.signals), 1)

    async def test_unloaded_wrong_thread_actor_owner_sender_channel_and_revocation(self):
        for key in ("thread", "status", "identity", "owner", "author", "channel", "allowed"):
            with self.subTest(key=key):
                self.set_live()
                await self.play(self.sample(1), self.sample(2, **{key: False}),
                                error=PermissionError)
        self.assertEqual(self.signals, [])

    async def test_policy_replacement_cannot_authorize_an_in_flight_old_route(self):
        original = self.host.tool

        async def change_policy(binding, name, **args):
            result = await original(binding, name, **args)
            if result.get("sequence") == 2:
                replacement = replace(binding, thread="replacement")
                self.wake.binding = replacement
                self.host.authorized = lambda candidate: candidate == replacement
            return result

        self.host.tool = change_policy
        await self.play(self.sample(1), self.sample(2), error=PermissionError)
        self.assertEqual(self.signals, [])

    async def test_claude_requires_the_connected_child_and_matching_session(self):
        process = Mock(returncode=None)
        process.stdin.drain = AsyncMock()
        stream = ClaudeStream(self.binding, process, AsyncMock(), lambda _: True)
        init = {"type": "system", "subtype": "init", "session_id": "session",
                "mcp_servers": [{"name": "airc", "status": "connected"}]}
        with self.assertRaises(ConnectionError):
            stream.observe({**init, "mcp_servers": []})
        stream.observe(init)
        await stream.submit("fixture")
        with self.assertRaises(RuntimeError):
            await stream.signal(self.binding, lambda: self.wake._check(stream, self.binding))
        with self.assertRaises(PermissionError):
            stream.observe({"type": "result", "session_id": "other", "is_error": False})
        with self.assertRaises(ConnectionError):
            await stream.signal(self.binding, lambda: self.wake._check(stream, self.binding))
        process.stdin.write.assert_called_once()

    def set_live(self):
        self.allowed = True
        self.thread = "session"
        self.status = "idle"

    async def test_bad_reference_or_transport_does_not_signal(self):
        await self.play(self.sample(1), self.sample(2, error=True))
        await self.play(self.sample(1), self.sample(2, entry={"channel": "outside"}),
                        error=ValueError)
        self.assertEqual(self.signals, [])

    async def test_single_receiver_during_locked_submission(self):
        async with self.host.submissions:
            receiver = asyncio.create_task(self.wake.run(self.host))
            await asyncio.sleep(0)
            with self.assertRaises(RuntimeError):
                await self.wake.run(self.host)
            receiver.cancel()
            with self.assertRaises(asyncio.CancelledError):
                await receiver
        self.assertEqual(self.calls, [])

    async def test_subscription_replaces_wait_and_ends_with_registration(self):
        closed = asyncio.Event()
        self.current = self.sample(0)
        subscription = self.observer(0)
        waiting = asyncio.Event()

        async def updated(pending):
            self.assertFalse(pending)
            if not self.signals:
                self.current = self.sample(1)
                return
            waiting.set()
            await asyncio.Future()

        subscription.wait.side_effect = updated
        worker = asyncio.create_task(self.wake.run(self.host, subscription, closed=closed))
        await asyncio.wait_for(waiting.wait(), 1)
        closed.set()
        await asyncio.wait_for(worker, 1)
        self.assertEqual(self.calls, [])
        self.assertEqual(len(self.signals), 1)
        with self.assertRaises(ConnectionError):
            await self.wake.run(self.host, subscription, closed=closed)

    async def test_arrival_between_subscription_and_host_check_is_not_backlog(self):
        self.current = self.sample(1)
        subscription = self.observer(0)
        subscription.wait.side_effect = [None, ConnectionError()]
        with self.assertRaises(ConnectionError):
            await self.wake.run(self.host, subscription)
        self.assertEqual(len(self.signals), 1)

    async def test_first_host_sample_after_restart_only_rebaselines(self):
        self.current = self.sample(7, epoch="restarted")
        subscription = self.observer(1)
        subscription.wait.side_effect = [None, ConnectionError()]
        with self.assertRaises(ConnectionError):
            await self.wake.run(self.host, subscription)
        self.assertEqual(self.signals, [])

    async def test_observer_eof_propagates_while_registration_is_live(self):
        closed = asyncio.Event()
        self.current = self.sample(0)
        subscription = self.observer(0)
        subscription.wait.side_effect = ConnectionError("observer ended")
        with self.assertRaisesRegex(ConnectionError, "observer ended"):
            await self.wake.run(self.host, subscription, closed=closed)
        self.assertEqual(self.signals, [])

    async def test_registration_replaced_during_the_final_check_cannot_signal(self):
        closed = asyncio.Event()
        subscription = self.observer(0)

        async def replace_registration(*args, **kwargs):
            closed.set()
            return self.sample(1)

        self.host.tool = replace_registration
        await self.wake.run(self.host, subscription, closed=closed)
        self.assertEqual(self.signals, [])
        self.assertFalse(self.host.submissions.locked())

    async def test_wrong_observer_identity_never_arms_the_host(self):
        subscription = self.observer(0, identity="other")
        with self.assertRaises(PermissionError):
            await self.wake.run(self.host, subscription)
        subscription.wait.assert_not_called()
        self.assertEqual(self.signals, [])


class SourcesTests(WakeTests):
    """One receiver watches several senders and channels with one signal."""

    def setUp(self):
        super().setUp()
        self.binding = Binding("session", "airc", "reader", "owner", "channel", "sender",
                               also=(("channel", "second"), ("other", "third")))
        self.host = Codex(self.rpc, asyncio.Lock(), lambda b: b == self.binding and self.allowed)
        self.wake = Wake(self.binding, log=lambda event, **fields: self.events.append(event))
        self.events = []

    def other(self, author, seq, channel="channel", **extras):
        return {(channel, author): self.sample(seq, channel=channel, author=author,
                                                entry={"channel": channel,
                                                       "message": f"{author} {seq}"}, **extras)}

    async def test_any_sender_wakes_once_and_a_burst_from_several_is_one_signal(self):
        await self.play(self.sample(1, others={**self.other("second", 1),
                                               **self.other("third", 1, "other")}),
                        self.sample(1, others={**self.other("second", 2),
                                               **self.other("third", 1, "other")}),
                        self.sample(2, others={**self.other("second", 2),
                                               **self.other("third", 2, "other")}, time=30),
                        self.sample(2, others={**self.other("second", 2),
                                               **self.other("third", 2, "other")}))
        self.assertEqual(len(self.signals), 2)
        self.assertEqual(self.events, ["arrival", "signal", "arrival", "arrival", "signal"])

    async def test_a_sender_on_another_channel_is_checked_against_its_own_channel(self):
        bad = self.other("third", 2, "other")
        bad[("other", "third")]["entry"]["channel"] = "channel"
        await self.play(self.sample(1, others=self.other("third", 1, "other")),
                        self.sample(1, others=bad), error=ValueError)
        self.assertEqual(self.signals, [])

    async def test_a_sample_for_the_wrong_sender_is_refused(self):
        await self.play(self.sample(1, others={("channel", "second"): self.sample(
            1, channel="channel", author="sender")}), error=PermissionError)

    async def test_subscription_baselines_every_sender_before_the_first_check(self):
        closed = asyncio.Event()
        baselines = []

        async def baseline(name, arguments):
            self.assertEqual(name, "inbox_arrival")
            source = (arguments["channel"], arguments["author"])
            baselines.append(source)
            return self.sample(1, channel=source[0], author=source[1],
                               entry={"channel": source[0], "message": f"old {source[1]}"})

        subscription = AsyncMock()
        subscription.tool.side_effect = baseline
        self.current = self.sample(1, others={**self.other("second", 1),
                                              **self.other("third", 1, "other")})
        waiting = asyncio.Event()

        async def updated(pending):
            if not self.signals:
                self.current = self.sample(1, others={**self.other("second", 2),
                                                      **self.other("third", 1, "other")})
                return
            waiting.set()
            await asyncio.Future()

        subscription.wait.side_effect = updated
        worker = asyncio.create_task(self.wake.run(self.host, subscription, closed=closed))
        await asyncio.wait_for(waiting.wait(), 1)
        closed.set()
        await asyncio.wait_for(worker, 1)
        self.assertEqual(baselines, list(self.binding.sources))
        self.assertEqual(len(self.signals), 1)

    async def test_a_held_arrival_is_logged_once_across_busy_retries(self):
        await self.play(self.sample(1), *(self.sample(2, status="active") for _ in range(3)),
                        self.sample(2, time=30))
        # The first sample is the baseline; the busy retries add no log events.
        self.assertEqual(len(self.signals), 1)
        self.assertEqual(self.events, ["arrival", "held", "signal"])

    def test_repeated_or_self_sources_are_refused(self):
        with self.assertRaises(ValueError):
            Binding("t", "airc", "reader", "owner", "channel", "sender",
                    also=(("channel", "sender"),))
        with self.assertRaises(ValueError):
            Binding("t", "airc", "reader", "owner", "channel", "sender",
                    also=(("channel", "reader"),))


class SharedCodexTests(WakeTests):
    """The same controls hold for a thread that a person also drives."""

    def setUp(self):
        super().setUp()
        self.host = SharedCodex(self.rpc, lambda b: b == self.binding and self.allowed)

    def fixed(self):
        return {"threadId": "session",
                "input": [{"type": "text", "text": "Addressed AiRC messages are ready."}]}

    async def test_revocation_during_the_final_status_read_prevents_submission(self):
        idle = self.host.idle
        reads = 0

        async def read_status(binding):
            nonlocal reads
            result = await idle(binding)
            reads += 1
            if reads == 3:
                # Baseline, candidate sample, and the final read before submit.
                self.allowed = False
            return result

        self.host.idle = read_status
        await self.play(self.sample(1), self.sample(2), error=PermissionError)
        self.assertEqual(reads, 3)
        self.assertEqual(self.signals, [])

    async def test_fixed_signal_busy_coalescing_and_cooldown(self):
        await self.play(self.sample(1), self.sample(2, status="active"), self.sample(3),
                        self.sample(3), self.sample(4), self.sample(5, time=30))
        self.assertEqual([p["wait_ms"] for p in self.calls],
                         [10000, 1000, 10000, 10000, 1000, 10000])
        self.assertEqual(self.signals, [self.fixed()] * 2)

    async def test_a_turn_started_before_the_signal_keeps_the_arrival_pending(self):
        await self.play(self.sample(1), self.sample(2, person="active"),
                        self.sample(2, status="active"), self.sample(2), self.sample(2))
        self.assertEqual([p["wait_ms"] for p in self.calls],
                         [10000, 1000, 1000, 10000, 10000])
        self.assertEqual(self.signals, [self.fixed()])


class SubscriptionTests(IsolatedAsyncioTestCase):
    def setUp(self):
        self.output = asyncio.StreamReader()
        self.input = Mock(drain=AsyncMock())
        self.observer = InboxSubscription(Mock(stdout=self.output, stdin=self.input))

    def frame(self, **frame):
        self.output.feed_data(json.dumps(frame).encode() + b"\n")

    def update(self, number=2, uri=URI):
        self.frame(method="notifications/resources/updated",
                   params={"uri": uri, "_meta": {SUBSCRIPTION: number}})

    async def test_burst_during_snapshot_leaves_one_pending_reread(self):
        self.frame(id=1, result={"capabilities": {"resources": {"subscribe": True}}})
        self.frame(method="notifications/subscriptions/acknowledged", params={
            "_meta": {SUBSCRIPTION: 2}, "notifications": {"resourceSubscriptions": [URI]}})
        for _ in range(5):
            self.update()
        self.frame(id=3, result={"contents": [{"uri": URI, "text": '{"revision":"r1"}'}]})
        await self.observer.subscribe()
        await asyncio.wait_for(self.observer.wait(False), 1)
        self.assertEqual(self.observer.updates, 5)
        self.assertFalse(self.observer.pending)
        self.output.feed_eof()
        with self.assertRaises(ConnectionError):
            await self.observer.wait(False)

    async def test_different_subscription_and_stream_end_fail_closed(self):
        self.observer.listener = 2
        self.update(3)
        self.update(uri="airc://someone-else/inbox")
        self.frame(id=2, result={})
        for _ in range(3):
            with self.assertRaises(ConnectionError):
                await self.observer.wait(False)
        self.assertFalse(self.observer.pending)
