"""Wake an interactive Codex session that a person also drives (Python 3.11+).

Run with the path to a built airc. It starts a disposable AiRC daemon, a Codex
app-server daemon and an interactive `codex` session in tmux, all under one
temporary directory, with a local model fixture. airc_shared_wake.py attaches
to the session's thread and watches two senders; wake_report.py summarizes its
log. No user configuration, credentials or external model are used.

Checks: a message from either sender wakes the idle session, which shows the
fixed signal; a message during a turn the person started is held until the
thread is idle, then signalled once; the report counts both signals, the
person's turns and the wake-ups that wrote nothing.
"""

import asyncio
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
from collections import Counter
from contextlib import AsyncExitStack, asynccontextmanager
from pathlib import Path

from airc_wake import SharedCodex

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

        second = (await cli("sub", "create", channel))["identity"]
        here = Path(__file__).resolve().parent
        log = root / "wake.jsonl"
        await stack.enter_async_context(child(
            sys.executable, str(here / "airc_shared_wake.py"), "--members", channel,
            "--state-dir", str(root / "state"), "--as", reader, "--airc", airc[0],
            "--cwd", str(work), "--socket", started["socketPath"], "--log", str(log),
            cwd=root, env=env, stderr=asyncio.subprocess.DEVNULL))

        def events(kind):
            if not log.exists():
                return []
            return [json.loads(line) for line in log.read_text().splitlines()
                    if json.loads(line)["event"] == kind]

        await until(lambda: asyncio.sleep(0, bool(events("bind"))))
        bind, = events("bind")
        assert sorted(a for _, a in bind["sources"]) == sorted([author, second]), bind
        await asyncio.sleep(2)

        async def signalled():
            return model.inputs.count(SharedCodex.SIGNAL) == want
        want = 1
        await cli("message", "send", channel, "first arrival", "--mention", reader)
        await until(signalled)
        await until(lambda: asyncio.sleep(0, SharedCodex.SIGNAL in pane()))
        print("PASS: the first sender woke the idle session, which shows the fixed signal")

        type_text(f"{HOLD} person works")
        await until(lambda: asyncio.sleep(0, model.inputs[-1:] == [f"{HOLD} person works"]))
        await cli("--as", second, "message", "send", channel, "second sender", "--mention", reader)
        await asyncio.sleep(4)
        assert model.inputs.count(SharedCodex.SIGNAL) == 1, model.inputs
        assert events("held"), "no held event"
        want = 2
        # The second signal also waits out the 30 s cooldown after the first.
        await until(signalled, 45)
        assert model.inputs.index(f"{HOLD} person works") < len(model.inputs) - 1
        print("PASS: the second sender's message during the person's turn was held, then signalled once")

        try:
            await until(lambda: asyncio.sleep(0, len(events("turn/completed")) >= 3), 20)
        except TimeoutError:
            seen = Counter(json.loads(line)["event"] for line in log.read_text().splitlines())
            print(f"launcher events so far: {dict(seen)}", file=sys.stderr)
            raise
        report = subprocess.run([sys.executable, str(here / "wake_report.py"), "--json",
                                 "--state-dir", str(root / "state"), "--airc", airc[0], str(log)],
                                env=env, cwd=root, capture_output=True, text=True, check=True)
        row, = json.loads(report.stdout)
        assert (row["arrivals"], row["signals"]) == (2, 2), row
        assert row["person_turns"] == 1, row
        assert (row["responses"], row["unanswered"], row["empty_wakeups"]) == (0, 2, 2), row
        print("PASS: the report counts two arrivals, two signals, one person turn after binding,"
              " and two wake-ups that wrote nothing")
        print(f"Codex: {bind['codex']}")

if __name__ == "__main__":
    if not __debug__:
        sys.exit("Run with Python assertions enabled")
    if len(sys.argv) != 2 or not shutil.which("codex") or not shutil.which("tmux"):
        sys.exit("usage: check_shared_wake.py AIRC   (needs codex and tmux)")
    with tempfile.TemporaryDirectory(prefix="airc-shared-") as directory:
        asyncio.run(asyncio.wait_for(main(Path(directory).resolve(),
                                          Path(sys.argv[1]).resolve(strict=True)), 120))
