#!/usr/bin/env bash
# On NAME's desktop, open the DM at sidebar Y and send "TEXT_BEFORE @NAME_PREFIX<Tab> TEXT_AFTER".
#   gui-ref.sh NAME Y PREFIX AFTER
set -euo pipefail
cd "$(dirname "$0")"
./gui.sh "$1" click 119 "$2"; sleep 2
./gui.sh "$1" click 700 709; ./gui.sh "$1" type "Ask @$3"; sleep 2
./gui.sh "$1" key Tab; sleep 1; ./gui.sh "$1" type "$4"; sleep 1
./gui.sh "$1" key Return; sleep 6
