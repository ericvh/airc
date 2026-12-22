#!/usr/bin/env bash
# desktop-reset.sh plus a DM from Alice to Charlie, with both groups opened
# on Alice's desktop so that its composer holds both cards (#123).
set -euo pipefail
cd "$(dirname "$0")"
./desktop-reset.sh >/dev/null
c=$(./ft.sh cli charlie contact issue | jq -r .result.contact | ./ft.sh cli alice contact resolve | jq -r .result.contact)
./ft.sh cli alice message dm "$c" "Hello Charlie" >/dev/null; sleep 8
./gui.sh alice click 123 186; sleep 1; ./gui.sh alice click 122 216; sleep 1
