#!/usr/bin/env python3
"""Export a private, offline AiRC preview index from committed Git objects."""

import argparse
import datetime
import json
import os
from pathlib import Path
import re
import subprocess
from urllib.parse import urlsplit


def git(*args):
    return subprocess.check_output(
        ["git", "--no-pager", "--no-replace-objects", "-c", "core.fsmonitor=false",
         "-c", "log.showSignature=false", *args],
        env=dict(os.environ, GIT_NO_LAZY_FETCH="1", GIT_ALLOW_PROTOCOL="",
                 GIT_TERMINAL_PROMPT="0", GIT_OPTIONAL_LOCKS="0"),
    )


def resolve(ref):
    oid = git("rev-parse", "--verify", "--end-of-options", ref + "^{commit}").decode().strip()
    if not re.fullmatch("[a-f0-9]{40}", oid):
        raise ValueError("Expected a SHA-1 commit")
    return oid


def files(oid, blobs, remaining):
    tree = {}
    for record in git("ls-tree", "-rlz", oid).split(b"\0"):
        if not record:
            continue
        details, name = record.split(b"\t", 1)
        mode, kind, blob, size = details.split()
        if mode not in (b"100644", b"100755") or kind != b"blob":
            continue
        path = name.decode("utf-8", "replace")
        if path.encode() != name:
            continue
        digest = blob.decode()
        if digest not in blobs:
            if int(size) > 512 * 1024 or int(size) > remaining[0]:
                blobs[digest] = None
            else:
                data = git("cat-file", "blob", digest)
                try:
                    text = None if b"\0" in data else data.decode("utf-8")
                except UnicodeDecodeError:
                    text = None
                blobs[digest] = text
                remaining[0] -= len(data)
        tree[path] = digest
    return tree


def snapshot(args):
    origin = urlsplit(args.project)
    if (origin.scheme not in ("http", "https") or not origin.hostname or
            origin.username is not None or origin.query or origin.fragment):
        raise ValueError("Use a repository web URL without credentials, query or fragment")
    default = resolve("refs/remotes/origin/" + args.default) if git(
        "for-each-ref", "--format=%(refname)", "refs/remotes/origin/" + args.default
    ).strip() else resolve("refs/heads/" + args.default)
    revisions = {default: None, **{resolve(ref): None for ref in args.revision}}
    blobs, remaining = {}, [20 << 20]
    trees = {oid: files(oid, blobs, remaining) for oid in revisions}
    branches = {}
    shallow = git("rev-parse", "--is-shallow-repository").strip() == b"true"
    for record in git("for-each-ref", "--format=%(objectname) %(refname)",
                      "refs/heads", "refs/remotes/origin").decode().splitlines():
        tip, name = record.split(" ", 1)
        name = name.removeprefix("refs/remotes/origin/").removeprefix("refs/heads/")
        if name == "HEAD":
            continue
        info = {"tip": tip}
        if not shallow:
            ahead, behind = git("rev-list", "--left-right", "--count", tip + "..." + default).split()
            info.update(ahead=int(ahead), behind=int(behind))
        branches[name] = info
    commits = {}
    recent = git("rev-list", "--max-count=100", default).decode().splitlines()
    for oid in dict.fromkeys([*revisions, *recent, *(entry["tip"] for entry in branches.values())]):
        date, author, subject = git("show", "-s", "--format=%aI%x00%an%x00%s", oid).decode(
            "utf-8", "replace").rstrip("\n").split("\0", 2)
        info = {"author": author, "date": date, "subject": subject}
        if not shallow and len(git("rev-list", "--parents", "-1", oid).split()) <= 2:
            rows = git("diff-tree", "--root", "--no-commit-id", "--no-ext-diff",
                       "--no-textconv", "-r", "--numstat", "--no-renames", oid).splitlines()
            stats = [line.split(b"\t", 2)[:2] for line in rows]
            info["files"] = len(rows)
            if all(a.isdigit() and d.isdigit() for a, d in stats):
                info.update(added=sum(int(a) for a, _ in stats),
                            removed=sum(int(d) for _, d in stats))
        commits[oid] = info
    # Check abbreviations against every local object, even outside this export.
    for oid, info in commits.items():
        info["unique"] = len(git("rev-parse", "--short=7", oid).strip())
    tickets = json.loads(args.tickets.read_text()) if args.tickets else {}
    return dict(version=1, project=args.project.rstrip("/"), provider=args.provider,
                captured=datetime.datetime.now(datetime.timezone.utc).isoformat(timespec="seconds"),
                default=args.default, revision=default, trees=trees, blobs=blobs,
                commits=commits, branches=branches, tickets=tickets)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("project", help="Repository web URL from your channel forge")
    parser.add_argument("--provider", choices=["github", "gitlab"], default="github")
    parser.add_argument("--default", required=True, help="Default branch name")
    parser.add_argument("--revision", action="append", default=[], help="Also include files at this commit")
    parser.add_argument("--tickets", type=Path, help="Local JSON with issue and change request summaries")
    parser.add_argument("--output", type=Path, required=True, help="A new private file outside the repository")
    args = parser.parse_args()
    data = json.dumps(snapshot(args), ensure_ascii=False).encode()
    if len(data) > 32 << 20:
        parser.error("Index exceeds 32 MiB. Export fewer revisions.")
    with os.fdopen(os.open(args.output, os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o600), "wb") as out:
        out.write(data)


if __name__ == "__main__":
    main()
