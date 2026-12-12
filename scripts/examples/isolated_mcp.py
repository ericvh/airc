"""Test fixture for a single macOS model host with an external AiRC launcher."""

import asyncio
import json
import os
import sys
from contextlib import asynccontextmanager
from pathlib import Path

from check_host_wake import child


# A targeted access check for the test, not a general purpose sandbox.
PROFILE = """
(version 1)
(allow default)
(deny process-exec (literal (param "AIRC")))
(deny file-read* file-write* (subpath (param "STATE")) (literal (param "AIRC")))
(deny network-outbound (remote unix-socket (subpath (param "STATE"))))
"""

PROBE = """
import os, socket, subprocess, sys
state, binary, policy = sys.argv[1:]
def blocked(operation):
    try:
        operation()
    except PermissionError:
        return
    raise AssertionError("unexpected access in model host")
if policy == "strict":
    blocked(lambda: subprocess.run(["/bin/sh", "-c", "true"]))
blocked(lambda: subprocess.run([binary, "--version"]))
blocked(lambda: open(binary, "rb"))
blocked(lambda: os.listdir(state))
blocked(lambda: open(os.path.join(state, "boundary-test"), "rb"))
with socket.socket(socket.AF_UNIX) as sock:
    blocked(lambda: sock.connect(os.path.join(state, "daemon.sock")))
"""


def sandbox(host, binary, states, *, host_login=False, router=None):
    profile = PROFILE
    if not host_login:
        profile += """
(deny process-exec)
(allow process-exec (literal (param "HOST")) (literal "/usr/bin/nc"))
"""
    params = []
    if router is not None:
        profile += '\n(allow process-exec (literal (param "ROUTER")))'
        params = ["-D", f"ROUTER={router}"]
    return ["/usr/bin/sandbox-exec", *params, "-D", f"HOST={Path(host).resolve()}",
            "-D", f"AIRC={binary}", "-D", f"STATE={states}", "-p", profile]


async def check_boundary(binary, states, state, **runtime):
    assert binary.is_file() and (state / "daemon.sock").is_socket()
    (state / "boundary-test").write_text("fixture")
    python = Path(sys.base_prefix) / "Resources/Python.app/Contents/MacOS/Python"
    if not python.is_file():
        python = Path(sys.executable)
    probe = await asyncio.create_subprocess_exec(
        *sandbox(python, binary, states, **runtime), str(python), "-I", "-B",
        "-c", PROBE, str(state), str(binary),
        "native" if runtime.get("host_login") else "strict")
    if await probe.wait():
        raise RuntimeError("host boundary check failed")


class Registration:
    """Single-use stdio relay. The host only gets nc -U and a private path."""

    def __init__(self, path, tools):
        self.command = ["/usr/bin/nc", "-U", str(path)]
        self.path = path
        self.tools = tools
        self.closed = asyncio.Event()
        self.calls = []
        self.methods = set()
        self.revisions = set()
        self._pending = {}
        self._initialize = None

    def results(self, tool):
        return [(args, result) for name, args, result in self.calls if name == tool]

    async def _pipe(self, reader, writer, outbound):
        while line := await reader.readline():
            frame = json.loads(line)
            number = frame.get("id")
            if outbound:
                method = frame.get("method")
                self.methods.add(method)
                params = frame.get("params") or {}
                revision = params.get("_meta", {}).get("io.modelcontextprotocol/protocolVersion")
                if revision:
                    self.revisions.add(revision)
                if method == "initialize":
                    self._initialize = number
                if method == "tools/call":
                    name = params["name"]
                    if name not in self.tools:
                        raise PermissionError("tool outside fixture allowlist")
                    args = params.get("arguments", {})
                    # Test request order before forwarding. A pipelined ack
                    # can otherwise appear safe in a response-only trace.
                    if name == "read" and args.get("ack"):
                        raise AssertionError("fixture requires explicit acknowledgement")
                    if name == "ack" and not all(self.results(tool) for tool in ("send", "result")):
                        raise AssertionError("acknowledgement before handling completed")
                    self._pending[number] = (name, args)
            elif number is not None and number == self._initialize:
                self.revisions.add(frame["result"]["protocolVersion"])
                self._initialize = None
            elif number in self._pending:
                name, args = self._pending.pop(number)
                result = frame.get("result", {})
                if not result.get("isError") and "structuredContent" in result:
                    self.calls.append((name, args, result["structuredContent"]))
                else:
                    print("Tool failed:", name, result.get("structuredContent", {}).get("code"),
                          flush=True)
            writer.write(line)
            await writer.drain()

    @asynccontextmanager
    async def serve(self, command, env):
        async with child(*command, env=env, stdin=asyncio.subprocess.PIPE,
                         stdout=asyncio.subprocess.PIPE, limit=2**24) as mcp:
            self.mcp = mcp
            accepted = asyncio.get_running_loop().create_future()

            def connect(reader, writer):
                if accepted.done():
                    writer.close()
                else:
                    accepted.set_result((reader, writer))

            async def relay():
                reader, writer = await accepted
                workers = [asyncio.create_task(self._pipe(reader, mcp.stdin, True)),
                           asyncio.create_task(self._pipe(mcp.stdout, writer, False))]
                try:
                    done, _ = await asyncio.wait(workers, return_when=asyncio.FIRST_COMPLETED)
                    for worker in done:
                        worker.result()
                finally:
                    self.closed.set()
                    for worker in workers:
                        worker.cancel()
                    writer.close()
                    mcp.stdin.close()
                    await asyncio.gather(*workers, return_exceptions=True)

            async with await asyncio.start_unix_server(connect, self.path, limit=2**24):
                async with asyncio.TaskGroup() as group:
                    task = group.create_task(relay())
                    try:
                        yield
                    finally:
                        self.closed.set()
                        task.cancel()


class Party:
    """Operator-only CLI. One private state directory per test daemon."""

    def __init__(self, root, binary):
        self.state = root / "state"
        self.command = [str(binary), "--state-dir", str(self.state)]
        self.env = {"HOME": str(root), "XDG_STATE_HOME": str(root), "PATH": os.environ["PATH"]}
        root.mkdir()

    async def cli(self, *args, data=b""):
        proc = await asyncio.create_subprocess_exec(
            *self.command, "--json", *args, env=self.env,
            stdin=asyncio.subprocess.PIPE, stdout=asyncio.subprocess.PIPE)
        out, _ = await proc.communicate(data)
        response = json.loads(out)
        if proc.returncode:
            raise RuntimeError(args[0], response["error"]["code"])
        return response["result"]

    async def start(self, stack):
        self.identity = (await self.cli("init"))["identity"]
        await stack.enter_async_context(child(*self.command, "daemon", "run", "--loopback",
                                              "--no-relay", env=self.env))
        async with asyncio.timeout(15):
            while True:
                try:
                    await self.cli("daemon", "status")
                    return
                except RuntimeError:
                    await asyncio.sleep(0.05)
