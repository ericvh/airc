"""Deterministic controls for the serialized host adapter."""

import asyncio
from dataclasses import replace
from unittest import IsolatedAsyncioTestCase
from unittest.mock import AsyncMock, Mock, patch

from airc_wake import Binding, ClaudeStream, Codex, Wake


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
        self.assertEqual(params["arguments"], {"channel": "channel", "author": "sender"})
        self.allowed = self.current.pop("allowed", True)
        if self.current.pop("error", False):
            return {"isError": True, "structuredContent": {}}
        return {"structuredContent": self.current}

    def sample(self, seq, **extras):
        value = {"epoch": "epoch", "revision": f"r{seq}", "sequence": seq,
                 "channel": "channel", "identity": "reader", "owner": "owner",
                 "author": "sender", "entry": {"channel": "channel",
                                              "message": f"peer data {seq}"}}
        return {**value, **extras}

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
            await stream.signal(self.binding)
        with self.assertRaises(PermissionError):
            stream.observe({"type": "result", "session_id": "other", "is_error": False})
        with self.assertRaises(ConnectionError):
            await stream.signal(self.binding)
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
