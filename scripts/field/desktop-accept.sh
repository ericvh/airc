#!/usr/bin/env bash
# Accept the pending introduction on NAME's desktop with the primary
# identity: open Introductions, scroll to the controls, tick trust, accept.
set -euo pipefail
cd "$(dirname "$0")"
p=$1
# The desktop refreshes introductions periodically; let it list the request.
sleep 10
./gui.sh "$p" click 32 128; sleep 2
./gui.sh "$p" click 163 100; sleep 2
docker exec "airc-ft-$p" env DISPLAY=:1 sh -c 'xdotool mousemove 250 300; for i in $(seq 30); do xdotool click 5; done'
sleep 1
./gui.sh "$p" shot "/tmp/accept-$p-before.png"
./gui.sh "$p" click 30 335; ./gui.sh "$p" click 117 368; sleep 2
./gui.sh "$p" shot "/tmp/accept-$p-after.png"
