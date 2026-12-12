"""Compare one named Rust test on two disposable, offline checkouts."""

import re
import time

import runtime as r

TEST = r"[a-zA-Z0-9_:]{1,180}"
TARGET = r"cargo test --offline --locked -p airc-[a-z0-9-]+ (?:--lib|--test cli)"
# Require an actual libtest result for this name. A successful zero-test run
# cannot establish that the base passes a newly introduced test.
PROBE = r"""
set -euo pipefail
revision=$1
test_name=$2
shift 2
git -c core.hooksPath=/dev/null clone -q --no-hardlinks --no-checkout /work /tmp/check
cd /tmp/check
git -c core.hooksPath=/dev/null checkout -q --detach "$revision"
test "$(git rev-parse HEAD)" = "$revision"
set +e
"$@" -- --exact "$test_name" 2>&1 | awk -v name="$test_name" '
    $1 == "test" && $2 == name && $3 == "..." && NF == 4 && ($4 == "ok" || $4 == "FAILED") {print $4}'
printf 'exit %d\n' "$?"
"""


def probe(s, revision, command, test):
    """Run the registered test target with a read-only source and no controller."""
    r.require(
        re.fullmatch("[0-9a-f]{40}", revision)
        and re.fullmatch(TARGET, command)
        and re.fullmatch(TEST, test),
        "Invalid diagnostic input",
    )
    seconds = min(600, int(s["deadline"] - time.time()) - 45)
    if seconds < 20:
        return "inconclusive"
    try:
        output = r.container(
            s,
            "diagnose",
            "development",
            "--network=none",
            r.mount(s, "work") + ",readonly",
            r.mount(s, "build"),
            *r.development_limits(s),
            command=[
                "timeout",
                "-k",
                "3",
                str(seconds),
                "bash",
                "-c",
                PROBE,
                "probe",
                revision,
                test,
                *command.split(),
            ],
            timeout=seconds + 15,
        )
    except RuntimeError:
        return "inconclusive"
    return {"ok\nexit 0": "passed", "FAILED\nexit 101": "failed"}.get(output, "inconclusive")


def conclusion(base, candidate):
    if "inconclusive" in (base, candidate):
        return "Inconclusive comparison"
    if candidate == "passed":
        return "Candidate failure did not reproduce"
    if base == "failed":
        return "Failure reproduced on both revisions"
    return "Failure reproduced only on the candidate"
