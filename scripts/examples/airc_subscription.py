"""A dedicated MCP stdio inbox observer for an operator-owned session.

Use a fresh process per connection. One receiver owns its input and output.
The caller closes the process on exit, including after timeout or cancellation.
"""

import asyncio
import json

URI = "airc://self/inbox"
INLINE = "2026-07-28"
LEGACY = "2025-11-25"
SUBSCRIPTION = "io.modelcontextprotocol/subscriptionId"


class InboxSubscription:
    """Subscribe before sampling and coalesce invalidations during reads."""

    def __init__(self, process, revision=INLINE):
        if revision not in (INLINE, LEGACY):
            raise ValueError("unsupported lifecycle")
        self.process = process
        self.inline = revision == INLINE
        self.pending = False
        self.updates = 0
        self.number = 0
        self.listener = None
        self.ready = asyncio.Event()

    async def _send(self, method, params, *, notify=False):
        frame = {"jsonrpc": "2.0", "method": method, "params": params}
        if not notify:
            self.number += 1
            frame["id"] = self.number
        if self.inline:
            params["_meta"] = {
                "io.modelcontextprotocol/protocolVersion": INLINE,
                "io.modelcontextprotocol/clientInfo": {"name": "airc-wake", "version": "1"},
                "io.modelcontextprotocol/clientCapabilities": {},
            }
        self.process.stdin.write(json.dumps(frame).encode() + b"\n")
        await self.process.stdin.drain()
        return self.number

    async def _read(self):
        line = await self.process.stdout.readline()
        if not line:
            raise ConnectionError("inbox observer disconnected")
        frame = json.loads(line)
        if "error" in frame or ("id" in frame and frame["id"] == self.listener):
            raise ConnectionError("inbox observation ended")
        if frame.get("method") == "notifications/resources/updated":
            params = frame["params"]
            if params["uri"] != URI or (self.inline and
                                        params["_meta"][SUBSCRIPTION] != self.listener):
                raise ConnectionError("unexpected inbox subscription")
            self.pending = True
            self.updates += 1
        return frame

    async def _request(self, method, params):
        number = await self._send(method, params)
        while True:
            frame = await self._read()
            if "id" in frame:
                if frame["id"] != number or "result" not in frame:
                    raise ConnectionError("unexpected MCP reply")
                return frame["result"]

    async def subscribe(self):
        """Use once on a private connection. Never downgrade on failure."""
        if self.number:
            raise RuntimeError("observer already used")
        if self.inline:
            hello = await self._request("server/discover", {})
        else:
            hello = await self._request("initialize", {
                "protocolVersion": LEGACY, "capabilities": {},
                "clientInfo": {"name": "airc-wake", "version": "1"},
            })
            if hello["protocolVersion"] != LEGACY:
                raise ConnectionError("unexpected MCP handshake")
            await self._send("notifications/initialized", {}, notify=True)
        if hello["capabilities"]["resources"].get("subscribe") is not True:
            raise ConnectionError("no resource subscriptions")
        if self.inline:
            self.listener = await self._send("subscriptions/listen", {
                "notifications": {"resourceSubscriptions": [URI]},
            })
            while True:
                frame = await self._read()
                if frame.get("method") == "notifications/subscriptions/acknowledged":
                    params = frame["params"]
                    if (params["_meta"][SUBSCRIPTION] != self.listener
                            or params["notifications"]["resourceSubscriptions"] != [URI]):
                        raise ConnectionError("inbox subscription refused")
                    break
        else:
            await self._request("resources/subscribe", {"uri": URI})
        snapshot = await self._request("resources/read", {"uri": URI})
        content, = snapshot["contents"]
        if content["uri"] != URI or not json.loads(content["text"])["revision"]:
            raise ConnectionError("inbox unavailable")

    async def tool(self, name, arguments):
        """Observe through the same registration as the subscription."""
        result = await self._request("tools/call", {"name": name, "arguments": arguments})
        if result.get("isError") or not isinstance(result.get("structuredContent"), dict):
            raise ConnectionError("inbox tool unavailable")
        return result["structuredContent"]

    async def wait(self, pending):
        """Wait for invalidation, busy-turn completion or observation renewal."""
        self.ready.set()
        try:
            async with asyncio.timeout(1 if pending else 45):
                while not self.pending:
                    await self._read()
        except TimeoutError:
            return
        self.pending = False
