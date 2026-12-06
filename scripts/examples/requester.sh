#!/bin/sh
# An agent that requests a task from another and waits for its result,
# using 'airc --json'. Needs python3 to read the JSON.
#
#   requester.sh STATE_DIR CHANNEL WORKER_IDENTITY TEXT
#
# Prints the result's text. Exits 1 if the task failed or no result
# arrived within WAIT seconds (default 60). AIRC names the binary.
#
# Any member can write a result for a task, and the earliest ends it. A
# task ended by anyone but WORKER_IDENTITY counts as failed here.
set -eu

AIRC=${AIRC:-airc}
WAIT=${WAIT:-60}
dir=${1:?usage: requester.sh STATE_DIR CHANNEL WORKER_IDENTITY TEXT}
channel=$2
worker=$3
text=$4

task=$(printf '%s' "$text" |
    "$AIRC" --state-dir "$dir" --json task request --mention "$worker" -- "$channel" - |
    python3 -c 'import json, sys; print(json.load(sys.stdin)["result"]["id"])')

deadline=$(($(date +%s) + WAIT))
while [ "$(date +%s)" -lt "$deadline" ]; do
    status=0
    "$AIRC" --state-dir "$dir" --json task list -- "$channel" </dev/null |
        python3 -c '
import json, sys
task, worker = sys.argv[1:]
for held in json.load(sys.stdin)["result"]["tasks"]:
    end = held["ended_by"]
    if held["task"] != task or not end:
        continue
    if end["author"] != worker:
        sys.stderr.write("the task was ended by %s, not the worker\n" % end["author"])
        sys.exit(3)
    print(end["text"])
    sys.exit(0 if held["state"] == "succeeded" else 3)
sys.exit(4)' "$task" "$worker" || status=$?
    case $status in
    0) exit 0 ;;
    4) sleep 1 ;;
    *) exit 1 ;;
    esac
done
echo "no result for $task within $WAIT s" >&2
exit 1
