#!/usr/bin/env python3
"""Join Cucumber's actual step usages to the original Rust matcher strings."""

import argparse
from collections import Counter, defaultdict
import json
from pathlib import Path
import posixpath
import re
import subprocess


ROOT = Path(__file__).resolve().parent.parent
STEP_START = re.compile(r"#\[(?:cucumber::)?(?:given|when|then)\s*\(")
STEP = re.compile(
    r'#\[(?:cucumber::)?(?P<phase>given|when|then)\s*\(\s*'
    r'(?:(?P<form>regex|expr)\s*=\s*)?'
    r'(?P<string>r(?P<hash>#*)".*?"(?P=hash)|"(?:\\.|[^"\\])*")\s*,?\s*\)\s*\]',
    re.S,
)
BINDING = re.compile(r"^[ \t]*(?:pub(?:\([^\n)]*\))?\s+)?(?:async\s+)?fn\s+(\w+)", re.M)
DELIBERATE_UNDEFINED = (
    "crates/testing/tests/features/undefined/undefined.feature",
    '"the count is doubled"',
)


def relative(path):
    """Normalize a path reported from another checkout or host."""
    normalized = path.replace("\\", "/")
    if normalized.startswith("crates/"):
        return normalized
    _, marker, workspace_path = normalized.rpartition("/crates/")
    if not marker:
        raise ValueError(f"path outside the crate tree: {path!r}")
    return f"crates/{workspace_path}"


def sources(revision):
    if revision is None:
        files = subprocess.check_output(
            ["rg", "--files", "crates", "-g", "*.rs"], cwd=ROOT, encoding="utf-8"
        )
        for file in sorted(files.splitlines()):
            yield file, (ROOT / file).read_text(encoding="utf-8")
        return

    matches = subprocess.check_output(
        ["git", "grep", "-l", "-E", r"#\[(cucumber::)?(given|when|then)[[:space:]]*\(",
         revision, "--", "crates"], cwd=ROOT, encoding="utf-8"
    )
    for match in matches.splitlines():
        file = match.split(":", 1)[1]
        if file.endswith(".rs"):
            yield file, subprocess.check_output(
                ["git", "show", f"{revision}:{file}"], cwd=ROOT, encoding="utf-8"
            )


def definitions(revision, excluded):
    definitions = {}
    for file, source in sources(revision):
        crate = file.split("/")[1]
        if crate in excluded:
            continue
        matches = list(STEP.finditer(source))
        if len(matches) != len(STEP_START.findall(source)):
            raise ValueError(f"{file} has a step attribute that the inventory cannot read")
        for match in matches:
            line = source.count("\n", 0, match.start()) + 1
            phase = match["phase"].title()
            raw = match["string"]
            pattern = raw[raw.index('"') + 1:raw.rindex('"')] if raw.startswith("r") else json.loads(raw)
            binding = BINDING.search(source, match.end())
            if binding is None:
                raise ValueError(f"{file}:{line} has no binding")
            column = match.start() - source.rfind("\n", 0, match.start())
            key = (phase, file, line, column)
            definitions[key] = {
                "crate": crate,
                "phase": phase,
                "path": file,
                "catalog_path": posixpath.relpath(file, f"crates/{crate}/tests/features"),
                "line": line,
                "column": column,
                "binding": binding[1],
                "matcher": pattern,
                "matcher_kind": match["form"] or "literal",
            }
    return definitions


def read_report(report, definitions, excluded):
    runners = {}
    usages = defaultdict(set)
    issues = []
    for row in report.read_text(encoding="utf-8").splitlines():
        prefix, runner, kind, phase, path, line, column, *detail = row.split("\t")
        if prefix != "AIRC_STEP":
            raise ValueError(f"invalid report row: {row!r}")
        file = relative(path)
        if file.split("/")[1] in excluded:
            continue
        if kind in ("ambiguous", "undefined", "unavailable"):
            location = (file, int(line), int(column))
            deliberate = kind == "undefined" and (file, detail[0]) == DELIBERATE_UNDEFINED
            issues.append({"runner": runner, "phase": phase, "kind": kind, "location": location,
                           "detail": detail, "deliberate": deliberate})
            continue
        key = (phase, file, int(line), int(column))
        if key not in definitions:
            raise ValueError(f"{runner} reports a binding absent from the source inventory: {key}")
        if kind == "definition":
            if key in runners and runners[key] != runner:
                raise ValueError(f"binding registered by two distinct runners: {key}")
            runners[key] = runner
        elif kind == "use":
            feature, use_line, use_column = detail
            usages[key].add((relative(feature), int(use_line), int(use_column)))
        else:
            raise ValueError(f"unknown report kind: {kind}")

    for key, definition in definitions.items():
        uses = sorted(usages[key])
        definition.update(
            runner=runners.get(key),
            authored_uses=len(uses),
            feature_count=len({file for file, _, _ in uses}),
            locations=uses,
        )
    return issues


def summary(bindings):
    counts = Counter(binding["authored_uses"] for binding in bindings if binding["runner"])
    return {
        "registrations": len(bindings),
        "distinct_matchers": len({binding["matcher"] for binding in bindings}),
        "zero_uses": counts[0],
        "one_use": counts[1],
        "uncompiled": sum(binding["runner"] is None for binding in bindings),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("report", type=Path, help="TSV output of cargo xtask step-usage")
    parser.add_argument("--revision", help="source revision for the matcher strings")
    parser.add_argument("--exclude-crate", action="append", default=[])
    args = parser.parse_args()

    bindings = definitions(args.revision, set(args.exclude_crate))
    issues = read_report(args.report, bindings, set(args.exclude_crate))
    by_crate = defaultdict(list)
    by_runner = defaultdict(list)
    for binding in bindings.values():
        by_crate[binding["crate"]].append(binding)
        if binding["runner"] is not None:
            by_runner[binding["runner"]].append(binding)
    print(json.dumps({
        "workspace": summary(list(bindings.values())),
        "crates": {crate: summary(rows) for crate, rows in sorted(by_crate.items())},
        "runners": {runner: summary(rows) for runner, rows in sorted(by_runner.items())},
        "issues": issues,
        "bindings": list(bindings.values()),
    }, indent=2))
    return int(any(not issue["deliberate"] and issue["kind"] != "unavailable" for issue in issues))


if __name__ == "__main__":
    raise SystemExit(main())
