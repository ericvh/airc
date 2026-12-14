#!/usr/bin/env python3
"""Exercise one local daemon through two sandboxed MCP helper processes.

Each helper process runs in a helper sandbox and reaches the daemon only
through its own `airc mcp --helper` launcher over stdio. Sandboxes:

  docker  a container per helper process (macOS or Linux host with Docker)
  macos   sandbox-exec with scripts/helper-sandbox/macos.sb (macOS host)
  bwrap   bubblewrap with scripts/helper-sandbox/bwrap.sh (Linux host)
"""

import argparse
import os
import platform
import shutil
from contextlib import ExitStack
import json
from pathlib import Path
from queue import Empty, Queue
import subprocess
import sys
import tempfile
from threading import Thread
from time import monotonic, sleep
from uuid import uuid4


WAIT = 20

# Each helper process receives its own MCP pipes. Stderr carries test milestones.
HELPER = r'''
import json
import os
import socket
import subprocess
import sys

(helper, channel, outside, state, home, work, sibling_work, daemon_pid, primary_pid, relay_pid,
 sibling_pid, action) = sys.argv[1:]

def denied(operation, message):
    try:
        operation()
    except (FileNotFoundError, PermissionError):
        pass
    else:
        raise AssertionError(message)

subprocess.run(["/bin/sh", "-c", "test -n \"$PATH\""], check=True)
with open(os.path.join(work, "note"), "w") as note:
    note.write(helper)
host_pids = (daemon_pid, primary_pid, relay_pid, sibling_pid)
if sys.platform == "linux":
    assert os.getpid() <= 2, "helper process must have a separate PID namespace"
    for pid in host_pids:
        assert not os.path.exists("/proc/" + pid), f"helper process can see host process {pid}"
    assert not os.path.exists("/var/run/docker.sock")
else:
    for pid in host_pids:
        try:
            os.kill(int(pid), 0)
        except PermissionError:
            pass
        else:
            raise AssertionError(f"helper process can signal host process {pid}")
    try:
        listing = subprocess.run(["/bin/ps", "-A", "-o", "pid="], capture_output=True, text=True).stdout
    except PermissionError:
        listing = ""
    assert not set(listing.split()) & set(host_pids), "helper process can list host processes"
denied(lambda: os.listdir(home), "helper process listed the user's home directory")
for name in ("keys.json", "subs.json"):
    denied(lambda: open(os.path.join(state, name), "rb").close(), "helper process opened secret state")
with socket.socket(socket.AF_UNIX) as peer:
    denied(lambda: peer.connect(os.path.join(state, "daemon.sock")),
           "helper process opened the daemon socket")

sequence = 0
replies = {}

def send(method, params, notification=False):
    global sequence
    message = {"jsonrpc": "2.0", "method": method, "params": params}
    if not notification:
        sequence += 1
        message["id"] = sequence
    print(json.dumps(message), flush=True)
    return sequence

def answer(request):
    while request not in replies:
        response = json.loads(sys.stdin.readline())
        replies[response["id"]] = response["result"]
    return replies.pop(request)

def tool(name, **arguments):
    return send("tools/call", {"name": name, "arguments": arguments})

def result(name, **arguments):
    response = answer(tool(name, **arguments))
    assert not response["isError"], response
    return response["structuredContent"]

def refused(code, name, **arguments):
    response = answer(tool(name, **arguments))
    assert response["isError"] and response["structuredContent"]["code"] == code, response

hello = answer(send("initialize", {
    "protocolVersion": "2025-06-18", "capabilities": {},
    "clientInfo": {"name": "isolated-fixture", "version": "1"},
}))
assert hello["serverInfo"]["name"] == "airc"
send("notifications/initialized", {}, notification=True)
status = result("status")
assert status["identity"] == helper and status["pid"] == int(daemon_pid)
assert [item["channel"] for item in result("channels")["channels"]] == [channel]
refused("unknown_channel", "members", channel=outside)
refused("unknown_channel", "send", channel=outside, text="scope check")
refused("sub_identity", "create_sub", channel=channel)
refused("invalid_argument", "members", channel=channel, **{"as": helper})
result("send", channel=channel, text="helper process is isolated")
cursor = result("read", channel=channel)["next"]
pending = tool("read", channel=channel, after=cursor, wait_ms=60000)
assert result("status")["identity"] == helper and pending not in replies
print("ready", file=sys.stderr, flush=True)
after = answer(pending)
# The sibling wrote its note before it became ready, and the harness checked
# that the note exists before releasing this pending read.
for operation in (lambda: open(os.path.join(sibling_work, "note"), "rb").close(),
                  lambda: os.listdir(sibling_work)):
    denied(operation, "helper process read the sibling's work directory")
if action == "revoke":
    assert after["isError"] and after["structuredContent"]["code"] == "io", after
    refused("unknown_identity", "status")
else:
    assert not after["isError"], after
    assert any(item["text"] == "sibling removed" for item in after["structuredContent"]["items"])
    assert result("status")["identity"] == helper
'''


def helper_argv(python, arguments):
    """The command that runs the helper program with `python`."""
    return [str(python), "-E", "-u", "-c", HELPER, *arguments]


def stop(process):
    if process.poll() is None:
        process.terminate()
        try:
            process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait(timeout=5)


def watch_lines(stream):
    lines = Queue()

    def read():
        with stream:
            for line in stream:
                lines.put(line.rstrip())
        lines.put(None)

    Thread(target=read, daemon=True).start()
    return lines


def wait_for_helper(lines, milestone=None):
    deadline = monotonic() + WAIT
    diagnostics = []
    while True:
        try:
            line = lines.get(timeout=max(0, deadline - monotonic()))
        except Empty:
            diagnostics.append("timed out reading helper process stderr")
            break
        if line == milestone:
            return "\n".join(diagnostics)
        if line is None:
            break
        diagnostics.append(line)
    raise RuntimeError("sandboxed helper process did not become ready\n" + "\n".join(diagnostics))


def wait_for_exit(process, lines, timeout, what):
    """Waits for a helper process to end, raising with its stderr if it failed."""
    if process.wait(timeout=timeout) != 0:
        raise RuntimeError(f"{what} helper process failed\n" + wait_for_helper(lines))


class Docker:
    """One container per helper process."""

    name = "Docker containers"
    # Each container writes a private tmpfs at the work path.
    shares_work = False

    def __init__(self, image):
        context = subprocess.check_output(["docker", "context", "show"], text=True, timeout=5).strip()
        self.docker = ["docker", "--context", context]
        host = subprocess.check_output(
            [*self.docker, "context", "inspect", "--format", "{{.Endpoints.docker.Host}}", context],
            text=True, timeout=5,
        ).strip()
        if not host.startswith("unix://"):
            raise SystemExit("the docker sandbox requires a local Docker context on a Unix host")
        self.image = image

    def remove(self, name):
        removal = subprocess.run([*self.docker, "rm", "-f", name], capture_output=True, text=True, timeout=5)
        if removal.returncode != 0 and "No such container" not in removal.stderr:
            raise RuntimeError(f"could not remove {name}: {removal.stderr.strip()}")

    def command(self, cleanup, arguments, work):
        name = f"airc-helper-test-{uuid4().hex}"
        cleanup.callback(self.remove, name)
        subprocess.run([
            *self.docker, "create", "-i", "--pull=never", "--network=none", "--read-only",
            "--cap-drop=ALL", "--security-opt=no-new-privileges", "--user=65534:65534",
            "--pids-limit=16", "--memory=64m", f"--tmpfs={work}:rw,mode=1777", "--name", name, self.image,
            *helper_argv("python", arguments),
        ], check=True, stdout=subprocess.DEVNULL, timeout=WAIT)
        return [*self.docker, "start", "--attach", "--interactive", name], None


class MacOS:
    """sandbox-exec with the repository's helper profile."""

    name = "macOS sandbox-exec"
    shares_work = True

    def __init__(self, profile):
        if platform.system() != "Darwin" or not Path("/usr/bin/sandbox-exec").exists():
            raise SystemExit("the macos sandbox requires macOS with /usr/bin/sandbox-exec")
        self.profile = profile.resolve(strict=True)
        self.python = Path(sys.executable).resolve(strict=True)
        self.runtime = Path(sys.base_prefix).resolve(strict=True)
        home = Path.home().resolve()
        if home in self.python.parents or home in self.runtime.parents or home == self.runtime:
            raise SystemExit("run the rehearsal with a Python installed outside the home directory")

    def command(self, cleanup, arguments, work):
        state = Path(arguments[3])
        return [
            "/usr/bin/sandbox-exec", "-D", f"STATE={state}", "-D", f"HOME={Path.home().resolve()}",
            "-D", f"WORK={work}", "-D", f"RUNTIME={self.runtime}", "-f", str(self.profile),
            *helper_argv(self.python, arguments),
        ], {"PATH": "/usr/bin:/bin", "TMPDIR": str(work)}


class Bubblewrap:
    """bubblewrap with the repository's helper wrapper."""

    name = "Linux bubblewrap"
    shares_work = True

    def __init__(self, wrapper):
        if platform.system() != "Linux" or shutil.which("bwrap") is None:
            raise SystemExit("the bwrap sandbox requires Linux with bubblewrap installed")
        self.wrapper = wrapper.resolve(strict=True)
        self.python = Path(sys.executable).resolve(strict=True)

    def command(self, cleanup, arguments, work):
        return [str(self.wrapper), str(work), *helper_argv(self.python, arguments)], None


def run(binary, sandbox, state, home):
    cli = [binary, "--state-dir", str(state)]

    def invoke(*args):
        answer = subprocess.check_output([*cli, "--json", *args], text=True, timeout=WAIT)
        return json.loads(answer)["result"]

    with ExitStack() as cleanup:
        invoke("init")
        daemon_log = cleanup.enter_context(tempfile.TemporaryFile())
        daemon = subprocess.Popen([*cli, "daemon", "run", "--loopback", "--no-relay"],
                                  env=dict(os.environ, HOME=state, XDG_STATE_HOME=state, APPDATA=state),
                                  stdin=subprocess.DEVNULL, stdout=daemon_log, stderr=daemon_log)
        cleanup.callback(stop, daemon)
        deadline = monotonic() + WAIT
        while True:
            try:
                primary = invoke("daemon", "status")
                break
            except subprocess.CalledProcessError:
                if daemon.poll() is not None or monotonic() >= deadline:
                    daemon_log.seek(0)
                    raise RuntimeError(daemon_log.read().decode(errors="replace")) from None
                sleep(0.05)

        groups = [invoke("channel", "create", name)["channel"] for name in ("build", "review")]
        helpers = [invoke("sub", "create", group)["identity"] for group in groups]
        assert primary["pid"] == daemon.pid and (state / "daemon.sock").is_socket()
        assert all((state / name).is_file() for name in ("keys.json", "subs.json"))

        def launch_mcp(*args):
            server = subprocess.Popen([*cli, "mcp", *args], stdin=subprocess.PIPE,
                                      stdout=subprocess.PIPE, text=True)
            cleanup.callback(server.stdin.close)
            cleanup.callback(server.stdout.close)
            cleanup.callback(stop, server)
            return server

        primary_mcp = launch_mcp()
        primary_lines = watch_lines(primary_mcp.stdout)

        def primary_request(method, request_id=None, **params):
            request = {"jsonrpc": "2.0", "method": method, "params": params}
            if request_id is not None:
                request["id"] = request_id
            print(json.dumps(request), file=primary_mcp.stdin, flush=True)
            if request_id is not None:
                line = primary_lines.get(timeout=WAIT)
                assert line is not None, "primary MCP closed before replying"
                reply = json.loads(line)
                assert reply["id"] == request_id, reply
                return reply["result"]

        def check_primary(request_id):
            response = primary_request("tools/call", request_id, name="status", arguments={})
            assert not response["isError"], response
            assert response["structuredContent"]["identity"] == primary["identity"], response

        primary_request("initialize", 1, protocolVersion="2025-06-18", capabilities={},
                        clientInfo={"name": "primary-fixture", "version": "1"})
        primary_request("notifications/initialized")
        check_primary(2)

        # Each launcher is an `airc mcp --helper` process outside the sandbox.
        launchers = [launch_mcp("--helper", helper) for helper in helpers]
        processes = []
        works = [Path(cleanup.enter_context(tempfile.TemporaryDirectory(prefix="airc-helper-work-"))).resolve()
                 for _ in helpers]
        for index, (launcher, helper, group, work) in enumerate(zip(launchers, helpers, groups, works)):
            arguments = [
                helper, group, groups[1 - index], str(state), str(home), str(work),
                str(works[1 - index]), str(primary["pid"]),
                str(primary_mcp.pid), str(launcher.pid), str(launchers[1 - index].pid),
                "revoke" if index == 0 else "survive",
            ]
            command, environment = sandbox.command(cleanup, arguments, work)
            process = subprocess.Popen(command, stdin=launcher.stdout, stdout=launcher.stdin,
                                       stderr=subprocess.PIPE, text=True, env=environment, cwd=work)
            cleanup.callback(stop, process)
            launcher.stdin.close()
            launcher.stdout.close()
            processes.append((process, watch_lines(process.stderr)))

        for _, lines in processes:
            wait_for_helper(lines, "ready")
        if sandbox.shares_work:
            for work, helper in zip(works, helpers):
                assert (work / "note").read_text() == helper, "helper process did not write its work directory"
        for group, helper in zip(groups, helpers):
            entries = invoke("message", "read", group)["items"]
            assert any(entry["text"] == "helper process is isolated" and entry["author"] == helper
                       for entry in entries), entries
        invoke("sub", "remove", groups[0], helpers[0])
        wait_for_exit(*processes[0], 5, "removed")
        check_primary(3)
        invoke("message", "send", groups[1], "sibling removed")
        wait_for_exit(*processes[1], WAIT, "sibling")

        print(f"Verified two helper processes in {sandbox.name}, separate work directories, removal, "
              "and sibling access.")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--airc", type=Path, default=Path("target/debug/airc"))
    parser.add_argument("--sandbox", choices=("docker", "macos", "bwrap"), default="docker")
    parser.add_argument("--image", default="python:3.13-alpine3.23", help="cached Python image for docker")
    args = parser.parse_args()
    if not __debug__:
        parser.error("run the rehearsal with Python assertions enabled")
    here = Path(__file__).resolve().parent / "helper-sandbox"
    sandbox = {
        "docker": lambda: Docker(args.image),
        "macos": lambda: MacOS(here / "macos.sb"),
        "bwrap": lambda: Bubblewrap(here / "bwrap.sh"),
    }[args.sandbox]()
    # The state directory is outside the home directory so that the sandbox
    # profiles can deny each separately.
    with tempfile.TemporaryDirectory(prefix="airc-helper-test-", dir="/tmp") as directory:
        run(str(args.airc.resolve(strict=True)), sandbox, Path(directory).resolve(), Path.home().resolve())


if __name__ == "__main__":
    main()
