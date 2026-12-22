#!/usr/bin/env bash
# Names, two groups and a DM from Alice to Bob, for the desktop checklist.
set -euo pipefail
cd "$(dirname "$0")"
res() { ./ft.sh cli "$@" | jq -c '.result'; }
wait_for() { local n=$1 f=$2; shift 2; for _ in $(seq 120); do res "$n" "$@" | jq -e "$f" >/dev/null 2>&1 && return 0; sleep 1; done; return 1; }
for p in alice bob charlie; do ./ft.sh cli $p profile set --name "${p^}" --kind human >/dev/null; done
admit() { local ch inv; ch=$(res "$1" channel create "$3" | jq -r .channel); inv=$(res "$1" channel invite "$ch" | jq -r .invite)
  ./ft.sh cli "$2" channel join "$inv" >/dev/null; wait_for "$2" ".channels | any(.channel == \"$ch\" and .member == true)" channel list; echo "$ch"; }
admit alice bob work
admit alice charlie other
contact=$(res bob contact issue | jq -r .contact | ./ft.sh cli alice contact resolve | jq -r .result.contact)
dm=$(res alice message dm "$contact" "Hello Bob" | jq -r .channel)
wait_for bob '[.items[]?.text] | index("Hello Bob") != null' message read "$dm"
echo "$dm"
