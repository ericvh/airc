"""Controls for the wake-up report and the launcher's session lookup."""

import asyncio
from types import SimpleNamespace
from unittest import IsolatedAsyncioTestCase, TestCase
from unittest.mock import AsyncMock, patch

from airc_shared_wake import candidates, run
from wake_report import combine, session

ME, PEER = "0001:me", "0001:peer"


def entry(id, author, seconds, **fields):
    return {"id": id, "author": author, "timestamp_ms": int(seconds * 1000), "position": 0,
            **fields}


class ReportTests(TestCase):
    def setUp(self):
        self.channel = {"ch:a": [entry("m1", PEER, 100), entry("r1", ME, 112),
                                 entry("m2", PEER, 200), entry("m3", PEER, 300)]}
        self.events = [
            {"t": 90, "event": "bind", "thread": "th", "identity": ME, "codex": "codex-tui/1",
             "sources": [["ch:a", PEER]]},
            {"t": 95, "event": "turn/started", "turn": "person"},
            {"t": 96, "event": "tokens", "thread": "th", "turn": "person", "total": 1000},
            {"t": 97, "event": "turn/completed", "turn": "person"},
            {"t": 101, "event": "arrival", "message": "m1"},
            {"t": 101, "event": "signal", "turn": "s1", "messages": ["m1"]},
            {"t": 102, "event": "turn/started", "turn": "s1"},
            {"t": 110, "event": "tokens", "thread": "th", "turn": "s1", "total": 1600},
            {"t": 113, "event": "turn/completed", "turn": "s1"},
            {"t": 201, "event": "arrival", "message": "m2"},
            {"t": 201, "event": "held", "messages": ["m2"]},
            {"t": 205, "event": "arrival", "message": "m2"},
            {"t": 205, "event": "signal", "turn": "s2", "messages": ["m2"]},
            {"t": 205, "event": "turn/started", "turn": "s2"},
            {"t": 206, "event": "tokens", "thread": "th", "turn": "s2", "total": 1700},
            {"t": 207, "event": "turn/completed", "turn": "s2"},
            {"t": 301, "event": "arrival", "message": "m3"},
        ]

    def test_metrics(self):
        row = session(self.events, self.channel.get)
        self.assertEqual(row["arrivals"], 3)
        self.assertEqual(row["signals"], 2)
        self.assertEqual(row["held"], 1)
        self.assertEqual(row["person_turns"], 1)
        self.assertEqual((row["responses"], row["unanswered"]), (1, 2))
        self.assertEqual(row["unavailable_history"], 0)
        self.assertEqual(row["unavailable_history_list"], [])
        self.assertEqual(row["responses"] + row["unanswered"] + row["unavailable_history"],
                         row["arrivals"])
        self.assertEqual(row["response_median_s"], 11.0)
        self.assertEqual(row["sent_to_response_median_s"], 12.0)
        self.assertEqual((row["signalled_tokens"], row["signalled_tokens_missing"]), (700, 0))
        # The person's turn holds the first update after binding: no baseline.
        self.assertEqual((row["other_tokens"], row["other_tokens_missing"]), (0, 1))
        self.assertEqual(row["empty_wakeups"], 1)

    def test_a_log_without_a_binding_has_no_row(self):
        self.assertIsNone(session(self.events[1:], self.channel.get))

    def test_an_arrival_missing_from_history_is_unavailable(self):
        events = [self.events[0], {"t": 101, "event": "arrival", "message": "missing"}]
        row = session(events, lambda channel: [])
        self.assertEqual(row["arrivals"], 1)
        self.assertEqual((row["responses"], row["unanswered"]), (0, 0))
        self.assertEqual(row["unavailable_history"], 1)
        self.assertEqual(row["unavailable_history_list"], ["missing"])
        self.assertEqual(row["response_list"], [])
        self.assertIsNone(row["response_median_s"])
        self.assertIsNone(row["response_max_s"])
        self.assertIsNone(row["sent_to_response_median_s"])
        self.assertIsNone(row["sent_to_response_max_s"])

    def test_mixed_arrivals_account_for_every_logged_arrival(self):
        channel = {"ch:a": [entry("m1", PEER, 100), entry("r1", ME, 112),
                            entry("m2", PEER, 200)]}
        events = [self.events[0],
                  {"t": 101, "event": "arrival", "message": "m1"},
                  {"t": 201, "event": "arrival", "message": "m2"},
                  {"t": 301, "event": "arrival", "message": "gone"}]
        row = session(events, channel.get)
        self.assertEqual(row["arrivals"], 3)
        self.assertEqual((row["responses"], row["unanswered"], row["unavailable_history"]),
                         (1, 1, 1))
        self.assertEqual(row["responses"] + row["unanswered"] + row["unavailable_history"],
                         row["arrivals"])
        self.assertEqual(row["unavailable_history_list"], ["gone"])
        self.assertEqual(row["response_list"],
                         [{"message": "m1", "reply": "r1", "s": 11.0}])
        self.assertEqual(row["response_median_s"], 11.0)
        self.assertEqual(row["sent_to_response_median_s"], 12.0)

    def test_response_starts_at_the_receivers_observation(self):
        channel = {"ch:a": [entry("m1", PEER, 100), entry("r0", ME, 105), entry("r1", ME, 111)]}
        events = [self.events[0], {"t": 110, "event": "arrival", "message": "m1"}]
        row = session(events, channel.get)
        self.assertEqual((row["responses"], row["response_median_s"]), (1, 1.0))
        # The same reply, from the sender's timestamp: it skips the write at 105 s.
        self.assertEqual(row["sent_to_response_median_s"], 11.0)

    def test_round_trip_is_the_reply_arrival_on_this_clock(self):
        # This identity asks the peer at 100 s; the reply, stamped 140 s by the
        # peer's clock, arrived here at 112 s. A reply without a recorded
        # arrival is unavailable, not zero.
        channel = {"ch:a": [entry("q1", ME, 100, mentions=[PEER]),
                            entry("a1", PEER, 140, arrived_ms=112_000),
                            entry("q2", ME, 200, mentions=[PEER]), entry("a2", PEER, 205)]}
        row = session([self.events[0]], channel.get)
        self.assertEqual((row["round_trips"], row["round_trips_unavailable"]), (1, 1))
        self.assertEqual(row["round_trip_median_s"], 12.0)
        self.assertEqual(row["round_trip_list"], [{"message": "q1", "reply": "a1", "s": 12.0}])

    def test_combined_reports_subtract_the_receivers_response(self):
        sender = {"response_list": [],
                  "round_trip_list": [{"message": "q1", "reply": "a1", "s": 12.0},
                                      {"message": "q2", "reply": "a2", "s": 9.0}]}
        receiver = {"response_list": [{"message": "q1", "reply": "a1", "s": 10.5},
                                      {"message": "q2", "reply": "other", "s": 1.0}],
                    "round_trip_list": []}
        self.assertEqual(combine([sender, receiver]),
                         {"deliveries": 1, "round_trips_unmatched": 1,
                          "delivery_median_s": 1.5, "delivery_max_s": 1.5})

    def tokens(self, *updates):
        """A bound log with one signalled turn per `(turn, total)` update, or a raw event."""
        events = [self.events[0]]
        for update in updates:
            if isinstance(update, dict):
                events.append(update)
                continue
            turn, total = update
            if not any(e.get("turn") == turn for e in events):
                events += [{"t": 0, "event": "signal", "turn": turn},
                           {"t": 0, "event": "turn/started", "turn": turn}]
            events.append({"t": 0, "event": "tokens", "thread": "th", "turn": turn, "total": total})
        return session(events, {"ch:a": []}.get)

    def test_a_single_update_without_baseline_is_missing_not_zero(self):
        row = self.tokens(("s1", 500))
        self.assertEqual((row["signalled_tokens"], row["signalled_tokens_missing"]), (0, 1))

    def test_a_reconnect_starts_a_new_baseline(self):
        rebind = dict(self.events[0], t=1)
        row = self.tokens(("s1", 100), ("s2", 300), {"t": 1, "event": "disconnected", "thread": "th"},
                          rebind, ("s3", 900), ("s4", 1000))
        # s1 and s3 have no baseline; s2 and s4 rise by 200 and 100.
        self.assertEqual((row["signalled_tokens"], row["signalled_tokens_missing"]), (300, 2))

    def test_a_falling_total_is_missing_not_negative(self):
        row = self.tokens(("s1", 100), ("s2", 300), ("s3", 50), ("s4", 80))
        self.assertEqual((row["signalled_tokens"], row["signalled_tokens_missing"]), (230, 2))

    def test_a_started_turn_without_updates_is_missing(self):
        row = self.tokens(("s1", 100), {"t": 0, "event": "turn/started", "turn": "person"})
        self.assertEqual((row["other_tokens"], row["other_tokens_missing"]), (0, 1))

    def test_missing_person_turn_invalidates_the_next_signal_delta(self):
        row = self.tokens(("a", 100), {"event": "turn/started", "turn": "person", "t": 0},
                          {"event": "turn/completed", "thread": "th", "turn": "person", "t": 1},
                          ("b", 700), ("c", 750))
        self.assertEqual((row["signalled_tokens"], row["signalled_tokens_missing"]), (50, 2))
        self.assertEqual((row["tokens"], row["tokens_missing"]), (50, 3))
        self.assertEqual(row["mode"], "wake")

    def test_newer_log_is_rejected_before_reading_history(self):
        with self.assertRaisesRegex(ValueError, "newer"):
            session([dict(self.events[0], version=999)], self.fail)

    def test_mixed_modes_need_separate_logs(self):
        with self.assertRaises(ValueError):
            session([self.events[0], dict(self.events[0], mode="observe")], self.fail)


class ObserverTests(IsolatedAsyncioTestCase):
    async def test_passive_capture_and_report_need_only_codex(self):
        events = []
        socket = SimpleNamespace(version="fixture", closed=asyncio.Event(), close=AsyncMock())

        def log(event, **fields):
            events.append(dict(event=event, t=len(events), **fields))

        async def connect(path, notify):
            async def rpc(method, params):
                self.assertEqual(params["threadId"], "th")
                if method == "thread/read":
                    return {"thread": {"status": {"type": "idle"}}}
                self.assertEqual(method, "thread/resume")
                asyncio.get_running_loop().call_soon(publish)

            def publish():
                for turn, total in [("warmup", 100), ("listen", 125)]:
                    params = {"threadId": "th", "turn": {"id": turn}}
                    notify("turn/started", params)
                    notify("thread/tokenUsage/updated", {
                        "threadId": "th", "turnId": turn,
                        "tokenUsage": {"total": {"totalTokens": total, "outputTokens": 5}}})
                    notify("turn/completed", params)
                notify("thread/closed", {"threadId": "th"})

            socket.rpc = rpc
            return socket

        args = SimpleNamespace(log=None, observe_only=True, socket="fixture", thread="th")
        with (patch("airc_shared_wake.Socket.connect", connect),
              patch("airc_shared_wake.Log", return_value=log),
              patch("airc_shared_wake.resolve", side_effect=self.fail),
              patch("airc_shared_wake.Wake", side_effect=self.fail),
              patch("airc_shared_wake.asyncio.sleep", side_effect=asyncio.CancelledError)):
            with self.assertRaises(asyncio.CancelledError):
                await asyncio.wait_for(run(args), 1)
        socket.close.assert_awaited_once()
        row = session(events, self.fail)
        self.assertEqual(row["mode"], "observe")
        self.assertEqual((row["turns"], row["tokens"], row["tokens_missing"]), (2, 25, 1))
        self.assertNotIn("signals", row)
        self.assertNotIn("person_turns", row)


class LookupTests(IsolatedAsyncioTestCase):
    async def test_only_top_level_live_threads_in_the_directory(self):
        threads = {
            "session": {"environments": [{"cwd": "/work"}], "status": {"type": "idle"}},
            "child": {"environments": [{"cwd": "/work"}], "status": {"type": "active"},
                      "source": {"subAgent": {"thread_spawn": {}}}},
            "elsewhere": {"environments": [{"cwd": "/other"}], "status": {"type": "idle"}},
            "closed": {"environments": [{"cwd": "/work"}], "status": {"type": "notLoaded"}},
            "empty": {"environments": [{"cwd": "/work"}], "status": {"type": "idle"}},
        }

        class Socket:
            async def rpc(self, method, params):
                if method == "thread/loaded/list":
                    return {"data": list(threads)}
                thread = params["threadId"]
                return {"thread": {"preview": None if thread == "empty" else thread,
                                   **threads[thread]}}

        self.assertEqual(await candidates(Socket(), "/work"), [("session", "session")])
