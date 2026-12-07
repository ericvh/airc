#!/usr/bin/env python3
"""Poll one GitHub repository and handle explicitly authorized AiRC tasks."""

import argparse
from email.utils import parsedate_to_datetime
from dataclasses import dataclass
import fcntl
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time
from urllib.error import HTTPError, URLError
from urllib.parse import urlsplit
from urllib.request import HTTPRedirectHandler, Request, build_opener


class BridgeError(Exception):
    pass


class NoRedirect(HTTPRedirectHandler):
    def redirect_request(self, *_args, **_kwargs):
        return None


ACTIONS = {"comment", "label", "rerun", "merge"}
MAX_RESPONSE = 8 * 1024 * 1024


def identity_token(value):
    return isinstance(value, str) and re.fullmatch(r"[0-9a-f]{4}:(?:[0-9a-f]{2})+", value)


def array(value):
    return isinstance(value, (list, tuple))


def unique_object(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError("duplicate JSON object key")
        result[key] = value
    return result


def retry_key(*values):
    return hashlib.sha256("\0".join(values).encode()).hexdigest()[:32]


@dataclass(frozen=True)
class Config:
    repo: str
    channel: str
    identity: str
    state_dir: str
    sub: str | None = None
    api: str = "https://api.github.com"
    credential_env: str = "GITHUB_TOKEN"
    authors: tuple = ()
    actions: tuple = ()

    def __post_init__(self):
        parts = self.repo.split("/")
        if len(parts) != 2 or any(
            part in {"", ".", ".."} or not re.fullmatch(r"[A-Za-z0-9_.-]+", part)
            for part in parts
        ):
            raise BridgeError("repo must be a GitHub owner/repository")
        base = urlsplit(self.api)
        if base.scheme != "https" or not base.hostname or base.username or base.password or base.query or base.fragment:
            raise BridgeError("api must be an HTTPS base URL without credentials")
        if not self.channel.startswith("ch:") or self.sub is not None and not self.sub.startswith("msg:"):
            raise BridgeError("channel and sub must be canonical AiRC tokens")
        if not identity_token(self.identity):
            raise BridgeError("identity must be a canonical AiRC identity key")
        if not array(self.authors) or any(not identity_token(author) for author in self.authors):
            raise BridgeError("authors must be an array of canonical AiRC identity keys")
        if (
            not array(self.actions)
            or any(not isinstance(action, str) or action not in ACTIONS for action in self.actions)
            or self.actions and not self.authors
        ):
            raise BridgeError("actions need recognized names and an explicit author allowlist")
        object.__setattr__(self, "authors", frozenset(self.authors))
        object.__setattr__(self, "actions", frozenset(self.actions))


class GitHub:
    def __init__(self, config, token):
        self.base = f"{config.api.rstrip('/')}/repos/{config.repo}"
        self.token = token
        self.opener = build_opener(NoRedirect())
        self.etags = {}
        self.poll_seconds = 0
        self.blocked_until = 0

    def call(self, method, path, data=None):
        if time.monotonic() < self.blocked_until:
            raise BridgeError("waiting for the GitHub rate-limit window")
        headers = {
            "Accept": "application/vnd.github+json",
            "Authorization": f"Bearer {self.token}",
            "X-GitHub-Api-Version": "2026-03-10",
        }
        if method == "GET" and path in self.etags:
            headers["If-None-Match"] = self.etags[path]
        body = None
        if data is not None:
            headers["Content-Type"] = "application/json"
            body = json.dumps(data).encode()
        request = Request(self.base + path, data=body, headers=headers, method=method)
        try:
            with self.opener.open(request, timeout=25) as response:
                payload = response.read(MAX_RESPONSE + 1)
                if len(payload) > MAX_RESPONSE:
                    raise BridgeError("GitHub response exceeded the local limit")
                result = json.loads(payload) if payload else None
                self.observe_headers(response.headers)
                return result, response.headers.get("ETag")
        except HTTPError as error:
            self.observe_headers(error.headers)
            if error.code == 304 and method == "GET":
                return None, self.etags.get(path)
            if error.code in {403, 429}:
                seconds = error.headers.get("Retry-After")
                reset = error.headers.get("X-RateLimit-Reset")
                try:
                    wait = float(seconds) if seconds is not None else float(reset) - time.time()
                except (TypeError, ValueError):
                    try:
                        wait = parsedate_to_datetime(seconds).timestamp() - time.time()
                    except (TypeError, ValueError):
                        wait = 60
                self.blocked_until = time.monotonic() + max(1, wait)
            raise BridgeError(f"GitHub returned HTTP {error.code}") from None
        except (URLError, OSError, ValueError) as error:
            raise BridgeError("GitHub request did not complete with a readable response") from error

    def observe_headers(self, headers):
        interval = headers.get("X-Poll-Interval", "")
        if interval.isascii() and interval.isdigit():
            self.poll_seconds = max(self.poll_seconds, int(interval))

    def snapshot(self, path, consume):
        payload, etag = self.call("GET", path)
        if payload is not None:
            consume(payload)
            if etag is not None:
                self.etags[path] = etag


class Airc:
    def __init__(self, config):
        self.prefix = [os.environ.get("AIRC", "airc"), "--state-dir", config.state_dir, "--json"]

    def call(self, *args, text=None):
        result = subprocess.run([*self.prefix, *args], input=text or "", text=True, capture_output=True, timeout=35)
        if result.returncode != 0:
            raise BridgeError(f"AiRC {args[0]} {args[1]} failed (exit {result.returncode})")
        envelope = json.loads(result.stdout)
        if not isinstance(envelope, dict) or envelope.get("ok") is not True or "result" not in envelope:
            raise BridgeError("AiRC returned an invalid JSON result")
        return envelope["result"]


class State:
    def __init__(self, path):
        self.path = path
        if path.exists():
            self.value = json.loads(path.read_text())
            if not isinstance(self.value, dict) or self.value.get("version") != 1:
                raise BridgeError("unsupported GitHub bridge state version")
            events, tasks = self.value.get("events"), self.value.get("tasks")
            if (
                not isinstance(events, dict) or not isinstance(tasks, dict)
                or any(not isinstance(keys, list) or any(not isinstance(key, str) for key in keys)
                       for keys in events.values())
                or any(not isinstance(item, list) or len(item) != 2
                       or type(item[0]) is not bool or not isinstance(item[1], str)
                       for item in tasks.values())
            ):
                raise BridgeError("malformed GitHub bridge state")
        else:
            self.value = {"version": 1, "events": {}, "tasks": {}}

    def store(self):
        with tempfile.NamedTemporaryFile(mode="w", dir=self.path.parent, delete=False) as output:
            staged = Path(output.name)
            try:
                json.dump(self.value, output, separators=(",", ":"))
                output.flush()
                os.fsync(output.fileno())
                os.replace(staged, self.path)
            finally:
                staged.unlink(missing_ok=True)
        fd = os.open(self.path.parent, os.O_RDONLY)
        try:
            os.fsync(fd)
        finally:
            os.close(fd)


def plain(value):
    # Keep remote data on one line and out of Markdown formatting.
    value = "".join(ch if ch.isprintable() else " " for ch in str(value))[:400]
    return re.sub(r"([\\`*_{}\[\]<>()!|])", r"\\\1", value)


def describe(event, repo):
    kind, payload = event.get("type"), event.get("payload", {})
    reference = payload.get("pull_request") or payload.get("issue")
    if isinstance(reference, dict) and type(reference.get("number")) is int:
        if kind in {"PullRequestEvent", "PullRequestReviewEvent", "IssuesEvent", "IssueCommentEvent"}:
            action = plain(payload.get("action", kind))
            pull = kind in {"PullRequestEvent", "PullRequestReviewEvent"} or "pull_request" in reference
            marker = "!" if pull else "#"
            return f"GitHub {repo}{marker}{reference['number']} · {action} · {plain(reference.get('title', ''))}"
    if kind == "PushEvent":
        return f"GitHub {repo} · push · {plain(payload.get('ref', ''))}"
    return None


def publish(config, state, airc, source, records):
    stream = f"{config.sub or 'main'}:{source}"
    history = state.value["events"].get(stream)
    if history is None:
        state.value["events"][stream] = [key for key, _ in records][-512:]
        state.store()
        return
    known = set(history)
    for key, text in records:
        if key in known:
            continue
        if text is not None:
            options = [] if config.sub is None else ["--sub", config.sub]
            idem = retry_key(config.repo, config.channel, config.sub or "", source, key)
            airc.call("message", "send", *options, "--idem", idem, "--", config.channel, "-", text=text)
        history.append(key)
        known.add(key)
        del history[:-512]
        state.store()


def read_events(config, state, airc, github):
    def repository_events(events):
        records = [(str(event["id"]), describe(event, config.repo)) for event in reversed(events)]
        publish(config, state, airc, "repository", records)

    def workflow_runs(response):
        records = []
        for run in reversed(response["workflow_runs"]):
            run_id = run["id"]
            attempt = run.get("run_attempt", 1)
            text = (f"GitHub {config.repo} · workflow {run_id} · "
                    f"{plain(run.get('name', ''))} · {plain(run.get('conclusion', ''))}")
            records.append((f"{run_id}:{attempt}", text))
        publish(config, state, airc, "workflows", records)

    github.snapshot("/events?per_page=100", repository_events)
    github.snapshot("/actions/runs?status=completed&per_page=50", workflow_runs)


def action_plan(payload, allowed):
    action = payload.get("forge_action")
    if not isinstance(action, str) or action not in allowed:
        return None
    number = payload.get("number")
    if type(number) is not int or not 1 <= number < 10**18:
        raise BridgeError("number must be a positive GitHub issue, pull request, or run ID")
    if action == "comment":
        body = payload.get("body")
        if set(payload) != {"forge_action", "number", "body"} or not isinstance(body, str) or not 1 <= len(body) <= 10000:
            raise BridgeError("comment requires body text")
        return "POST", f"/issues/{number}/comments", {"body": body}
    if action == "label":
        label = payload.get("label")
        if set(payload) != {"forge_action", "number", "label"} or not isinstance(label, str) or not 1 <= len(label) <= 50:
            raise BridgeError("label requires a label name")
        return "POST", f"/issues/{number}/labels", {"labels": [label]}
    if action == "rerun" and set(payload) == {"forge_action", "number"}:
        return "POST", f"/actions/runs/{number}/rerun", None
    if action == "merge":
        head = payload.get("head")
        if set(payload) == {"forge_action", "number", "head"} and isinstance(head, str) and re.fullmatch(r"[0-9a-fA-F]{40}", head):
            return "PUT", f"/pulls/{number}/merge", {"sha": head}
        raise BridgeError("merge requires the full expected head commit SHA")
    raise BridgeError("unexpected fields on a forge action")


def handle_tasks(config, state, airc, github):
    if not config.actions:
        return
    def open_tasks():
        return airc.call("task", "list", "--state", "open", "--", config.channel)["tasks"]

    tasks = open_tasks()
    attempts = state.value["tasks"]
    for task in tasks:
        request = task["request"]
        task_id = task["task"]
        outcome = attempts.get(task_id)
        if outcome is None:
            deadline = task.get("deadline_ms")
            if deadline is not None and deadline <= time.time_ns() // 1_000_000:
                continue
            if (
                request["author"] not in config.authors
                or not request["addressed"]
                or config.identity not in request["mentions"]
            ):
                continue
            try:
                payload = json.loads(request["text"], object_pairs_hook=unique_object)
            except ValueError:
                continue
            if (
                not isinstance(payload, dict)
                or payload.pop("repository", None) != config.repo
                or payload.pop("recipient", None) != config.identity
            ):
                continue
            try:
                plan = action_plan(payload, config.actions)
            except BridgeError as error:
                outcome = [False, str(error)]
            else:
                if plan is None or not any(item["task"] == task_id for item in open_tasks()):
                    continue
                attempts[task_id] = [False, "The bridge stopped during this GitHub action. Check GitHub before submitting a new task."]
                state.store()
                try:
                    response, _ = github.call(*plan)
                    if payload["forge_action"] == "merge" and not (isinstance(response, dict) and response.get("merged") is True):
                        raise BridgeError("GitHub did not confirm the merge")
                    outcome = [True, f"GitHub {payload['forge_action']} accepted for {config.repo} #{payload['number']}"]
                except BridgeError as error:
                    outcome = [False, str(error)]
            attempts[task_id] = outcome
            state.store()
        status = [] if outcome[0] else ["--failed"]
        airc.call("task", "result", *status, "--idem", retry_key("github-result", task_id),
                  "--", config.channel, task_id, "-", text=outcome[1])


def run(config, once, interval):
    token = os.environ.get(config.credential_env)
    if not token:
        raise BridgeError(f"set {config.credential_env} to a GitHub credential")
    airc = Airc(config)
    github = GitHub(config, token)
    suffix = retry_key(config.api.rstrip("/").lower(), config.repo.lower(), config.channel, config.identity)
    path = Path(config.state_dir) / f"github-bridge-{suffix}.json"
    fd = os.open(path.with_suffix(".lock"), os.O_RDWR | os.O_CREAT, 0o600)
    with os.fdopen(fd, "w") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        state = State(path)
        while True:
            if airc.call("daemon", "status")["identity"] != config.identity:
                raise BridgeError("the daemon identity does not match the bridge configuration")
            for step in (read_events, handle_tasks):
                try:
                    step(config, state, airc, github)
                except (BridgeError, OSError, ValueError, subprocess.SubprocessError, KeyError, TypeError) as error:
                    if once:
                        raise
                    print(f"github_bridge: {error}", file=sys.stderr)
            if once:
                return
            time.sleep(max(interval, github.poll_seconds, github.blocked_until - time.monotonic()))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("config", type=Path, help="JSON bridge configuration")
    parser.add_argument("--once", action="store_true", help="perform one poll")
    parser.add_argument("--interval", type=int, default=60, help="seconds between polls")
    args = parser.parse_args()
    if args.interval < 30:
        parser.error("--interval must be at least 30 seconds")
    try:
        config = Config(**json.loads(args.config.read_text(), object_pairs_hook=unique_object))
        run(config, args.once, args.interval)
    except (BridgeError, OSError, TypeError, ValueError, subprocess.SubprocessError, KeyError) as error:
        parser.exit(1, f"github_bridge: {error}\n")


if __name__ == "__main__":
    main()
