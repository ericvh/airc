"""Exercise the opt-in adapter on disposable Codex and Claude sessions (Python 3.11+).

Run with the path to a built airc. The model endpoint is a local SSE fixture.
No user configuration, credentials, existing session or external model needed.
"""

import asyncio
import json
import os
import shutil
import subprocess
import sys
import tempfile
import uuid
from contextlib import AsyncExitStack, asynccontextmanager
from copy import copy
from dataclasses import replace
from pathlib import Path

from airc_wake import Binding, ClaudeStream, Codex, Wake


def trace(path, command):
    """Relay only fixture stdin. Record method, tool name and requested revision."""
    with subprocess.Popen(command, stdin=subprocess.PIPE) as server, open(path, "a") as log:
        for line in sys.stdin.buffer:
            request = json.loads(line)
            params = request.get("params") or {}
            revision = params.get("_meta", {}).get("io.modelcontextprotocol/protocolVersion",
                                                   params.get("protocolVersion", ""))
            print(request.get("method"), params.get("name", ""), revision, file=log, flush=True)
            server.stdin.write(line)
            server.stdin.flush()


@asynccontextmanager
async def child(*args, **kwargs):
    process = await asyncio.create_subprocess_exec(*args, **kwargs)
    try:
        yield process
    finally:
        if process.returncode is None:
            process.terminate()
            try:
                await asyncio.wait_for(process.wait(), 5)
            except TimeoutError:
                process.kill()
                await process.wait()


class Fixture:
    def __init__(self):
        self.started = asyncio.Event()
        self.release = asyncio.Event()
        self.requests = 0
        self.inputs = []

    @asynccontextmanager
    async def listen(self):
        async with await asyncio.start_server(self.respond, "127.0.0.1", 0) as server:
            try:
                yield server.sockets[0].getsockname()[1]
            finally:
                # Release any in-flight response before waiting for server
                # shutdown, even when a negative control fails.
                self.release.set()

    async def respond(self, reader, writer):
        try:
            headers = await reader.readuntil(b"\r\n\r\n")
            length = next(int(h.split(b":")[1]) for h in headers.lower().splitlines()
                          if h.startswith(b"content-length:"))
            body = json.loads(await reader.readexactly(length))
            claude = "messages" in body
            self.inputs.append(json.dumps(body["messages" if claude else "input"]))
            self.requests += 1
            self.started.set()
            await self.release.wait()
            writer.write(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n"
                         b"Connection: close\r\n\r\n")
            if claude:
                self.claude_response(writer)
                await writer.drain()
                return
            for status in ("created", "completed"):
                if status == "completed" and self.requests in (2, 3):
                    tool, args = ("inbox", {}) if self.requests == 2 else (
                        "fetch_message", {"channel": self.channel, "message": self.latest})
                    item = {"type": "function_call", "namespace": "mcp__airc", "name": tool,
                            "call_id": f"call_{self.requests}", "arguments": json.dumps(args)}
                    event = {"type": "response.output_item.done", "item": item}
                    writer.write(f"event: response.output_item.done\ndata: {json.dumps(event)}\n\n".encode())
                event = {"type": "response." + status,
                         "response": {"id": f"resp_{self.requests}", "status": status}}
                writer.write(f"event: response.{status}\ndata: {json.dumps(event)}\n\n".encode())
            await writer.drain()
        finally:
            writer.close()

    def claude_response(self, writer):
        def emit(kind, **params):
            data = json.dumps(dict(type=kind, **params))
            writer.write(f"event: {kind}\ndata: {data}\n\n".encode())
        usage = {"input_tokens": 5, "output_tokens": 1}
        emit("message_start", message={"id": f"msg_{self.requests}", "type": "message",
             "role": "assistant", "content": [], "model": "claude-sonnet-4-6", "usage": usage})
        if self.requests in (2, 3):
            tool, args = ("inbox", {}) if self.requests == 2 else (
                "fetch_message", {"channel": self.channel, "message": self.latest})
            emit("content_block_start", index=0, content_block={
                "type": "tool_use", "id": f"toolu_{self.requests}",
                "name": "mcp__airc__" + tool, "input": {}})
            emit("content_block_delta", index=0, delta={
                "type": "input_json_delta", "partial_json": json.dumps(args)})
            reason = "tool_use"
        else:
            emit("content_block_start", index=0, content_block={"type": "text", "text": ""})
            emit("content_block_delta", index=0, delta={"type": "text_delta", "text": "Done"})
            reason = "end_turn"
        emit("content_block_stop", index=0)
        emit("message_delta", delta={"stop_reason": reason, "stop_sequence": None}, usage=usage)
        emit("message_stop")


class Client:
    """One in-flight RPC for this fixture. Observe actual turn completions."""

    def __init__(self, process):
        self.process = process
        self.number = 0
        self.completed = []
        self.signals = []
        self.waits = asyncio.Queue()

    async def read(self):
        line = await self.process.stdout.readline()
        if not line:
            raise ConnectionError("App Server stopped")
        frame = json.loads(line)
        if frame.get("method") == "turn/completed":
            params = frame["params"]
            assert params["turn"]["status"] == "completed", params["turn"]["status"]
            self.completed.append((params["threadId"], params["turn"]["id"]))
        return frame

    async def rpc(self, method, params):
        self.number += 1
        frame = {"id": self.number, "method": method, "params": params}
        self.process.stdin.write(json.dumps(frame).encode() + b"\n")
        if method == "mcpServer/tool/call" and params["tool"] == "inbox_wait":
            self.waits.put_nowait(params["arguments"]["wait_ms"])
        while True:
            answer = await self.read()
            if answer.get("id") == self.number:
                if "error" in answer:
                    raise RuntimeError(method, answer["error"])
                result = answer["result"]
                if method == "turn/start" and "toolOutput" in params:
                    self.signals.append((params["threadId"], result["turn"]["id"]))
                return result


async def burst(tasks, host, binding, fixture, waits, send, restart):
    # Even local policy authorizing an incorrect owner cannot override the
    # reader and owner actually returned by the bound MCP registration.
    wrong = replace(binding, owner=binding.identity)
    misconfigured = copy(host)
    if isinstance(host, ClaudeStream):
        misconfigured.binding = wrong
    misconfigured.authorized = lambda candidate: candidate == wrong
    try:
        await Wake(wrong).run(misconfigured)
    except PermissionError as error:
        assert str(error) == "AiRC binding changed"
    else:
        raise AssertionError("wrong owner accepted")

    await send("backlog")
    wake = Wake(binding)

    async def until_disconnect():
        try:
            await wake.run(host)
        except ConnectionError:
            return
        raise AssertionError("expected observer disconnect")

    first = tasks.create_task(until_disconnect())
    assert await waits.get() == 10000
    await restart(first)
    await send("while disconnected")
    receiver = tasks.create_task(wake.run(host))
    assert await waits.get() == 10000
    await send("first arrival")
    assert await waits.get() == 1000
    fixture.channel = binding.channel
    fixture.latest = await send("second arrival")
    assert await waits.get() == 1000
    return receiver


async def exercise(client, fixture, reader, author, channel, send, restart):
    await client.rpc("initialize", {
        "clientInfo": {"name": "airc_test", "title": "AiRC fixture", "version": "1"},
        "capabilities": {"experimentalApi": True},
    })
    client.process.stdin.write(b'{"method":"initialized"}\n')
    thread = (await client.rpc("thread/start", {}))["thread"]["id"]
    binding = Binding(thread, "airc", reader, author, channel, author)
    host = Codex(client.rpc, asyncio.Lock(), lambda candidate: candidate == binding)
    async with host.submissions:
        result = await client.rpc("turn/start", {
            "threadId": thread, "input": [{"type": "text", "text": "Fixture turn"}],
        })
    first = (thread, result["turn"]["id"])
    await fixture.started.wait()
    assert not await host.idle(binding)
    async with asyncio.TaskGroup() as tasks:
        receiver = await burst(tasks, host, binding, fixture, client.waits, send, restart)
        assert not client.signals
        fixture.release.set()
        while await client.waits.get() != 10000:
            pass
        assert len(client.signals) == 1
        second, = client.signals
        assert second != first and second[0] == thread
        while second not in client.completed:
            await asyncio.sleep(0.05)
        assert client.completed == [first, second]
        receiver.cancel()
    verify(fixture)


def verify(fixture):
    assert fixture.requests == 4, fixture.requests
    assert "Addressed AiRC messages are ready." in fixture.inputs[1]
    assert "second arrival" not in fixture.inputs[1]
    assert fixture.latest in fixture.inputs[2], fixture.inputs[2][-500:]
    assert "second arrival" in fixture.inputs[3], fixture.inputs[3][-500:]
    print("PASS: wrong owner refused, disconnected, reconnected, busy turn, coalesced arrivals, one wake, inbox + fetch on the bound thread")


async def claude_session(root, env, airc, traced, port, fixture, reader, author, channel, send, restart):
    binding = Binding(str(uuid.uuid4()), "airc", reader, author, channel, author)
    registration = {"command": traced[0], "args": traced[1:] + ["mcp", "--helper", reader]}
    config = json.dumps({"mcpServers": {"airc": registration}})
    command = [shutil.which("claude"), "--bare", "--print", "--verbose",
               "--input-format", "stream-json", "--output-format", "stream-json",
               "--session-id", binding.thread, "--no-session-persistence",
               "--tools", "", "--strict-mcp-config", "--mcp-config", config,
               "--permission-mode", "dontAsk", "--allowedTools",
               "mcp__airc__inbox", "mcp__airc__fetch_message"]
    local = dict(env, ANTHROPIC_BASE_URL=f"http://127.0.0.1:{port}",
                 ANTHROPIC_API_KEY="local-fixture", CLAUDE_CONFIG_DIR=str(root),
                 CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC="1")
    opts = dict(cwd=root, limit=2**24, stdin=asyncio.subprocess.PIPE, stdout=asyncio.subprocess.PIPE)
    async with (child(*airc, "mcp", "--helper", reader, env=env, **opts) as mcp,
                child(*command, env=local, **opts) as app):
        number = 0
        waits = asyncio.Queue()

        async def request(method, params):
            nonlocal number
            number += 1
            frame = {"jsonrpc": "2.0", "id": number, "method": method, "params": params}
            mcp.stdin.write(json.dumps(frame).encode() + b"\n")
            result = json.loads(await mcp.stdout.readline())
            assert result["id"] == number
            return result["result"]

        await request("initialize", {"protocolVersion": "2025-11-25", "capabilities": {},
                                     "clientInfo": {"name": "fixture", "version": "1"}})
        mcp.stdin.write(b'{"jsonrpc":"2.0","method":"notifications/initialized"}\n')

        async def tool(name, args):
            if name == "inbox_wait":
                waits.put_nowait(args["wait_ms"])
            result = await request("tools/call", {"name": name, "arguments": args})
            if result["isError"]:
                raise ConnectionError("MCP tool unavailable")
            return result["structuredContent"]

        host = ClaudeStream(binding, app, tool, lambda candidate: candidate == binding)
        ready = asyncio.Event()
        finished = asyncio.Event()
        completed = []

        async def consume():
            while line := await app.stdout.readline():
                frame = json.loads(line)
                host.observe(frame)
                if host.connected:
                    ready.set()
                if frame["type"] == "result":
                    completed.append(frame["session_id"])
                    if len(completed) == 2:
                        finished.set()
            raise ConnectionError("Claude child exited")

        async with asyncio.TaskGroup() as tasks:
            consumer = tasks.create_task(consume())
            await host.submit("Fixture turn")
            await ready.wait()
            await fixture.started.wait()
            receiver = await burst(tasks, host, binding, fixture, waits, send, restart)
            assert not completed
            fixture.release.set()
            await finished.wait()
            assert completed == [binding.thread, binding.thread]
            receiver.cancel()
            consumer.cancel()
        verify(fixture)


async def main(root, binary, host):
    env = {"PATH": os.environ["PATH"], "HOME": str(root), "CODEX_HOME": str(root),
           "XDG_STATE_HOME": str(root), "APPDATA": str(root)}
    airc = [str(binary), "--state-dir", str(root / "state")]

    async def cli(*args):
        process = await asyncio.create_subprocess_exec(
            *airc, "--json", *args, cwd=root, env=env, stdout=asyncio.subprocess.PIPE)
        out, _ = await process.communicate()
        if process.returncode:
            raise RuntimeError(args[0], json.loads(out)["error"]["code"])
        return json.loads(out)["result"]

    author = (await cli("init"))["identity"]
    async with AsyncExitStack() as children:
        async def start():
            process = await children.enter_async_context(
                child(*airc, "daemon", "run", "--loopback", "--no-relay", cwd=root, env=env))
            for _ in range(100):
                try:
                    await cli("daemon", "status")
                    return process
                except RuntimeError:
                    await asyncio.sleep(0.05)
            raise TimeoutError("daemon startup")

        daemon = await start()

        async def restart(receiver):
            await cli("daemon", "stop")
            assert await daemon.wait() == 0
            await receiver
            await start()

        channel = (await cli("channel", "create", "Fixture"))["channel"]
        reader = (await cli("sub", "create", channel))["identity"]

        async def send(body):
            return (await cli("message", "send", channel, body, "--mention", reader))["id"]

        fixture = Fixture()
        # The observer uses the direct registration. Only trace the host.
        traced = [sys.executable, "-B", str(Path(__file__).resolve()), "--trace",
                  str(root / "methods"), *airc]
        async with fixture.listen() as port:
            if host == "claude":
                await asyncio.wait_for(claude_session(root, env, airc, traced, port, fixture,
                                                       reader, author, channel, send, restart), 45)
                return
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
command = {json.dumps(traced[0])}
args = {json.dumps(traced[1:] + ["mcp", "--helper", reader])}
required = true
enabled_tools = ["inbox", "fetch_message", "inbox_arrival", "inbox_wait"]
[features]
shell_tool = false
""")
            async with child(shutil.which("codex"), "app-server", "--listen", "stdio://",
                             cwd=root, env=env, limit=2**24, stdin=asyncio.subprocess.PIPE,
                             stdout=asyncio.subprocess.PIPE) as app:
                await asyncio.wait_for(exercise(Client(app), fixture, reader, author, channel, send, restart), 45)


if __name__ == "__main__":
    if sys.argv[1:2] == ["--trace"]:
        trace(sys.argv[2], sys.argv[3:])
        sys.exit(0)
    if not __debug__:
        sys.exit("Run with Python assertions enabled")
    if len(sys.argv) != 3 or sys.argv[2] not in ("claude", "codex"):
        sys.exit("usage: check_host_wake.py AIRC codex|claude")
    with tempfile.TemporaryDirectory(prefix="airc-wake-") as directory:
        root = Path(directory).resolve()
        asyncio.run(main(root, Path(sys.argv[1]).resolve(strict=True), sys.argv[2]))
        methods = (root / "methods").read_text().splitlines()
        assert any(line.startswith("tools/call fetch_message ") for line in methods)
        print(*sorted(set(methods)), sep="\n")
