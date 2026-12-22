"""Prints the token of the first message on stdin that contains a text."""

import json
import sys


def entries(value):
    if isinstance(value, dict):
        yield value
        value = list(value.values())
    if isinstance(value, list):
        for item in value:
            yield from entries(item)


for entry in entries(json.load(sys.stdin)):
    if sys.argv[1] in str(entry.get("text", "")) and "id" in entry:
        print(entry["id"])
        sys.exit()
sys.exit(1)
