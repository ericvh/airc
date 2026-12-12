"""Link signed reviews, tested local work and publication receipts."""

import base64
import hashlib
import re
import struct
import time
import zlib

import coordination
import deploy
import runtime as r
from participant import agent, owner, verify
from runtime import locked, require, save, wait_for
from upstream import SHA
from wake import check_grant

TOKEN = r"msg:[0-9a-f]{68}"


def message(s, mid):
    require(isinstance(mid, str) and re.fullmatch(TOKEN, mid), "Invalid message ID")

    def find():
        thread = owner(s, "message", "thread", s["channel"], mid)
        return next((m for m in [thread["root"], *thread["replies"]] if m["id"] == mid), None)

    return wait_for(find, seconds=15)


def review_title(ref, base, head):
    return f"{deploy.PROJECT} branch {ref} base {base} head {head}"


def review(s, report, base, head):
    """Accept a report only for the observed push, signed on the assigned stream."""
    m = message(s, report)
    require(
        m["author"] == s["identity"]
        and m["owner"] == s["owner"]
        and m["kind"] == "chat"
        and m.get("sub") == s["stream"]
        and not m.get("refers_to"),
        "Wrong review origin",
    )
    ref = s["service"]["ref"]
    require(
        m["text"].partition("\n")[0] == review_title(ref, base, head),
        "Review does not describe the verified push",
    )
    return {
        "repository": deploy.PROJECT,
        "branch": ref,
        "base": base,
        "head": head,
        "reviewer": s["identity"],
        "report": report,
    }


def handoffs(s, reports, mirror):
    """The agent discovers reports. The host verifies identifiers only after the agent acts."""
    require(isinstance(reports, list) and len(reports) <= 32, "Invalid report list")
    output = []
    for mid in dict.fromkeys(reports):
        m = message(s, mid)
        require(
            m["author"] in s["service"]["watch_authors"]
            and m["owner"] == s["owner"]
            and m["kind"] == "chat"
            and m.get("sub") == s["stream"]
            and not m.get("refers_to"),
            "No verified report for this stream",
        )
        match = re.fullmatch(
            rf'{re.escape(deploy.PROJECT)} branch (?:master|"master") base ({SHA}) head ({SHA})',
            m["text"].partition("\n")[0],
        )
        require(match, "Missing push range")
        base, tip = match.groups()
        require(
            mirror.contains(s["base"], tip) and mirror.contains(tip, base),
            "Review outside master history",
        )
        output.append(
            {
                "repository": deploy.PROJECT,
                "branch": "master",
                "base": base,
                "head": tip,
                "report": mid,
                "reviewer": m["author"],
            }
        )
    return output


def active(d, s):
    return (
        not (d / "cancel").exists()
        and not r.paused(d, s)
        and time.time() < min(s["service"]["end"], s["deadline"], s["run_deadline"])
    )


def permitted(d, s):
    require(active(d, s), "Work cancelled or expired")
    verify(s, directory=d)
    check_grant(s)
    require(active(d, s), "Work cancelled or expired")


def receipts(d, s):
    """Retry only the same idempotent receipt. This path never pushes."""
    item = s["service"]["publication"]
    require(s["delivery"] == "verified", "Unconfirmed publication")
    for link in item["reviews"]:
        if link.get("receipt"):
            continue
        permitted(d, s)
        mid = link["report"]
        key = hashlib.sha256((s["uid"] + mid + item["commit"]).encode()).hexdigest()[:32]
        text = (
            f"Published {deploy.PROJECT}@{item['commit']} on master. Please recheck this finding."
        )
        result = agent(
            s,
            "message",
            "send",
            s["channel"],
            text,
            "--sub",
            s["stream"],
            "--reply-to",
            mid,
            "--mention",
            link["reviewer"],
            "--idem",
            key,
        )
        m = message(s, result["id"])
        require(
            m["author"] == s["identity"]
            and m["owner"] == s["owner"]
            and m["refers_to"] == mid
            and m.get("sub") == s["stream"]
            and m["text"] == text,
            "Receipt not verified",
        )
        link["receipt"] = m["id"]
        s["service"].setdefault("rechecks", {})[m["id"]] = {
            "report": mid,
            "commit": item["commit"],
            "reviewer": link["reviewer"],
            "response": None,
        }
        save(d, s)
    if item.get("lease_request"):
        permitted(d, s)
        coordination.release(s, item)
    item["complete"] = True
    history = s["service"].get("publications", [])
    if history and history[-1]["commit"] == item["commit"]:
        history[-1] = item
    s["service"]["receipt"] = item["commit"]
    save(d, s)


def reconcile(d, s, mirror):
    item = s["service"].get("publication")
    if not item or item.get("complete"):
        return
    if s.get("delivery") == "pending":
        tip = mirror.observe()
        require(
            mirror.contains(tip, item["commit"]),
            "Uncertain publication. Check remote history before continuing",
        )
        item["finished_at"] = time.time()
        s["delivery"] = "verified"
        save(d, s)
    receipts(d, s)


def publish(d, s, mirror, outcome):
    require(
        s.get("push_approved") and s.get("push_target") == "master" and not s["fixture"],
        "No publication grant",
    )
    require(s.get("delivery") != "pending", "Unresolved prior delivery")
    head, data = deploy.publication(s)
    require(head == outcome["head"] and outcome["checks"], "Missing tested commit")
    reports = handoffs(s, outcome.get("reports", []), mirror)
    require(not s["service"]["watch_authors"] or reports, "No signed repair handoff")
    item = {
        "commit": head,
        "base": s["base"],
        "branch": "master",
        "agent_reported_checks": outcome["checks"],
        "reviews": reports,
    }
    if s["service"].get("publication_contract"):
        slot = coordination.current(s)
        if not slot or slot["deadline_ms"] < time.time() * 1000 + 30000:
            return False
        item.update(lease_request=slot["request"], fence=slot["counter"])
    with locked(d.parent / ".publish-master", wait=True, active=lambda: active(d, s)):
        permitted(d, s)
        if mirror.observe() != s["base"]:
            return False
        permitted(d, s)
        if "fence" in item:
            if not coordination.verify(s, item["fence"]):
                return False
            require(active(d, s), "Cancelled before publication")
        item["started_at"] = time.time()
        s["service"].setdefault("publications", []).append(item)
        s["service"]["publication"] = item
        s.update(delivery="pending", commit=head)
        save(d, s)
        require(active(d, s), "Work cancelled or expired")
        try:
            deploy.push(s, head, data)
        except deploy.BaseMoved:
            s.update(delivery="stale")
            item.update(complete=True, stale=True, finished_at=time.time())
            save(d, s)
            return False
        except (RuntimeError, OSError):
            # Drop the publication lock before a remote read or message delivery.
            pass
        else:
            item["finished_at"] = time.time()
            s["delivery"] = "verified"
            save(d, s)
    reconcile(d, s, mirror)
    return True


def validate_png(raw):
    """Accept a bounded, metadata-free RGB(A) render from the offline worker."""
    require(0 < len(raw) <= 4 * 1024**2 and raw.startswith(b"\x89PNG\r\n\x1a\n"), "Expected PNG")
    pos = 8
    compressed = bytearray()
    while pos + 12 <= len(raw):
        size = int.from_bytes(raw[pos : pos + 4], "big")
        kind = raw[pos + 4 : pos + 8]
        end = pos + 8 + size
        require(
            end + 4 <= len(raw)
            and zlib.crc32(raw[pos + 4 : end]) == int.from_bytes(raw[end : end + 4], "big"),
            "Invalid PNG checksum",
        )
        data = raw[pos + 8 : end]
        if pos == 8:
            require(kind == b"IHDR" and size == 13, "Invalid PNG header")
            width, height, depth, color, method, filtering, interlace = struct.unpack(
                ">IIBBBBB", data
            )
            require(
                0 < width <= 4096
                and 0 < height <= 4096
                and depth == 8
                and color in (2, 6)
                and not (method or filtering or interlace),
                "Unsupported PNG format",
            )
            stride = 1 + width * (4 if color == 6 else 3)
        elif kind == b"IDAT":
            compressed.extend(data)
        elif kind == b"IEND" and not size and end + 4 == len(raw):
            decoder = zlib.decompressobj()
            try:
                pixels = decoder.decompress(compressed, stride * height + 1)
            except zlib.error:
                raise RuntimeError("Invalid PNG data") from None
            require(
                decoder.eof
                and not decoder.unused_data
                and len(pixels) == stride * height
                and all(f <= 4 for f in pixels[::stride]),
                "Invalid PNG rows",
            )
            return
        else:
            raise RuntimeError("Unexpected PNG chunk")
        pos = end + 4
    raise RuntimeError("Incomplete PNG")


def worker_png(s):
    encoded = r.worker(
        s,
        "python3",
        "-I",
        "-c",
        """
import base64, os, stat
fd = os.open('/tmp/airc-screenshot.png', os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
info = os.fstat(fd)
if not stat.S_ISREG(info.st_mode) or info.st_uid != os.getuid() or info.st_size > 4194304:
    raise SystemExit(1)
with os.fdopen(fd, 'rb') as source:
    print(base64.b64encode(source.read(4194305)).decode())
""",
    )
    raw = base64.b64decode(encoded, validate=True)
    validate_png(raw)
    return raw
