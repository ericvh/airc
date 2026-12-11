"""Measure one AiRC crate using the repository's own step parser. Run at the root."""
import argparse
import json
from pathlib import Path
import re
import runpy
import subprocess


def git(*args):
    return subprocess.check_output(["git", *args], text=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("crate", help="directory name under crates/")
    parser.add_argument("--rust", nargs="+", required=True, help="test and support files or directories")
    parser.add_argument("--revision", help="default is the working tree")
    parser.add_argument("--usage", type=Path, help="step-usage TSV matching this exact source")
    parser.add_argument("--compare", type=Path, nargs="+", default=[])
    args = parser.parse_args()
    inventory = runpy.run_path("scripts/step-inventory.py")
    revision = args.revision
    if revision:
        revision = git("rev-parse", "--verify", "--end-of-options", revision + "^{commit}").strip()
    definitions = inventory["definitions"](revision, set())
    bindings = [b for b in definitions.values() if b["crate"] == args.crate]
    if not bindings:
        parser.error("no bindings for this crate at this revision")
    root = "crates/" + args.crate
    if revision:
        files = git("ls-tree", "-r", "--name-only", revision, "--", root, *args.rust)
    else:
        files = git("ls-files", "--cached", "--others", "--exclude-standard", "--", root, *args.rust)
    sources = {p for p in files.splitlines() if p.endswith(".rs") and (revision or Path(p).is_file())}
    scope = {b["path"] for b in bindings}
    for name in args.rust:
        path = Path(name)
        selected = {p for p in sources if Path(p) == path or path in Path(p).parents}
        if not selected:
            parser.error(f"no Rust files under {name} at this revision")
        scope.update(selected)
    counts, derives = {}, {}
    for path in sorted(sources | scope):
        text = git("show", f"{revision}:{path}") if revision else Path(path).read_text()
        lines = [line.strip() for line in text.splitlines() if line.strip() and not line.lstrip().startswith("//")]
        if path in scope:
            counts[path] = len(lines)
        elif path.startswith(root + "/src/"):
            n = sum(bool(re.match(r"#\[cfg_attr\(test,\s*derive\(", line)) for line in lines)
            if n:
                derives[path] = n
    result = {
        "crate": args.crate, "revision": revision or "working tree",
        "rust": sorted(args.rust), "files": counts, "test_derive_lines": derives,
        "rust_lines": sum(counts.values()) + sum(derives.values()),
        "distinct_matchers": len({b["matcher"] for b in bindings}), "registrations": len(bindings),
    }
    if args.usage:
        issues = inventory["read_report"](args.usage, definitions, set())
        result["usage"] = inventory["summary"](bindings)
        result["issues"] = [i for i in issues if i["location"][0].startswith(root + "/")]
        uses = {}
        for binding in bindings:
            uses.setdefault(binding["matcher"], set()).update(binding["locations"])
        result["single_use_strings"] = sum(len(locations) == 1 for locations in uses.values())
    for path in args.compare:
        before = json.loads(path.read_text())
        if (before["crate"], before["rust"]) != (args.crate, result["rust"]):
            parser.error(f"scope mismatch in {path}")
        change = {"files_added": sorted(scope - before["files"].keys()),
                  "files_removed": sorted(before["files"].keys() - scope)}
        for metric in ("distinct_matchers", "rust_lines"):
            original = before[metric]
            change[metric] = {"before": original, "after": result[metric],
                              "reduction_percent": round(100 * (original - result[metric]) / original, 2)}
        result.setdefault("comparisons", {})[str(path)] = change
    print(json.dumps(result, indent=2))
    if args.usage and (result["usage"]["uncompiled"] or any(not i["deliberate"] for i in result["issues"])):
        raise SystemExit("incomplete or unresolved usage, inspect the JSON report")


if __name__ == "__main__":
    main()
