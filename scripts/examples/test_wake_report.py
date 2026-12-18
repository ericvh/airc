"""Controls for the wake-up report and the launcher's session lookup."""

import asyncio
from unittest import IsolatedAsyncioTestCase, TestCase

from airc_shared_wake import candidates
from wake_report import session

ME, PEER = "0001:me", "0001:peer"


def entry(id, author, seconds):
    return {"id": id, "author": author, "timestamp_ms": int(seconds * 1000), "position": 0}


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
        self.assertEqual(row["response_median_s"], 12.0)
        self.assertEqual(row["signalled_tokens"], 700)
        self.assertEqual(row["other_tokens"], 0)
        self.assertEqual(row["empty_wakeups"], 1)

    def test_a_log_without_a_binding_has_no_row(self):
        self.assertIsNone(session(self.events[1:], self.channel.get))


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
