"""Wake an interactive Codex session that a person also drives (Python 3.11+).

Run with the path to a built airc. It starts a disposable AiRC daemon, a Codex
app-server daemon and an interactive `codex` session in tmux, all under one
temporary directory, with a local model fixture. A second client attaches to
the session's thread through the daemon's control socket and runs SharedCodex.
No user configuration, credentials or external model are used.

Checks: a signal starts a turn the session shows; an arrival during a turn the
person started is held until the thread is idle, then signalled once.
"""

import asyncio
import base64
import json
import os
import shutil
import struct
import subprocess
import sys
import tempfile
import time
from contextlib import AsyncExitStack, asynccontextmanager
from pathlib import Path

from airc_wake import Binding, SharedCodex, Wake

HOLD = "HOLD"


class Model:
    """Responses-API fixture. Replies with text; holds a turn whose input has HOLD."""

    def __init__(self):
        self.inputs = []

    async def respond(self, reader, writer):
        try:
            headers = await reader.readuntil(b"\r\n\r\n")
            length = next(int(h.split(b":")[1]) for h in headers.lower().splitlines()
                          if h.startswith(b"content-length:"))
            body = json.loads(await reader.readexactly(length))
            texts = [c.get("text", "") for item in body.get("input", []) if item.get("role") == "user"
                     for c in item.get("content") or [] if isinstance(c, dict)]
            last = texts[-1] if texts else ""
            self.inputs.append(last)
            if HOLD in last:
                await asyncio.sleep(8)
            rid = f"resp_{time.time_ns()}"
            writer.write(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n"
                         b"Connection: close\r\n\r\n")
            item = {"type": "message", "role": "assistant", "id": "msg_" + rid,
                    "content": [{"type": "output_text", "text": "Read: " + last[:40],
                                 "annotations": []}]}
            for kind, data in [("response.created", {"response": {"id": rid, "status": "created"}}),
                               ("response.output_item.done", {"item": item}),
                               ("response.completed", {"response": {"id": rid, "status": "completed"}})]:
                writer.write(f"event: {kind}\ndata: {json.dumps(dict(type=kind, **data))}\n\n".encode())
            await writer.drain()
        finally:
            writer.close()


class Socket:
    """JSON-RPC over the WebSocket that the app-server control socket serves."""

    def __init__(self, reader, writer):
        self.reader, self.writer = reader, writer
        self.number, self.pending = 0, {}
        self.version = None

    @classmethod
    async def connect(cls, path):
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
        assert (await reader.readuntil(b"\r\n\r\n")).startswith(b"HTTP/1.1 101")
        socket = cls(reader, writer)
        socket.task = asyncio.create_task(socket.receive())
        result = await socket.rpc("initialize", {
            "clientInfo": {"name": "airc_shared_check", "title": "AiRC check", "version": "1"},
            "capabilities": {"experimentalApi": True}})
        socket.version = result["userAgent"].split()[0]
        socket.send({"method": "initialized"})
        return socket

    def send(self, frame):
        data, mask = json.dumps(frame).encode(), os.urandom(4)
        size = len(data)
        header = bytes([0x81]) + (bytes([0x80 | size]) if size < 126 else
                                  bytes([0x80 | 126]) + struct.pack(">H", size))
        self.writer.write(header + mask + bytes(b ^ mask[i % 4] for i, b in enumerate(data)))

    async def receive(self):
        message = b""
        while True:
            first, second = await self.reader.readexactly(2)
            size = second & 0x7F
            if size == 126:
                size = struct.unpack(">H", await self.reader.readexactly(2))[0]
            elif size == 127:
                size = struct.unpack(">Q", await self.reader.readexactly(8))[0]
            message += await self.reader.readexactly(size)
            if not first & 0x80 or first & 0x0F not in (0, 1):
                if first & 0x0F not in (0, 1):
                    message = b""
                continue
            frame, message = json.loads(message), b""
            future = self.pending.pop(frame.get("id"), None)
            if future is not None:
                future.set_result(frame)

    async def rpc(self, method, params):
        self.number += 1
        future = asyncio.get_running_loop().create_future()
        self.pending[self.number] = future
        self.send({"id": self.number, "method": method, "params": params})
        frame = await asyncio.wait_for(future, 20)
        if "error" in frame:
            raise RuntimeError(method, frame["error"])
        return frame["result"]


@asynccontextmanager
async def child(*args, **kwargs):
    process = await asyncio.create_subprocess_exec(*args, **kwargs)
    try:
        yield process
    finally:
        if process.returncode is None:
            process.terminate()
            await process.wait()


async def until(check, seconds=20):
    deadline = time.monotonic() + seconds
    while not await check():
        if time.monotonic() > deadline:
            raise TimeoutError(check.__name__)
        await asyncio.sleep(0.2)


async def main(root, binary):
    env = {"PATH": os.environ["PATH"], "HOME": str(root), "CODEX_HOME": str(root),
           "XDG_STATE_HOME": str(root), "TERM": "xterm-256color"}
    airc = [str(binary), "--state-dir", str(root / "state")]
    tmux = ["tmux", "-L", f"airc-check-{os.getpid()}"]

    async def cli(*args):
        process = await asyncio.create_subprocess_exec(
            *airc, "--json", *args, cwd=root, env=env, stdout=asyncio.subprocess.PIPE)
        out, _ = await process.communicate()
        if process.returncode:
            raise RuntimeError(args[0], json.loads(out)["error"]["code"])
        return json.loads(out)["result"]

    def pane():
        return subprocess.run([*tmux, "capture-pane", "-p", "-t", "tui"],
                              capture_output=True, text=True, check=True).stdout

    def type_text(text):
        subprocess.run([*tmux, "send-keys", "-t", "tui", text], check=True)
        time.sleep(0.5)
        subprocess.run([*tmux, "send-keys", "-t", "tui", "Enter"], check=True)

    def codex(*args):
        return subprocess.run(["codex", *args], env=env, cwd=root, capture_output=True,
                              text=True, check=True).stdout

    author = (await cli("init"))["identity"]
    model = Model()
    async with AsyncExitStack() as stack:
        # The app-server daemon leaves helper processes, such as its updater.
        stack.callback(subprocess.run, ["pkill", "-f", str(root)])
        await stack.enter_async_context(
            child(*airc, "daemon", "run", "--loopback", "--no-relay", cwd=root, env=env))
        for _ in range(100):
            try:
                await cli("daemon", "status")
                break
            except RuntimeError:
                await asyncio.sleep(0.05)
        channel = (await cli("channel", "create", "Fixture"))["channel"]
        reader = (await cli("sub", "create", channel))["identity"]
        server = await asyncio.start_server(model.respond, "127.0.0.1", 0)
        await stack.enter_async_context(server)
        port = server.sockets[0].getsockname()[1]
        (root / "config.toml").write_text(f"""
model_provider = "fixture"
model = "gpt-5"
approval_policy = "never"
sandbox_mode = "read-only"
[model_providers.fixture]
name = "Local fixture"
base_url = "http://127.0.0.1:{port}/v1"
wire_api = "responses"
[mcp_servers.airc]
command = {json.dumps(airc[0])}
args = {json.dumps(airc[1:] + ["mcp", "--helper", reader])}
required = true
enabled_tools = ["inbox", "fetch_message", "inbox_arrival", "inbox_wait"]
[features]
shell_tool = false
""")
        started = json.loads(codex("app-server", "daemon", "start").splitlines()[-1])
        stack.callback(codex, "app-server", "daemon", "stop")
        work = root / "work"
        work.mkdir()
        command = " ".join(f"{k}={json.dumps(v)}" for k, v in env.items())
        subprocess.run([*tmux, "new-session", "-d", "-s", "tui", "-x", "160", "-y", "45",
                        f"cd {json.dumps(str(work))} && env -i {command} codex"], check=True)
        stack.callback(subprocess.run, [*tmux, "kill-server"])
        await asyncio.sleep(3)
        type_text("Person opens the session")

        socket = await Socket.connect(started["socketPath"])

        async def person_thread():
            for thread in (await socket.rpc("thread/loaded/list", {}))["data"]:
                read = await socket.rpc("thread/read", {"threadId": thread})
                if read["thread"].get("preview") == "Person opens the session" \
                        and read["thread"]["status"]["type"] == "idle":
                    socket.thread = thread
                    return True
            return False
        await until(person_thread)

        binding = Binding(socket.thread, "airc", reader, author, channel, author)
        host = SharedCodex(socket.rpc, lambda candidate: candidate == binding)
        receiver = asyncio.create_task(Wake(binding).run(host))
        await asyncio.sleep(2)

        async def signalled():
            return model.inputs.count(SharedCodex.SIGNAL) == want
        want = 1
        await cli("message", "send", channel, "first arrival", "--mention", reader)
        await until(signalled)
        await until(lambda: asyncio.sleep(0, SharedCodex.SIGNAL in pane()))
        print("PASS: idle interactive thread woken; the session shows the fixed signal")

        type_text(f"{HOLD} person works")
        await until(lambda: asyncio.sleep(0, model.inputs[-1:] == [f"{HOLD} person works"]))
        await cli("message", "send", channel, "arrival while the person works", "--mention", reader)
        await asyncio.sleep(4)
        assert model.inputs.count(SharedCodex.SIGNAL) == 1, model.inputs
        want = 2
        await until(signalled, 30)
        assert model.inputs.index(f"{HOLD} person works") < len(model.inputs) - 1
        print("PASS: arrival during the person's turn held until idle, then signalled once")
        receiver.cancel()
        socket.task.cancel()
        await asyncio.gather(receiver, socket.task, return_exceptions=True)
        print(f"Codex: {socket.version}")


if __name__ == "__main__":
    if not __debug__:
        sys.exit("Run with Python assertions enabled")
    if len(sys.argv) != 2 or not shutil.which("codex") or not shutil.which("tmux"):
        sys.exit("usage: check_shared_wake.py AIRC   (needs codex and tmux)")
    with tempfile.TemporaryDirectory(prefix="airc-shared-") as directory:
        asyncio.run(asyncio.wait_for(main(Path(directory).resolve(),
                                          Path(sys.argv[1]).resolve(strict=True)), 120))
