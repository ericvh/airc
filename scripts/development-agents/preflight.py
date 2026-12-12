"""Budget checks and offline Cargo inputs for the approved public revision."""

import base64
import hashlib
import json
import re
import shutil
import time
import tomllib
from pathlib import Path

import workspace
from participant import check_disk
from runtime import coding, locked, require, worker

INDEX = "index.crates.io-1949cf8c6b5b557f"
# The installed zipapp can be replaced while a trial is running. Keep the
# same helper for normal turns and later pressure recovery, even on old images.
WORKSPACE_COMMAND = ("python3", "-I", "-c", workspace.__loader__.get_source("workspace"))
METADATA = "cargo metadata --offline --locked --format-version 1 --filter-platform \"$(rustc -vV | sed -n 's/^host: //p')\" >/dev/null"


class Unavailable(RuntimeError):
    """An input is missing. Do not spend a model turn retrying it."""


def paths(package):
    name = package["name"]
    version = package["version"]
    require(
        re.fullmatch("[A-Za-z0-9_-]{1,64}", name)
        and re.fullmatch("[0-9][A-Za-z0-9.+_-]{0,100}", version),
        "Invalid locked package",
    )
    n = name.lower()
    prefix = str(len(n)) if len(n) < 3 else "3/" + n[0] if len(n) == 3 else n[:2] + "/" + n[2:4]
    return f"cache/{INDEX}/{name}-{version}.crate", f"index/{INDEX}/.cache/{prefix}/{n}"


def verified_files(root, package):
    crate, index = paths(package)
    files = {}
    for name in (crate, index):
        path = root / name
        if path.resolve() != path or not path.is_file() or path.stat().st_size > 32 * 1024**2:
            raise Unavailable("locked dependency missing from local Cargo cache")
        files[name] = path.read_bytes()
    require(
        hashlib.sha256(files[crate]).hexdigest() == package["checksum"], "Package checksum mismatch"
    )
    chunks = files[index].split(b"\0")
    version = package["version"].encode()
    require(version in chunks[:-1], "Missing locked version")
    entry = json.loads(chunks[chunks.index(version) + 1])
    require(
        entry["name"] == package["name"]
        and entry["vers"] == package["version"]
        and entry["cksum"] == package["checksum"],
        "Index does not match lockfile",
    )
    return files


INSTALL = r"""
import sys, json, os, base64, tempfile
from pathlib import Path
root=Path('/build/cargo/registry')
for name,blob in json.load(sys.stdin).items():
    target=root/name
    if target.resolve()!=target or not target.is_relative_to(root): raise ValueError()
    target.parent.mkdir(parents=True,exist_ok=True)
    with tempfile.NamedTemporaryFile(dir=target.parent,delete=False) as out:
        out.write(base64.b64decode(blob,validate=True))
    os.replace(out.name,target)
"""


def refill(s, lock):
    # The worker never receives the host cache, its configuration or a network route.
    packages = tomllib.loads(lock)["package"]
    packages = [
        p
        for p in packages
        if p.get("source") == "registry+https://github.com/rust-lang/crates.io-index"
    ]
    manifest = {paths(p)[0]: p for p in packages}
    missing = worker(
        s,
        "python3",
        "-I",
        "-c",
        "import json,sys,pathlib; root=pathlib.Path('/build/cargo/registry'); print(json.dumps([n for n,i in json.load(sys.stdin) if not (root/n).is_file() or not (root/i).is_file()]))",
        data=json.dumps([paths(p) for p in packages]).encode(),
    )
    files = {}
    total = 0
    for name in json.loads(missing):
        try:
            pair = verified_files(Path.home() / ".cargo/registry", manifest[name])
        except Unavailable:
            # Cargo.lock includes foreign platform dependencies. Let the target
            # metadata probe decide whether this particular pair was required.
            continue
        total += sum(map(len, pair.values()))
        if total > 96 * 1024**2:
            raise Unavailable("Rebuild the dependency image")
        files.update(pair)
    if files:
        worker(
            s,
            "python3",
            "-I",
            "-c",
            INSTALL,
            data=json.dumps({k: base64.b64encode(v).decode() for k, v in files.items()}).encode(),
            timeout=90,
        )


def headroom(directory, s):
    host = shutil.disk_usage(directory).free // 1048576
    vm = int(worker(s, "df", "-Pm", "/build").splitlines()[-1].split()[3])
    s["service"].update(host_free_mib=host, docker_free_mib=vm)
    return host >= 10240 and vm >= 6144


def space(directory, s):
    """Serialize idle cache recovery across roles while Docker returns space to the host."""
    if headroom(directory, s):
        return
    o = s["service"]
    if coding(s) and not o.get("in_turn") and time.time() >= o.get("trim_after", 0):
        shared = directory.parent / ".disk-pressure"
        try:
            with locked(shared):
                stamp = shared / "last-trim"
                if headroom(directory, s):
                    return
                if not stamp.exists() or time.time() - stamp.stat().st_mtime >= 45:
                    result = worker(s, *WORKSPACE_COMMAND, "--pressure", timeout=60)
                    if result.isdecimal():
                        stamp.touch()
                        o["trim_after"] = time.time() + 600
                        if headroom(directory, s):
                            return
        except BlockingIOError:
            pass
    raise Unavailable("Low host or Docker disk")


def check(directory, s, lock):
    space(directory, s)
    try:
        check_disk(s)
    except RuntimeError:
        if s.get("disk_blocker"):
            raise Unavailable("Workspace disk limit") from None
        raise
    if not coding(s):
        return
    try:
        worker(s, "sh", "-ec", METADATA, timeout=90)
    except RuntimeError:
        refill(s, lock)
        try:
            worker(s, "sh", "-ec", METADATA, timeout=90)
        except RuntimeError:
            raise Unavailable("Offline Cargo inputs unavailable") from None
