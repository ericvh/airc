#!/usr/bin/env python3
"""Disposable Docker and AiRC checks for standing assignments, with no model or push."""

import argparse
import base64
import json
import os
import subprocess
import tempfile
import time
from pathlib import Path

import coordination
import delivery
import integration
import participant as p
import runtime as r
import service
import wake
import workspace
from rehearse import trial


def check_coordination(s, peer, tool):
    c = s["channel"]
    task = tool(
        "request",
        mentions=[peer["identity"]],
        text="Check the synthetic fixture",
        deadline_ms=int((time.time() + 90) * 1000),
    )["id"]
    r.wait_for(lambda: any(t["task"] == task for t in p.agent(peer, "task", "list", c)["tasks"]))
    p.agent(peer, "task", "result", c, task, "Checked")
    r.wait_for(
        lambda: any(
            t["task"] == task
            and t["state"] == "succeeded"
            and t["ended_by"]["author"] == peer["identity"]
            for t in p.agent(s, "task", "list", c)["tasks"]
        )
    )
    print("Scoped MCP request and signed sibling result verified", flush=True)

    contract = s["service"]["publication_contract"]
    assert contract == peer["service"]["publication_contract"]
    slot = tool("request_lease", contract=contract, token=coordination.TARGET)["id"]
    lease = r.wait_for(lambda: coordination.current(s))
    assert lease["request"] == slot and coordination.verify(s, lease["counter"])
    queued = p.agent(peer, "lease", "request", c, contract, coordination.TARGET)["id"]
    peer["service"]["waiting_for_publication"] = True
    r.wait_for(
        lambda: any(
            w["identity"] == peer["identity"] for w in coordination.token(peer, p.owner)["waiting"]
        )
    )
    assert not coordination.poll(peer) and not coordination.current(peer)
    assert coordination.verify(s, lease["counter"])
    tool("release_lease", contract=contract, request=slot)
    successor = r.wait_for(lambda: coordination.current(peer))
    assert coordination.poll(peer) and successor["request"] == queued
    assert successor["counter"] > lease["counter"] and not coordination.verify(s, lease["counter"])
    coordination.release(peer, {"lease_request": queued})
    r.wait_for(lambda: not coordination.current(peer))
    print("Two writers shared one slot and the old fence expired on handoff", flush=True)


def check(directory, *, render=None, images=None):
    s = r.assignment("a" * 40, "codex", fixture=True)
    peer = r.assignment("a" * 40, "codex", fixture=True)
    if images:
        s["images"] = peer["images"] = integration.images(images)
    s.update(p.group(directory, "standby"))
    s["volumes"].append("codex")
    try:
        trial(s, "code-review")
        name = s["name"]
        stream = s["streams"]["roadmap.open-adrs"]
        s["follow"] = [stream]
        assert set(p.subscribe(s)) == set(s["streams"].values())
        assert set(p.subscribe(s, remove=[stream])) == {s["stream"]}
        assert set(p.subscribe(s)) == set(s["streams"].values())
        s.update(
            service={
                "end": time.time() + 360,
                "positions": {},
                "pending": {},
                "own_messages": [],
                "owned": [],
                "watch_authors": [],
                "unassigned": True,
                "ref": "master",
                "turns": 0,
            }
        )
        directory = Path(directory) / "assignment"
        directory.mkdir()
        service.status(directory, s, "available")
        c = s["channel"]

        def observed():
            return "available" in str(p.owner(s, "status", "list", c))

        r.wait_for(observed)
        print("Signed availability visible to owner", flush=True)
        # Drop the historical fixture request, already closed by trial().
        assert wake.collect(s) == []
        p.owner(s, "message", "send", c, "Unrelated conversation")
        ping = p.owner(s, "message", "send", c, "Available?", "--mention", s["identity"])["id"]
        r.wait_for(lambda: ping in wake.collect(s))
        r.save(directory, s)
        s = r.load(directory)
        assert wake.collect(s) == [ping]
        p.agent(s, "message", "send", c, "Here", "--reply-to", ping)
        r.wait_for(lambda: not wake.collect(s))
        root = p.agent(s, "message", "send", c, "Evidence", "--sub", stream)["id"]
        r.wait_for(
            lambda: any(
                m["id"] == root
                for m in p.owner(s, "message", "history", c, "--sub", stream)["items"]
            )
        )
        reply = p.owner(
            s, "message", "send", c, "Which change?", "--reply-to", root, "--sub", stream
        )["id"]
        r.wait_for(lambda: reply in wake.collect(s))
        p.agent(s, "message", "send", c, "This one", "--sub", stream, "--reply-to", reply)
        r.wait_for(lambda: not wake.collect(s))
        print(
            "Main mention, restart, quiet unrelated chat and unmentioned reply verified", flush=True
        )
        task = p.owner(s, "task", "request", c, "Check completion", "--mention", s["identity"])[
            "id"
        ]
        r.wait_for(lambda: task in wake.collect(s))
        p.agent(s, "message", "send", c, "Still working", "--reply-to", task)
        wake.completed(s, [task])
        wake.collect(s)
        assert task in s["service"]["pending"]
        result = p.agent(s, "task", "result", c, task, "Complete")["id"]
        r.wait_for(lambda: not wake.collect(s) and task not in s["service"]["pending"])
        assert s["service"]["task_results"][task] == result
        print("Signed task result verified separately from a chat reply", flush=True)
        for action in ("cancel", "result"):
            own = p.agent(
                s,
                "task",
                "request",
                c,
                "Integrate trial PR",
                "--mention",
                s["identity"],
                "--idem",
                coordination.key("self", action),
            )["id"]
            p.agent(
                s,
                "task",
                action,
                c,
                own,
                *(["Merged"] if action == "result" else []),
                "--idem",
                coordination.key(own, action),
            )
            r.wait_for(
                lambda own=own: any(
                    t["task"] == own and t["state"] != "open"
                    for t in p.owner(s, "task", "list", c)["tasks"]
                )
            )
        print("Signed integration request, cancellation and result verified", flush=True)

        # Synthetic hashes stay inside the disposable group. No remote or publisher.
        r.stop_container(s, "dev")
        s.update(sandbox="workspace-write")
        r.start_dev(s)
        r.worker(s, "git", "add", "example")
        r.worker(s, "git", "commit", "-qm", "Synthetic fixture")
        base = r.worker(s, "git", "rev-parse", "HEAD")
        r.worker(s, "sh", "-ec", "mkdir -p crates/gui; echo sample > crates/gui/preview")
        r.worker(s, "git", "add", "crates/gui")
        r.worker(s, "git", "commit", "-qm", "Synthetic GUI change")
        head = r.worker(s, "git", "rev-parse", "HEAD")
        report = p.agent(
            s,
            "message",
            "send",
            c,
            f"hugoferreira/airc branch master base {base} head {head}",
            "--sub",
            s["stream"],
        )["id"]
        assert delivery.review(s, report, base, head)["head"] == head
        print("Signed review verified against the supplied range", flush=True)
        # Emulate a lost local receipt checkpoint in this isolated synthetic group.
        finding = p.owner(s, "message", "send", c, "Fixture review", "--sub", s["stream"])["id"]
        r.wait_for(
            lambda: any(
                row["id"] == finding
                for row in p.agent(s, "message", "history", c, "--sub", s["stream"])["items"]
            )
        )
        s.update(delivery="verified", run_deadline=s["service"]["end"])
        link = {"reviewer": s["owner"], "report": finding}
        s["service"]["publication"] = {"commit": head, "base": base, "reviews": [link]}
        delivery.receipts(directory, s)
        receipt = link.pop("receipt")
        delivery.receipts(directory, s)
        assert link["receipt"] == receipt
        assert len(p.owner(s, "message", "thread", c, finding)["replies"]) == 1
        feedback = p.owner(
            s,
            "message",
            "send",
            c,
            f"Rechecked {head}",
            "--reply-to",
            receipt,
            "--sub",
            s["stream"],
        )["id"]

        def received():
            wake.collect(s)
            return s["service"]["rechecks"][receipt]["response"] == feedback

        r.wait_for(received)
        print("One receipt after retry and an independent signed recheck", flush=True)
        png = (
            render
            if render is not None
            else base64.b64decode(
                "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGNgYGAAAAAEAAH2FzhVAAAAAElFTkSuQmCC"
            )
        )
        peer.update({k: s[k] for k in ("channel", "streams", "owner", "owner_dir", "stream")})
        r.allocate(peer)
        p.start_node(peer, p.provision(peer))
        r.wait_for(lambda: p.membership(peer, lambda _, *args: p.agent(s, *args)))
        peer.update(service={}, push_approved=True, push_target="master", sandbox="workspace-write")
        s.update(push_approved=True, push_target="master")
        coordination.provision(s)
        coordination.provision(peer)
        r.wait_for(lambda: coordination.token(s, p.agent))
        r.wait_for(lambda: coordination.token(peer, p.agent))
        r.worker(s, "sh", "-ec", "cat > /tmp/fixture.png", data=png)
        req = {
            "jsonrpc": "2.0",
            "method": "tools/call",
            "params": {
                "name": "run_in_workspace",
                "arguments": {
                    "command": "cp /tmp/fixture.png /tmp/airc-screenshot.png",
                    "render": True,
                },
            },
            "id": 1,
        }
        reply = json.loads(
            r.worker(
                s,
                "python3",
                "-I",
                "-c",
                workspace.__loader__.get_source("workspace"),
                data=(json.dumps(req) + "\n").encode(),
            )
        )
        artifact = reply["result"]["content"][-1]["text"].split()[-1]
        with subprocess.Popen(
            p.channel_access.restricted([*p.node_prefix(s), "mcp"], s),
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            text=True,
        ) as server:

            def call(method, params):
                print(
                    json.dumps({"jsonrpc": "2.0", "method": method, "params": params, "id": 1}),
                    file=server.stdin,
                    flush=True,
                )
                ans = json.loads(server.stdout.readline())
                if "error" in ans or ans.get("result", {}).get("isError"):
                    raise RuntimeError(method + " " + params.get("name", "") + " failed")
                return ans["result"]

            def tool(name, **args):
                return call("tools/call", {"name": name, "arguments": {"channel": c, **args}})[
                    "structuredContent"
                ]

            try:
                call(
                    "initialize",
                    {
                        "protocolVersion": "2025-06-18",
                        "capabilities": {},
                        "clientInfo": {"name": "trial", "version": "1"},
                    },
                )
                print(
                    json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}),
                    file=server.stdin,
                    flush=True,
                )
                catalog = {t["name"]: t for t in call("tools/list", {})["tools"]}
                assert "artifact" in catalog["attach"]["inputSchema"]["properties"]
                assert {"watch", "request_lease", "renew_lease", "release_lease"} <= catalog.keys()
                tool("watch", message=finding, watch=True)
                check_coordination(s, peer, tool)
                fields = {
                    "artifact": artifact,
                    "reply_to": finding,
                    "sub": s["stream"],
                    "text": "Synthetic GUI fixture",
                }
                mid = tool("attach", **fields)["id"]
                assert tool("attach", **fields)["id"] == mid
            finally:
                server.stdin.close()
                server.wait(timeout=10)
        message = delivery.message(s, mid)
        assert message["author"] == s["identity"] and message["refers_to"] == finding
        assert (
            sum(
                bool(m.get("attachments"))
                for m in p.owner(s, "message", "thread", c, finding)["replies"]
            )
            == 1
        )
        image = delivery.message(s, mid)["attachments"][0]
        out = directory / "verified.png"
        p.owner(s, "message", "download", c, mid, image["blob"], str(out))
        assert out.read_bytes() == png
        print(
            "One signed PNG reply verified byte-for-byte after retry",
            mid,
            len(png),
            "bytes",
            flush=True,
        )
        # An owner's direct message belongs to a different channel.
        contact = p.agent(s, "daemon", "status")["contact"]
        p.owner(s, "message", "dm", contact, "Private fixture")
        r.wait_for(lambda: len(p.agent(s, "channel", "list")["channels"]) == 2)
        print(p.probe(s), flush=True)
        print("Direct conversation filtered from the agent connection", flush=True)
        s["service"]["end"] = time.time() + 3
        guard = service.watchdog(directory, s)
        s["service"]["guard_pid"] = guard.pid
        r.save(directory, s)
        assert guard.wait(timeout=40) == 0
        assert not r.docker("ps", "-aq", "--filter", "name=^/" + name + "-")
        print("Deadline guard removed the bounded assignment")
    finally:
        try:
            r.cleanup_fixture(peer)
        finally:
            r.cleanup_fixture(s)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--images", help="Use staged images at this full revision")
    parser.add_argument(
        "--render", type=Path, help="Use a synthetic GUI PNG in the disposable group"
    )
    args = parser.parse_args()
    render = None
    if args.render:
        with args.render.open("rb") as source:
            render = source.read(4194305)
        delivery.validate_png(render)
    os.umask(0o077)
    r.local_engine()
    with tempfile.TemporaryDirectory(dir="/tmp", prefix="airc-standby-") as path:
        prefix = ["airc", "--state-dir", path]
        subprocess.run([*prefix, "init"], stdout=subprocess.DEVNULL, check=True)
        with subprocess.Popen(
            [*prefix, "daemon", "run", "--no-relay"],
            env=dict(os.environ, HOME=path, XDG_STATE_HOME=path, APPDATA=path),
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        ) as daemon:
            try:
                r.wait_for(lambda: p.owner({"owner_dir": path}, "daemon", "status"))
                check(Path(path), render=render, images=args.images)
            finally:
                daemon.terminate()
