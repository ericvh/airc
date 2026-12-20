"""Wake an interactive Codex session when addressed AiRC messages arrive (Python 3.11+).

Run one launcher per interactive `codex` session, on the machine that runs the
session and its AiRC daemon:

    python3 airc_shared_wake.py --members CHANNEL --log wake.jsonl

For passive Codex turn and token measurements without AiRC calls or signals:

    python3 airc_shared_wake.py --observe-only --log listening.jsonl

Start it after the session's first prompt, or pass --thread.

In wake mode it reads the acting identity from the local AiRC daemon, watches the chosen
senders, attaches to the session's thread through the Codex app-server daemon,
and signals the thread only while it is idle (see docs/mcp.md, "Shared Codex
sessions"). It reconnects when the app-server daemon restarts and binds a new
thread when the person starts or resumes another session in the same directory.
The log records arrivals, signals and the thread's turns for wake_report.py.
"""

import argparse
import asyncio
import json
import os
import subprocess
import sys
import time
from pathlib import Path

from airc_wake import Binding, SharedCodex, Wake
from codex_socket import Socket, daemon_socket


LOG_VERSION = 1


class Log:
    """Append JSON lines with a wall-clock time. Never records message text."""

    def __init__(self, path):
        self.file = open(path, "a", buffering=1) if path else None

    def __call__(self, event, **fields):
        line = json.dumps({"t": round(time.time(), 3), "event": event, **fields})
        if self.file:
            print(line, file=self.file)
        print(line, file=sys.stderr)


def airc(args, *command):
    """Run one airc command and return its result.

    `args` carries `airc` and `state_dir`, and optionally `act_as`.
    """
    base = [args.airc, "--json"] + (["--state-dir", args.state_dir] if args.state_dir else [])
    if getattr(args, "act_as", None):
        base += ["--as", args.act_as]
    result = subprocess.run([*base, *command], capture_output=True, text=True)
    frame = json.loads(result.stdout or "{}")
    if not frame.get("ok"):
        raise SystemExit(f"airc {' '.join(command)}: {frame.get('error', result.stderr.strip())}")
    return frame["result"]


def resolve(args):
    """Return (identity, owner, sources) from the local daemon and the options."""
    channels = [channel for channel, _ in args.watch] + list(args.members)
    if not channels:
        raise SystemExit("give --watch CHANNEL AUTHOR or --members CHANNEL")
    if args.act_as:
        rows = airc(args, "channel", "members", channels[0])["members"]
        row = next((r for r in rows if r["identity"] == args.act_as), None)
        if row is None:
            raise SystemExit("the acting identity is not a member of the first channel")
        identity, owner = row["identity"], row["owner"]
    else:
        shown = airc(args, "identity", "show")
        identity, owner = shown["identity"], shown["owner"]
    sources = [tuple(pair) for pair in args.watch]
    for channel in args.members:
        for row in airc(args, "channel", "members", channel)["members"]:
            if row["identity"] != identity and (channel, row["identity"]) not in sources:
                sources.append((channel, row["identity"]))
    if not sources:
        raise SystemExit("no other member to watch")
    return identity, owner, sources


async def candidates(socket, cwd):
    """Loaded top-level threads in this directory that have had a turn.

    A new session also loads an empty thread; the session's own thread has a
    preview once its first turn starts.
    """
    found = []
    for thread in (await socket.rpc("thread/loaded/list", {}))["data"]:
        read = (await socket.rpc("thread/read", {"threadId": thread}))["thread"]
        source = read.get("source")
        if isinstance(source, dict) and "subAgent" in source:
            continue
        roots = [Path(e["cwd"]).resolve() for e in read.get("environments") or [] if e.get("cwd")]
        if (Path(cwd).resolve() in roots and read.get("preview")
                and read["status"]["type"] in ("idle", "active")):
            found.append((thread, read["preview"]))
    return found


async def run(args):
    log = Log(args.log)
    if not args.observe_only:
        identity, owner, sources = resolve(args)
    wakes = {}
    while True:
        bound = None

        def notify(method, params):
            thread = params.get("threadId")
            if bound is None or thread != bound:
                return
            if method in ("turn/started", "turn/completed"):
                log(method, thread=thread, turn=params["turn"]["id"],
                    status=params["turn"].get("status"))
            elif method == "thread/status/changed":
                log("status", thread=thread, status=params["status"]["type"])
            elif method == "thread/tokenUsage/updated":
                total = params["tokenUsage"]["total"]
                log("tokens", thread=thread, turn=params["turnId"],
                    total=total["totalTokens"], output=total["outputTokens"])
            elif method == "thread/closed":
                log("closed", thread=thread)
                if args.observe_only:
                    socket.closed.set()

        try:
            socket = await Socket.connect(args.socket or daemon_socket(), notify)
        except (OSError, ConnectionError, subprocess.CalledProcessError) as error:
            log("unavailable", reason=str(error)[:200])
            await asyncio.sleep(5)
            continue
        try:
            thread = args.thread
            while thread is None:
                found = await candidates(socket, args.cwd)
                if len(found) == 1:
                    thread = found[0][0]
                elif len(found) > 1:
                    listing = "\n".join(f"  {t}  {p[:60]}" for t, p in found)
                    raise SystemExit(f"several sessions in {args.cwd}; choose one with --thread:\n{listing}")
                else:
                    await asyncio.sleep(2)
            if not args.observe_only:
                (channel, author), *also = sources
                binding = Binding(thread, args.server, identity, owner, channel, author, tuple(also))
            elif args.thread:
                # Resuming an unloaded thread could change the session under test.
                current = (await socket.rpc("thread/read", {"threadId": thread}))["thread"]
                if current["status"]["type"] not in ("idle", "active"):
                    raise PermissionError("bound thread unavailable")
            bound = thread
            # Subscribe this connection to the thread's turn and token events.
            # Without overrides, resuming a loaded thread changes none of its settings.
            await socket.rpc("thread/resume", {"threadId": thread, "excludeTurns": True})
            if args.observe_only:
                log("bind", version=LOG_VERSION, mode="observe", thread=thread, codex=socket.version)
                await socket.closed.wait()
            else:
                log("bind", version=LOG_VERSION, mode="wake", thread=thread, identity=identity,
                    codex=socket.version, sources=[list(s) for s in sources])
                wake = wakes.setdefault(binding, Wake(binding, log))
                host = SharedCodex(socket.rpc, lambda candidate: candidate == binding)
                await wake.run(host, closed=socket.closed)
            log("disconnected", thread=thread)
        except PermissionError as error:
            if str(error) != "bound thread unavailable":
                log("refused", reason=str(error))
                raise
            log("unbound", thread=bound)
        except (ConnectionError, TimeoutError, RuntimeError) as error:
            log("disconnected", thread=bound, reason=str(error)[:200])
        finally:
            await socket.close()
        await asyncio.sleep(2)


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--observe-only", action="store_true",
                        help="log Codex events without AiRC calls or turn submissions")
    parser.add_argument("--watch", nargs=2, action="append", default=[],
                        metavar=("CHANNEL", "AUTHOR"), help="watch one sender in one channel")
    parser.add_argument("--members", action="append", default=[], metavar="CHANNEL",
                        help="watch every other current member of a channel")
    parser.add_argument("--state-dir", help="AiRC state directory of the session's daemon")
    parser.add_argument("--as", dest="act_as", metavar="IDENTITY",
                        help="the helper identity that the session's MCP registration uses")
    parser.add_argument("--server", default="airc", help="the session's AiRC MCP server name")
    parser.add_argument("--thread", help="bind this thread instead of finding the session")
    parser.add_argument("--cwd", default=os.getcwd(), help="the session's working directory")
    parser.add_argument("--socket", help="app-server control socket; default: start or find the daemon")
    parser.add_argument("--airc", default="airc", help="path to the airc executable")
    parser.add_argument("--log", help="append JSON lines for wake_report.py")
    args = parser.parse_args()
    if args.observe_only and (args.watch or args.members or args.act_as):
        parser.error("--observe-only cannot watch senders or act as an identity")
    try:
        asyncio.run(run(args))
    except KeyboardInterrupt:
        pass


if __name__ == "__main__":
    main()
