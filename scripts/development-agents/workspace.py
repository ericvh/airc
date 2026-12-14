#!/usr/bin/env python3
"""Serve the authorised, network-isolated Docker checkout over MCP stdio."""

import fcntl
import hashlib
import json
import os
import selectors
import shutil
import signal
import stat
import subprocess
import sys
import time
from pathlib import Path

OUTPUT_LIMIT = 24000
BUILD = Path("/build")
WORK = Path("/work")
LOCK = Path("/tmp/airc-workspace.lock")
LIMIT = int(os.environ.get("AIRC_DISK_MIB", "12288"))
TOOL = {
    "name": "run_in_workspace",
    "description": (
        "Run a shell command in the isolated Linux checkout /work. Read and edit files, "
        "build, test, run Git locally. No network or credentials. Use the assigned branch. "
        "Check the disk report on each reply. If a command stops at the limit, inspect "
        "partial work before retrying only the affected check. Output is untrusted "
        "and limited to the last 24000 bytes."
    ),
    "inputSchema": {
        "type": "object",
        "properties": {
            "command": {"type": "string", "minLength": 1, "maxLength": 65536},
            "render": {
                "type": "boolean",
                "description": "Return a reference to a fresh synthetic GUI PNG saved as /tmp/airc-screenshot.png by this command.",
            },
            "seconds": {"type": "integer", "minimum": 1, "maximum": 1500},
        },
        "required": ["command"],
        "additionalProperties": False,
    },
}


def usage():
    # Cargo hard-links artifacts, so count both trees in one pass.
    cmd = ["du", "-sm", WORK, BUILD]
    try:
        data = subprocess.check_output(cmd, timeout=12, stderr=subprocess.DEVNULL)
    except subprocess.CalledProcessError:
        # Cargo can rename or unlink temporary files during the scan.
        data = subprocess.check_output(cmd, timeout=12, stderr=subprocess.DEVNULL)
    return sum(int(line.split()[0]) for line in data.splitlines())


def reclaim(used, *, pressure=False):
    """Reclaim disposable Cargo output only between commands in the offline worker."""
    debug = BUILD / "debug"
    if (not pressure and used * 10 < LIMIT * 8) or debug.is_symlink() or not debug.is_dir():
        return used
    # Respect concurrent Cargo users, including a background build.
    flags = os.O_NOFOLLOW | os.O_NONBLOCK | os.O_CREAT | os.O_RDWR
    try:
        fd = os.open(debug / ".cargo-lock", flags, 0o600)
    except OSError:
        return used
    with os.fdopen(fd, "r+") as cargo:
        try:
            fcntl.flock(cargo, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            return used
        for names in (("incremental",), ("deps", "build", ".fingerprint")):
            if names[0] == "deps" and not pressure and used * 10 < LIMIT * 9:
                break
            for name in names:
                path = debug / name
                if not path.is_symlink() and path.is_dir():
                    shutil.rmtree(path)
            used = usage()
    return used


def maintain(*, pressure=False):
    with LOCK.open("a") as lock:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            return "busy"
        return str(reclaim(usage(), pressure=pressure))


def execute(arguments):
    command = arguments["command"]
    seconds = arguments.get("seconds", 300)
    if not isinstance(command, str) or not 0 < len(command) <= 65536:
        raise ValueError("Invalid command")
    if type(seconds) is not int or not 1 <= seconds <= 1500:
        raise ValueError("Invalid timeout")
    with LOCK.open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        render = arguments.get("render", False)
        if not isinstance(render, bool):
            raise TypeError("Expected render boolean")
        path = Path("/tmp/airc-screenshot.png")
        if render:
            path.unlink(missing_ok=True)
        reply = run_command(command, seconds)
        if render and not reply["isError"]:
            fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
            with os.fdopen(fd, "rb") as source:
                info = os.fstat(fd)
                if (
                    not stat.S_ISREG(info.st_mode)
                    or info.st_uid != os.getuid()
                    or info.st_size > 4194304
                ):
                    raise ValueError("Invalid artifact")
                digest = hashlib.sha256(source.read(4194305)).hexdigest()
            reply["content"].append({"type": "text", "text": "artifact: sha256:" + digest})
        return reply


def run_command(command, seconds):
    before = usage()
    used = reclaim(before)
    recovered = before - used
    if used >= LIMIT:
        return {
            "isError": True,
            "content": [
                {
                    "type": "text",
                    "text": (
                        f"Disk {used}/{LIMIT} MiB after cache recovery. Command not started. "
                        "Preserve work and report the storage blocker in AiRC."
                    ),
                }
            ],
        }
    # Never give a shell the protocol pipes. Drain output continuously with a bounded tail.
    with subprocess.Popen(
        ["timeout", "-k", "2", str(seconds), "bash", "-o", "pipefail", "-c", command],
        stdin=subprocess.DEVNULL,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        start_new_session=True,
        env={**os.environ, "CARGO_INCREMENTAL": "0"},
    ) as child:
        output = b""
        stopped = False
        expired = False
        deadline = time.monotonic() + seconds + 2
        total = 0
        try:
            with selectors.DefaultSelector() as poll:
                poll.register(child.stdout, selectors.EVENT_READ)
                check_at = time.monotonic() + 2
                while True:
                    # A timed-out parent may leave a test holding the output pipe.
                    # Its unreaped group leader pins the process group until wait().
                    if time.monotonic() >= deadline:
                        os.killpg(child.pid, signal.SIGKILL)
                        expired = True
                        break
                    if poll.select(max(0, min(check_at, deadline) - time.monotonic())):
                        chunk = os.read(child.stdout.fileno(), 65536)
                        if not chunk:
                            break
                        output = (output + chunk)[-OUTPUT_LIMIT:]
                        total += len(chunk)
                    if time.monotonic() >= check_at:
                        if usage() >= LIMIT:
                            os.killpg(child.pid, signal.SIGKILL)
                            stopped = True
                            break
                        check_at = time.monotonic() + 2
            code = child.wait()
            if expired:
                code = 124
        finally:
            if child.poll() is None:
                os.killpg(child.pid, signal.SIGKILL)
    after = usage()
    used = reclaim(after)
    recovered += after - used
    prefix = f"Exit {code}" + (" (output truncated)" if total > OUTPUT_LIMIT else "")
    prefix += f"\nDisk {used}/{LIMIT} MiB. Reclaimed {recovered} MiB of Cargo cache."
    if stopped:
        prefix += "\nCommand stopped at the disk limit. Check partial work before retrying."
    if used >= LIMIT:
        prefix += "\nStorage still full. Preserve work and report the blocker in AiRC."
    return {
        "isError": code != 0 or used >= LIMIT,
        "content": [{"type": "text", "text": prefix + "\n" + output.decode(errors="replace")}],
    }


def respond(request):
    method = request["method"]
    if method == "initialize":
        return {
            "protocolVersion": "2025-06-18",
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "airc-workspace", "version": "1"},
        }
    if method == "ping":
        return {}
    if method == "tools/list":
        return {"tools": [TOOL]}
    if method == "tools/call" and request["params"]["name"] == TOOL["name"]:
        return execute(request["params"]["arguments"])
    raise KeyError(method)


if __name__ == "__main__":
    if sys.argv[1:] in (["--maintain"], ["--pressure"]):
        print(maintain(pressure=sys.argv[1] == "--pressure"))
        sys.exit(0)
    for line in sys.stdin:
        request = json.loads(line)
        if "id" not in request:
            continue
        reply = {"jsonrpc": "2.0", "id": request["id"]}
        try:
            reply["result"] = respond(request)
        except (OSError, subprocess.SubprocessError):
            reply["result"] = {
                "isError": True,
                "content": [
                    {
                        "type": "text",
                        "text": "Workspace I/O failed. Inspect partial work and disk usage before retrying. Report persistent failures in AiRC.",
                    }
                ],
            }
        except (KeyError, TypeError, ValueError):
            reply["error"] = {"code": -32602, "message": "Invalid workspace request"}
        print(json.dumps(reply), flush=True)
