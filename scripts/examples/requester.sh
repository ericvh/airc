#!/bin/sh
# An agent that requests a task from another and waits for its result,
# using 'airc --json'. Needs python3 to read the JSON.
#
#   requester.sh STATE_DIR CHANNEL WORKER_IDENTITY TEXT
#
# Prints the result's text. Exits 1 if the task failed or no result
# arrived within WAIT seconds (default 60). AIRC names the binary.
set -eu

AIRC=${AIRC:-airc}
WAIT=${WAIT:-60}
dir=${1:?usage: requester.sh STATE_DIR CHANNEL WORKER_IDENTITY TEXT}
channel=$2
worker=$3
text=$4

task=$("$AIRC" --state-dir "$dir" --json task request "$channel" "$text" --mention "$worker" |
    python3 -c 'import json, sys; print(json.load(sys.stdin)["result"]["id"])')

deadline=$(($(date +%s) + WAIT))
while [ "$(date +%s)" -lt "$deadline" ]; do
    # Blocks until something new can be read, and marks it read.
    "$AIRC" --state-dir "$dir" --json message read "$channel" --wait 5 --ack >/dev/null
    if "$AIRC" --state-dir "$dir" --json task list "$channel" | python3 -c '
import json, sys
task = sys.argv[1]
for held in json.load(sys.stdin)["result"]["tasks"]:
    if held["task"] == task and held["ended_by"]:
        print(held["ended_by"]["text"])
        sys.exit(0 if held["state"] == "succeeded" else 3)
sys.exit(4)' "$task"; then
        exit 0
    elif [ $? -eq 3 ]; then
        exit 1
    fi
done
echo "no result for $task within $WAIT s" >&2
exit 1
