"""Opt-in inbox wake for a host session.

Codex and ClaudeStream need a host that exclusively owns turn submission: the
embedding client supplies its authenticated RPC connection, a lock shared by
ALL submissions and a live local policy. SharedCodex attaches to a Codex thread
that a person also drives through the shared app-server daemon, and signals
only while that thread is idle. See docs/mcp.md for both contracts.
"""

import asyncio
import json
import time
from dataclasses import dataclass

#: The fixed text of every signal. It carries no message content.
SIGNAL = "Addressed AiRC messages are ready."
COOLDOWN_SECONDS = 30


@dataclass(frozen=True)
class Binding:
    """One operator-selected thread, MCP registration, reader and senders.

    `channel` and `author` name the first sender; `also` holds further
    (channel, author) pairs that the same receiver watches.
    """

    thread: str
    server: str
    identity: str
    owner: str
    channel: str
    author: str
    also: tuple = ()

    def __post_init__(self):
        fields = (self.thread, self.server, self.identity, self.owner)
        if not all(isinstance(v, str) and v.strip() for v in fields):
            raise ValueError("incomplete AiRC binding")
        sources = self.sources
        if not all(isinstance(pair, tuple) and len(pair) == 2
                   and all(isinstance(v, str) and v.strip() for v in pair) for pair in sources):
            raise ValueError("incomplete AiRC binding")
        if len(set(sources)) != len(sources):
            raise ValueError("repeated AiRC source")
        if any(author == self.identity for _, author in sources):
            raise ValueError("self wake")

    @property
    def sources(self):
        """Every watched (channel, author) pair, the first sender first."""
        return ((self.channel, self.author),) + tuple(self.also)


class Codex:
    """App Server interface. rpc(method, params) returns the decoded result."""

    def __init__(self, rpc, submissions, authorized):
        self.rpc = rpc
        self.submissions = submissions
        self.authorized = authorized

    async def idle(self, binding):
        result = await self.rpc("thread/read", {"threadId": binding.thread,
                                                "includeTurns": False})
        thread = result["thread"]
        status = thread["status"]["type"]
        if thread["id"] != binding.thread or status not in ("idle", "active"):
            raise PermissionError("bound thread unavailable")
        return status == "idle"

    async def tool(self, binding, name, **arguments):
        result = await self.rpc("mcpServer/tool/call", {
            "threadId": binding.thread, "server": binding.server,
            "tool": name, "arguments": arguments,
        })
        if result.get("isError") or not isinstance(result.get("structuredContent"), dict):
            raise ConnectionError("AiRC observation unavailable")
        return result["structuredContent"]

    async def signal(self, binding, check):
        check()
        return await self.rpc("turn/start", {
            "threadId": binding.thread, "input": [],
            "toolOutput": {"name": "airc_inbox", "output": SIGNAL},
        })


class SharedCodex(Codex):
    """A Codex thread on the shared app-server daemon that a person also drives.

    The lock covers only this client's submissions. Other clients can start a
    turn at any time, and App Server applies `turn/start` on an active thread
    to that turn, so the status is read again directly before the signal.
    The signal is a visible fixed user message.
    """

    def __init__(self, rpc, authorized):
        super().__init__(rpc, asyncio.Lock(), authorized)

    async def signal(self, binding, check):
        """Return False when the thread is busy and nothing was submitted."""
        if not await self.idle(binding):
            return False
        check()
        return await self.rpc("turn/start", {
            "threadId": binding.thread,
            "input": [{"type": "text", "text": SIGNAL}],
        })


class ClaudeStream:
    """One private stream-json child. Feed observe() every top-level output.

    The launcher pins the exact same helper registration for the child and
    observer, and owns the child's stdin. No attach, resume or dynamic reload.
    """

    def __init__(self, binding, process, observe_tool, authorized):
        self.binding = binding
        self.process = process
        self.observe_tool = observe_tool
        self.authorized = authorized
        self.submissions = asyncio.Lock()
        self.connected = False
        self.busy = False

    def observe(self, frame):
        if frame.get("session_id") != self.binding.thread:
            self.connected = False
            raise PermissionError("unexpected Claude session")
        if frame["type"] == "system" and frame.get("subtype") == "init":
            self.connected = any(s["name"] == self.binding.server and s["status"] == "connected"
                                 for s in frame["mcp_servers"])
            if not self.connected:
                raise ConnectionError("AiRC registration unavailable")
        elif frame["type"] == "result":
            if not self.busy or frame.get("is_error") is not False:
                self.connected = False
                raise ConnectionError("Claude turn unavailable")
            self.busy = False

    async def idle(self, binding):
        if self.binding != binding or not self.connected or self.process.returncode is not None:
            raise ConnectionError("bound Claude session unavailable")
        return not self.busy

    async def tool(self, binding, name, **arguments):
        await self.idle(binding)
        return await self.observe_tool(name, arguments)

    async def submit(self, text):
        """The launcher uses this for its initial and subsequent user turns."""
        async with self.submissions:
            await self._write(text)

    async def _write(self, text):
        if self.busy or self.process.returncode is not None:
            raise RuntimeError("turn submission unavailable")
        self.busy = True
        frame = {"type": "user", "session_id": self.binding.thread,
                 "message": {"role": "user", "content": text}}
        self.process.stdin.write(json.dumps(frame).encode() + b"\n")
        await self.process.stdin.drain()

    async def signal(self, binding, check):
        if not await self.idle(binding):
            raise RuntimeError("Claude session busy")
        check()
        await self._write(SIGNAL)


class Wake:
    """One receiver per session. Keep this object across reconnects."""

    def __init__(self, binding, log=None):
        """`log(event, **fields)` receives arrival, held and signal events."""
        self.binding = binding
        self.log = log
        self._running = False
        self._closed = None
        self._next_signal = 0.0
        self._last = {}
        # What was last logged, so that retries do not repeat log events.
        self._noted_arrivals = {}
        self._noted_held = None

    def _check(self, host, binding):
        if self._closed is not None and self._closed.is_set():
            raise ConnectionError("AiRC registration closed")
        if self.binding != binding or not host.authorized(binding):
            raise PermissionError("AiRC wake disabled")

    async def run(self, host, subscription=None, *, closed=None):
        """Use one optional subscription until this session or registration ends.

        The launcher sets the one-shot closed event on process exit, replacement
        or disconnect. A new connection needs a new event and a fresh baseline.
        """
        if self._running:
            raise RuntimeError("receiver already running")
        self._running = True
        self._closed = closed
        try:
            binding = self.binding
            self._check(host, binding)
            if closed is None:
                return await self._receive(host, binding, subscription)
            worker = asyncio.create_task(self._receive(host, binding, subscription))
            stopped = asyncio.create_task(closed.wait())
            try:
                await asyncio.wait((worker, stopped), return_when=asyncio.FIRST_COMPLETED)
                if not closed.is_set():
                    await worker
            finally:
                worker.cancel()
                stopped.cancel()
                await asyncio.gather(worker, stopped, return_exceptions=True)
        finally:
            self._closed = None
            self._running = False

    @staticmethod
    def _verify(binding, source, sample):
        channel, author = source
        expected = {"identity": binding.identity, "owner": binding.owner,
                    "channel": channel, "author": author}
        for key, value in expected.items():
            if sample[key] != value:
                raise PermissionError("AiRC binding changed")

        sequence = sample["sequence"]
        if (type(sequence) is not int or sequence < 0
                or not isinstance(sample["epoch"], str) or not sample["epoch"]
                or not isinstance(sample["revision"], str) or not sample["revision"]):
            raise ValueError("invalid AiRC observation")
        entry = sample.get("entry")
        if entry is not None and (entry["channel"] != channel
                                  or not isinstance(entry["message"], str)
                                  or not entry["message"]):
            raise ValueError("invalid AiRC reference")

    def _note(self, event, **fields):
        if self.log is not None:
            self.log(event, **fields)

    def _held(self, pending):
        """Note a held set of arrivals once, not on every retry."""
        messages = [m for _, _, m in pending]
        if messages != self._noted_held:
            self._noted_held = messages
            self._note("held", messages=messages)

    async def _receive(self, host, binding, subscription):
        sources = binding.sources
        # Per source: observation epoch and consumed sequence. The last
        # signalled message per source survives reconnects in self._last.
        state = {source: (None, 0) for source in sources}
        if subscription is not None:
            async with asyncio.timeout(20):
                await subscription.subscribe()
                self._check(host, binding)
                for source in sources:
                    baseline = await subscription.tool("inbox_arrival", {
                        "channel": source[0], "author": source[1],
                    })
                    self._verify(binding, source, baseline)
                    # A callback can arrive while the host is waiting for its
                    # submissions lock. Only the observer's first sample is old.
                    state[source] = (baseline["epoch"], baseline["sequence"])
        while True:
            async with host.submissions, asyncio.timeout(20):
                self._check(host, binding)
                idle = await host.idle(binding)
                pending = []
                for source in sources:
                    self._check(host, binding)
                    sample = await host.tool(binding, "inbox_arrival",
                                             channel=source[0], author=source[1])
                    self._check(host, binding)
                    self._verify(binding, source, sample)
                    revision = sample["revision"]
                    epoch, consumed = state[source]
                    sequence, entry = sample["sequence"], sample.get("entry")
                    if epoch != sample["epoch"] or entry is None:
                        # Backlog belongs to the next active turn, including after
                        # reconnect or observation expiry. Never replay a lost RPC.
                        state[source] = (sample["epoch"], sequence)
                    elif sequence > consumed and entry["message"] == self._last.get(source):
                        state[source] = (epoch, sequence)
                    elif sequence > consumed:
                        pending.append((source, sequence, entry["message"]))
                        if self._noted_arrivals.get(source) != entry["message"]:
                            self._noted_arrivals[source] = entry["message"]
                            self._note("arrival", channel=source[0], author=source[1],
                                       sequence=sequence, message=entry["message"])
                if pending and idle and time.monotonic() >= self._next_signal:
                    before = dict(state), dict(self._last), self._next_signal
                    for source, sequence, message in pending:
                        state[source] = (state[source][0], sequence)
                        self._last[source] = message
                    self._next_signal = time.monotonic() + COOLDOWN_SECONDS
                    result = await host.signal(binding, lambda: self._check(host, binding))
                    if result is False:
                        # Nothing was submitted: keep the arrivals pending.
                        state, self._last, self._next_signal = before
                        self._held(pending)
                    else:
                        turn = result.get("turn", {}).get("id") if isinstance(result, dict) else None
                        self._note("signal", turn=turn, messages=[m for _, _, m in pending])
                        pending = []
                elif pending:
                    self._held(pending)

            # Wait outside the submission lock. Busy turns can finish without
            # another inbox change, so retry pending work on a shorter timeout.
            self._check(host, binding)
            if subscription is not None:
                await subscription.wait(bool(pending))
            else:
                async with asyncio.timeout(20):
                    await host.tool(binding, "inbox_wait", revision=revision,
                                    wait_ms=1000 if pending else 10000)
