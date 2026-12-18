"""JSON-RPC client for the Codex app-server daemon's control socket (Python 3.11+).

The daemon serves the App Server protocol as a WebSocket on a Unix socket.
`codex app-server daemon start` or `version` prints its `socketPath`.
"""

import asyncio
import base64
import json
import os
import struct
import subprocess
from pathlib import Path


def daemon_socket(env=None):
    """Start the daemon if needed and return its control socket path."""
    result = subprocess.run(["codex", "app-server", "daemon", "start"], env=env,
                            capture_output=True, text=True, check=True)
    return json.loads(result.stdout.splitlines()[-1])["socketPath"]


class Socket:
    """One connection. `notify(method, params)` receives server notifications."""

    def __init__(self, reader, writer, notify):
        self.reader, self.writer, self.notify = reader, writer, notify
        self.number, self.pending = 0, {}
        self.version = None
        self.closed = asyncio.Event()

    @classmethod
    async def connect(cls, path, notify=None, name="airc_wake"):
        # A temporary directory can exceed the AF_UNIX path limit; connect relatively.
        here = os.getcwd()
        os.chdir(Path(path).parent)
        try:
            reader, writer = await asyncio.open_unix_connection(Path(path).name, limit=2**24)
        finally:
            os.chdir(here)
        key = base64.b64encode(os.urandom(16)).decode()
        writer.write(f"GET / HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\n"
                     f"Connection: Upgrade\r\nSec-WebSocket-Key: {key}\r\n"
                     f"Sec-WebSocket-Version: 13\r\n\r\n".encode())
        if not (await reader.readuntil(b"\r\n\r\n")).startswith(b"HTTP/1.1 101"):
            raise ConnectionError("app-server refused the WebSocket")
        socket = cls(reader, writer, notify)
        socket.task = asyncio.create_task(socket.receive())
        result = await socket.rpc("initialize", {
            "clientInfo": {"name": name, "title": "AiRC wake-up", "version": "1"},
            "capabilities": {"experimentalApi": True}})
        socket.version = result["userAgent"].split()[0]
        socket.send({"method": "initialized"})
        return socket

    def send(self, frame):
        data, mask = json.dumps(frame).encode(), os.urandom(4)
        size = len(data)
        if size < 126:
            header = bytes([0x81, 0x80 | size])
        elif size < 65536:
            header = bytes([0x81, 0x80 | 126]) + struct.pack(">H", size)
        else:
            header = bytes([0x81, 0x80 | 127]) + struct.pack(">Q", size)
        self.writer.write(header + mask + bytes(b ^ mask[i % 4] for i, b in enumerate(data)))

    async def receive(self):
        message = b""
        try:
            while True:
                first, second = await self.reader.readexactly(2)
                size = second & 0x7F
                if size == 126:
                    size = struct.unpack(">H", await self.reader.readexactly(2))[0]
                elif size == 127:
                    size = struct.unpack(">Q", await self.reader.readexactly(8))[0]
                data = await self.reader.readexactly(size)
                opcode = first & 0x0F
                if opcode == 8:
                    return
                if opcode not in (0, 1):
                    continue
                message += data
                if not first & 0x80:
                    continue
                frame, message = json.loads(message), b""
                future = self.pending.pop(frame.get("id"), None)
                if future is not None:
                    future.set_result(frame)
                elif "method" in frame and self.notify is not None:
                    self.notify(frame["method"], frame.get("params") or {})
        except (asyncio.IncompleteReadError, ConnectionError):
            return
        finally:
            self.closed.set()
            for future in self.pending.values():
                if not future.done():
                    future.set_exception(ConnectionError("app-server connection closed"))

    async def rpc(self, method, params):
        if self.closed.is_set():
            raise ConnectionError("app-server connection closed")
        self.number += 1
        future = asyncio.get_running_loop().create_future()
        self.pending[self.number] = future
        self.send({"id": self.number, "method": method, "params": params})
        frame = await asyncio.wait_for(future, 20)
        if "error" in frame:
            raise RuntimeError(method, frame["error"])
        return frame["result"]

    async def close(self):
        self.task.cancel()
        self.writer.close()
        await asyncio.gather(self.task, return_exceptions=True)
