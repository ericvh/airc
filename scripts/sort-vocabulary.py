#!/usr/bin/env python3
"""Sort each table of docs/vocabulary.md alphabetically by its first column.

Headings, prose, links and the order of the sections are unchanged.
Case is ignored.
"""

import argparse
from pathlib import Path
import re


ROOT = Path(__file__).resolve().parent.parent
SEPARATOR = re.compile(r"^\|(\s*:?-+:?\s*\|)+\s*$")


def term(row):
    """Return the text of a row's first cell, folded for comparison."""
    return row.split("|")[1].strip().casefold()


def sort_tables(text):
    """Return the text with the body rows of every table in term order."""
    lines = text.split("\n")
    index = 0
    while index < len(lines):
        if not SEPARATOR.match(lines[index]):
            index += 1
            continue
        start = end = index + 1
        while end < len(lines) and lines[end].startswith("|"):
            end += 1
        lines[start:end] = sorted(lines[start:end], key=term)
        index = end
    return "\n".join(lines)


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument(
        "file",
        nargs="?",
        type=Path,
        default=ROOT / "docs" / "vocabulary.md",
        help="file to sort in place (default: docs/vocabulary.md)",
    )
    path = parser.parse_args().file
    text = path.read_text(encoding="utf-8")
    result = sort_tables(text)
    if result != text:
        path.write_text(result, encoding="utf-8")


if __name__ == "__main__":
    main()
