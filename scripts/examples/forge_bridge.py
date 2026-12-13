#!/usr/bin/env python3
"""Poll one GitHub or GitLab repository and handle explicitly authorized AiRC tasks."""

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
from urllib.parse import quote, urlsplit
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


def normalized_api(value):
    base = urlsplit(value)
    return f"{base.scheme}://{base.netloc.lower()}{base.path.rstrip('/')}"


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
    api: str | None = None
    credential_env: str | None = None
    provider: str = "github"
    authors: tuple = ()
    actions: tuple = ()

    def __post_init__(self):
        if self.provider not in {"github", "gitlab"}:
            raise BridgeError("provider must be github or gitlab")
        gitlab = self.provider == "gitlab"
        if self.api is None:
            object.__setattr__(self, "api", "https://gitlab.com/api/v4" if gitlab else "https://api.github.com")
        if self.credential_env is None:
            object.__setattr__(self, "credential_env", "GITLAB_TOKEN" if gitlab else "GITHUB_TOKEN")
        parts = self.repo.split("/")
        if len(parts) < 2 or (not gitlab and len(parts) != 2) or any(
            part in {"", ".", ".."} or not re.fullmatch(r"[A-Za-z0-9_.-]+", part)
            for part in parts
        ):
            raise BridgeError("repo must be an owner or group path and repository name")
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


class ForgeClient:
    def __init__(self, config, token):
        self.name = "GitLab" if config.provider == "gitlab" else "GitHub"
        api = config.api.rstrip("/")
        self.headers = {"Accept": "application/json"}
        if config.provider == "gitlab":
            self.base = f"{api}/projects/{quote(config.repo, safe='')}"
            self.headers["PRIVATE-TOKEN"] = token
        else:
            self.base = f"{api}/repos/{config.repo}"
            self.headers.update({
                "Accept": "application/vnd.github+json",
                "Authorization": f"Bearer {token}",
                "X-GitHub-Api-Version": "2026-03-10",
            })
        self.opener = build_opener(NoRedirect())
        self.etags = {}
        self.poll_seconds = 0
        self.blocked_until = 0

    def ready(self):
        return time.monotonic() >= self.blocked_until

    def call(self, method, path, data=None):
        if not self.ready():
            raise BridgeError(f"waiting for the {self.name} rate-limit window")
        headers = self.headers.copy()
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
                    raise BridgeError(f"{self.name} response exceeded the local limit")
                result = json.loads(payload) if payload else None
                self.observe_headers(response.headers)
                return result, response.headers.get("ETag")
        except HTTPError as error:
            self.observe_headers(error.headers)
            if error.code == 304 and method == "GET":
                return None, self.etags.get(path)
            if error.code in {403, 429}:
                seconds = error.headers.get("Retry-After")
                reset = error.headers.get("X-RateLimit-Reset") or error.headers.get("RateLimit-Reset")
                try:
                    wait = float(seconds) if seconds is not None else float(reset) - time.time()
                except (TypeError, ValueError):
                    try:
                        wait = parsedate_to_datetime(seconds).timestamp() - time.time()
                    except (TypeError, ValueError):
                        wait = 60
                self.blocked_until = time.monotonic() + max(1, wait)
            raise BridgeError(f"{self.name} returned HTTP {error.code}") from None
        except (URLError, OSError, ValueError) as error:
            raise BridgeError(f"{self.name} request did not complete with a readable response") from error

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
        excluded = {config.credential_env, "GITHUB_TOKEN", "GITLAB_TOKEN"}
        self.environment = {key: value for key, value in os.environ.items() if key not in excluded}

    def call(self, *args, text=None):
        result = subprocess.run(
            [*self.prefix, *args], input=text or "", text=True, capture_output=True,
            timeout=35, env=self.environment,
        )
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
                raise BridgeError("unsupported forge bridge state version")
            events, tasks = self.value.get("events"), self.value.get("tasks")
            if (
                not isinstance(events, dict) or not isinstance(tasks, dict)
                or any(not isinstance(keys, list) or any(not isinstance(key, str) for key in keys)
                       for keys in events.values())
                or any(not isinstance(item, list) or len(item) != 2
                       or type(item[0]) is not bool or not isinstance(item[1], str)
                       for item in tasks.values())
            ):
                raise BridgeError("malformed forge bridge state")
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


def describe_github(event, repo):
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
            route = () if config.provider == "github" else ("gitlab", normalized_api(config.api))
            idem = retry_key(*route, config.repo, config.channel, config.sub or "", source, key)
            airc.call("message", "send", *options, "--idem", idem, "--", config.channel, "-", text=text)
        history.append(key)
        known.add(key)
        del history[:-512]
        state.store()


def read_github_events(config, state, airc, forge):
    def repository_events(events):
        records = [(str(event["id"]), describe_github(event, config.repo)) for event in reversed(events)]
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

    forge.snapshot("/events?per_page=100", repository_events)
    forge.snapshot("/actions/runs?status=completed&per_page=50", workflow_runs)


def describe_gitlab(event, repo):
    fields = event.get("push_data")
    if isinstance(fields, dict):
        return f"GitLab {repo} · push · {plain(fields.get('ref', ''))}"
    kind = event.get("target_type")
    number = event.get("target_iid")
    if kind == "Note":
        note = event.get("note", {})
        kind = note.get("noteable_type")
        number = note.get("noteable_iid")
    if kind in {"Issue", "MergeRequest"} and type(number) is int:
        marker = "!" if kind == "MergeRequest" else "#"
        return (f"GitLab {repo}{marker}{number} · {plain(event.get('action_name', ''))}"
                f" · {plain(event.get('target_title', ''))}")
    return None


def read_gitlab_events(config, state, airc, forge):
    def project_events(events):
        records = [(str(event["id"]), describe_gitlab(event, config.repo)) for event in reversed(events)]
        publish(config, state, airc, "project", records)

    def pipelines(items):
        complete = {"success", "failed", "canceled", "skipped"}
        records = []
        for item in reversed(items):
            status = item["status"]
            if status not in complete:
                continue
            pipeline_id = item["id"]
            ref = plain(item.get("ref", ""))
            key = f"{pipeline_id}:{item.get('updated_at', '')}:{status}"
            records.append((key, f"GitLab {config.repo} · pipeline {pipeline_id} · {ref} · {status}"))
        publish(config, state, airc, "pipelines", records)

    forge.snapshot("/events?per_page=100", project_events)
    forge.snapshot("/pipelines?order_by=updated_at&sort=desc&per_page=50", pipelines)


def action_plan(payload, allowed, provider="github"):
    action = payload.get("forge_action")
    if not isinstance(action, str) or action not in allowed:
        return None
    number = payload.get("number")
    if type(number) is not int or not 1 <= number < 10**18:
        raise BridgeError("number must be a positive issue, request, or CI ID")
    gitlab = provider == "gitlab"
    fields = {"forge_action", "number"}
    if action in {"comment", "label"} and gitlab:
        target = payload.get("target")
        fields.add("target")
        if target not in ("issue", "merge_request"):
            raise BridgeError("GitLab comments and labels require an issue or merge_request target")
        route = "issues" if target == "issue" else "merge_requests"
    else:
        route = "issues"
    if action == "comment":
        body = payload.get("body")
        if set(payload) != fields | {"body"} or not isinstance(body, str) or not 1 <= len(body) <= 10000:
            raise BridgeError("comment requires body text")
        endpoint = "notes" if gitlab else "comments"
        return "POST", f"/{route}/{number}/{endpoint}", {"body": body}
    if action == "label":
        label = payload.get("label")
        if set(payload) != fields | {"label"} or not isinstance(label, str) or not 1 <= len(label) <= 50:
            raise BridgeError("label requires a label name")
        if gitlab:
            if "," in label:
                raise BridgeError("one GitLab label name is required")
            return "PUT", f"/{route}/{number}", {"add_labels": label}
        return "POST", f"/{route}/{number}/labels", {"labels": [label]}
    if action == "rerun" and set(payload) == fields:
        path = f"/pipelines/{number}/retry" if gitlab else f"/actions/runs/{number}/rerun"
        return "POST", path, None
    if action == "merge":
        head = payload.get("head")
        length_ok = isinstance(head, str) and (len(head) == 40 or gitlab and len(head) == 64)
        if set(payload) == fields | {"head"} and length_ok and re.fullmatch(r"[0-9a-fA-F]+", head):
            route = "merge_requests" if gitlab else "pulls"
            return "PUT", f"/{route}/{number}/merge", {"sha": head}
        raise BridgeError("merge requires the full expected head commit SHA")
    raise BridgeError("unexpected fields on a forge action")


def targets_bridge(payload, config):
    if not isinstance(payload, dict):
        return False
    if payload.pop("repository", None) != config.repo or payload.pop("recipient", None) != config.identity:
        return False
    expected_api = normalized_api(config.api)
    legacy_public_github = config.provider == "github" and expected_api == "https://api.github.com"
    provider = payload.pop("provider", "github" if legacy_public_github else None)
    api = payload.pop("api", "https://api.github.com" if legacy_public_github else None)
    if not isinstance(api, str) or "?" in api or "#" in api:
        return False
    try:
        return normalized_api(api) == expected_api and provider == config.provider
    except ValueError:
        return False


def handle_tasks(config, state, airc, forge):
    if not config.actions:
        return
    def open_tasks():
        return airc.call("task", "list", "--state", "open", "--", config.channel)["tasks"]

    tasks = open_tasks()
    attempts = state.value["tasks"]
    name = "GitLab" if config.provider == "gitlab" else "GitHub"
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
                # API version 2 leaves out `addressed` when false and
                # `mentions` when empty.
                or not request.get("addressed", False)
                or config.identity not in request.get("mentions", [])
            ):
                continue
            try:
                payload = json.loads(request["text"], object_pairs_hook=unique_object)
            except ValueError:
                continue
            if not targets_bridge(payload, config):
                continue
            try:
                plan = action_plan(payload, config.actions, config.provider)
            except BridgeError as error:
                outcome = [False, str(error)]
            else:
                if plan is None or not forge.ready() or not any(item["task"] == task_id for item in open_tasks()):
                    continue
                attempts[task_id] = [False, f"The bridge stopped during this {name} action. Check {name} before submitting a new task."]
                state.store()
                try:
                    response, _ = forge.call(*plan)
                    if payload["forge_action"] == "merge":
                        confirmed = isinstance(response, dict) and (
                            response.get("state") == "merged" if config.provider == "gitlab"
                            else response.get("merged") is True
                        )
                        if not confirmed:
                            raise BridgeError(f"{name} did not confirm the merge")
                    number = payload["number"]
                    if payload["forge_action"] == "rerun":
                        reference = f"{config.repo} · CI run {number}"
                    else:
                        change_request = payload["forge_action"] == "merge" or payload.get("target") == "merge_request"
                        marker = "!" if change_request else "#"
                        reference = f"{config.repo}{marker}{number}"
                    outcome = [True, f"{name} {payload['forge_action']} accepted for {reference}"]
                except BridgeError as error:
                    outcome = [False, str(error)]
            attempts[task_id] = outcome
            state.store()
        status = [] if outcome[0] else ["--failed"]
        airc.call("task", "result", *status, "--idem", retry_key(f"{config.provider}-result", task_id),
                  "--", config.channel, task_id, "-", text=outcome[1])


def run(config, once, interval):
    token = os.environ.get(config.credential_env)
    if not token:
        raise BridgeError(f"set {config.credential_env} to a forge credential")
    airc = Airc(config)
    forge = ForgeClient(config, token)
    read_events = read_gitlab_events if config.provider == "gitlab" else read_github_events
    api_scope = config.api.rstrip("/").lower() if config.provider == "github" else normalized_api(config.api)
    suffix = retry_key(api_scope, config.repo.lower(), config.channel, config.identity)
    path = Path(config.state_dir) / f"{config.provider}-bridge-{suffix}.json"
    fd = os.open(path.with_suffix(".lock"), os.O_RDWR | os.O_CREAT, 0o600)
    with os.fdopen(fd, "w") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        state = State(path)
        while True:
            try:
                current = airc.call("daemon", "status")["identity"]
            except (BridgeError, OSError, ValueError, subprocess.SubprocessError, KeyError) as error:
                if once:
                    raise
                print(f"forge_bridge: {error}", file=sys.stderr)
                time.sleep(interval)
                continue
            if current != config.identity:
                raise BridgeError("the daemon identity does not match the bridge configuration")
            for step in (read_events, handle_tasks):
                try:
                    step(config, state, airc, forge)
                except (BridgeError, OSError, ValueError, subprocess.SubprocessError, KeyError, TypeError) as error:
                    if once:
                        raise
                    print(f"forge_bridge: {error}", file=sys.stderr)
            if once:
                return
            time.sleep(max(interval, forge.poll_seconds, forge.blocked_until - time.monotonic()))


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
        parser.exit(1, f"forge_bridge: {error}\n")


if __name__ == "__main__":
    main()
