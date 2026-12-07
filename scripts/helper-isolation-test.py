#!/usr/bin/env python3
"""Exercise one local daemon through two Docker-isolated MCP workers."""

import argparse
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

# Each worker receives its own MCP pipes. Stderr carries test milestones.
WORKER = r'''
import json
import os
import socket
import subprocess
import sys

helper, channel, outside, state, daemon_pid, primary_pid, relay_pid, sibling_pid, action = sys.argv[1:]
assert os.getpid() == 1, "worker must have a separate PID namespace"
subprocess.run(["/bin/sh", "-c", "test -n \"$PATH\""], check=True)
for pid in (daemon_pid, primary_pid, relay_pid, sibling_pid):
    assert not os.path.exists("/proc/" + pid), f"worker can see host process {pid}"
assert not os.path.exists("/var/run/docker.sock")
for name in ("keys.json", "subs.json"):
    try:
        with open(os.path.join(state, name), "rb"):
            raise AssertionError("worker opened secret state")
    except (FileNotFoundError, PermissionError):
        pass
with socket.socket(socket.AF_UNIX) as peer:
    try:
        peer.connect(os.path.join(state, "daemon.sock"))
    except (FileNotFoundError, PermissionError):
        pass
    else:
        raise AssertionError("worker opened the trusted daemon socket")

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
result("send", channel=channel, text="worker is isolated")
cursor = result("read", channel=channel)["next"]
pending = tool("read", channel=channel, after=cursor, wait_ms=60000)
assert result("status")["identity"] == helper and pending not in replies
print("ready", file=sys.stderr, flush=True)
after = answer(pending)
if action == "revoke":
    assert after["isError"] and after["structuredContent"]["code"] == "io", after
    refused("unknown_identity", "status")
else:
    assert not after["isError"], after
    assert any(item["text"] == "sibling removed" for item in after["structuredContent"]["items"])
    assert result("status")["identity"] == helper
'''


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


def wait_for_worker(lines, milestone=None):
    deadline = monotonic() + WAIT
    diagnostics = []
    while True:
        try:
            line = lines.get(timeout=max(0, deadline - monotonic()))
        except Empty:
            diagnostics.append("timed out reading worker stderr")
            break
        if line == milestone:
            return "\n".join(diagnostics)
        if line is None:
            break
        diagnostics.append(line)
    raise RuntimeError("isolated worker did not become ready\n" + "\n".join(diagnostics))


def remove_worker(docker, name):
    removal = subprocess.run([*docker, "rm", "-f", name], capture_output=True, text=True, timeout=5)
    if removal.returncode != 0 and "No such container" not in removal.stderr:
        raise RuntimeError(f"could not remove {name}: {removal.stderr.strip()}")


def run(binary, docker, image, state):
    cli = [binary, "--state-dir", str(state)]

    def invoke(*args):
        answer = subprocess.check_output([*cli, "--json", *args], text=True, timeout=WAIT)
        return json.loads(answer)["result"]

    with ExitStack() as cleanup:
        invoke("init")
        daemon_log = cleanup.enter_context(tempfile.TemporaryFile())
        daemon = subprocess.Popen([*cli, "daemon", "run", "--loopback", "--no-relay"],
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

        servers = [launch_mcp("--helper", helper) for helper in helpers]
        workers = []
        for index, (server, helper, group) in enumerate(zip(servers, helpers, groups)):
            name = f"airc-helper-test-{uuid4().hex}"
            cleanup.callback(remove_worker, docker, name)
            subprocess.run([
                *docker, "create", "-i", "--pull=never", "--network=none", "--read-only",
                "--cap-drop=ALL", "--security-opt=no-new-privileges", "--user=65534:65534",
                "--pids-limit=16", "--memory=64m", "--name", name, image, "python", "-E", "-u", "-c",
                WORKER, helper, group, groups[1 - index], str(state), str(primary["pid"]),
                str(primary_mcp.pid), str(server.pid), str(servers[1 - index].pid),
                "revoke" if index == 0 else "survive",
            ], check=True, stdout=subprocess.DEVNULL, timeout=WAIT)
            worker = subprocess.Popen([*docker, "start", "--attach", "--interactive", name],
                                      stdin=server.stdout, stdout=server.stdin,
                                      stderr=subprocess.PIPE, text=True)
            cleanup.callback(stop, worker)
            server.stdin.close()
            server.stdout.close()
            workers.append((worker, watch_lines(worker.stderr)))

        for _, lines in workers:
            wait_for_worker(lines, "ready")
        for group, helper in zip(groups, helpers):
            entries = invoke("message", "read", group)["items"]
            assert any(entry["text"] == "worker is isolated" and entry["author"] == helper
                       for entry in entries), entries
        invoke("sub", "remove", groups[0], helpers[0])
        worker, lines = workers[0]
        if worker.wait(timeout=5) != 0:
            raise RuntimeError("revoked worker failed\n" + wait_for_worker(lines))
        check_primary(3)
        invoke("message", "send", groups[1], "sibling removed")
        worker, lines = workers[1]
        if worker.wait(timeout=WAIT) != 0:
            raise RuntimeError("sibling worker failed\n" + wait_for_worker(lines))
        print("Verified two isolated MCP workers, revocation, and sibling access.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--airc", type=Path, default=Path("target/debug/airc"))
    parser.add_argument("--image", default="python:3.13-alpine3.23", help="cached Python image")
    args = parser.parse_args()
    if not __debug__:
        parser.error("run the rehearsal with Python assertions enabled")
    context = subprocess.check_output(["docker", "context", "show"], text=True, timeout=5).strip()
    docker = ["docker", "--context", context]
    host = subprocess.check_output(
        [*docker, "context", "inspect", "--format", "{{.Endpoints.docker.Host}}", context],
        text=True, timeout=5,
    ).strip()
    if not host.startswith("unix://"):
        parser.error("the test requires a local Docker context on a Unix host")
    with tempfile.TemporaryDirectory(prefix="airc-helper-test-", dir="/tmp") as directory:
        run(str(args.airc.resolve(strict=True)), docker, args.image, Path(directory).resolve())


if __name__ == "__main__":
    main()
