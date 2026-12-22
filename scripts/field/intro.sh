#!/usr/bin/env bash
# Introduction across three NATs (ADR 0078), as in the CLI test
# live_exchange_needs_two_independent_trust_choices. Run after ft.sh up.
# Prints one JSON line with the timings in seconds.
#   intro.sh [TIMEOUT_S] [LOSS_PERCENT]
# LOSS_PERCENT is applied with netem on every router interface after both
# groups are joined, so it covers the introduction legs and the DM.
set -euo pipefail
cd "$(dirname "$0")"
TIMEOUT=${1:-600}
LOSS=${2:-0}
cli() { ./ft.sh cli "$@"; }
res() { cli "$@" | jq -c '.result'; }
id() { res "$1" daemon status | jq -r '.identity'; }
start=$(date +%s.%N)
elapsed() { echo "$(date +%s.%N) - $start" | bc; }
# Poll `cli NAME ARGS...` until jq filter FILTER on the result is true.
wait_for() {
  local name=$1 filter=$2; shift 2
  local deadline=$(( $(date +%s) + TIMEOUT ))
  until res "$name" "$@" | jq -e "$filter" >/dev/null 2>&1; do
    if [ "$(date +%s)" -ge "$deadline" ]; then
      echo "timeout: $name $* ($filter)" >&2; res "$name" "$@" >&2 || true; return 1
    fi
    sleep 1
  done
}
admit() { # owner guest channel-name
  local channel invite
  channel=$(res "$1" channel create "$3" | jq -r '.channel')
  invite=$(res "$1" channel invite "$channel" | jq -r '.invite')
  cli "$2" channel join "$invite" >/dev/null
  wait_for "$2" ".channels | any(.channel == \"$channel\" and .member == true)" channel list
  echo "$channel"
}
accept() { # recipient introducer-identity -> prints the request
  wait_for "$1" '.requests[0].approved == false' contact requests
  local request
  request=$(res "$1" contact requests | jq -r '.requests[0].request')
  cli "$1" contact accept "$request" --trust-introducer "$2" >/dev/null
}

ALICE=$(id alice); BOB=$(id bob); CHARLIE=$(id charlie)
admit alice bob work >/dev/null
admit alice charlie other >/dev/null
./ft.sh loss "$LOSS"
start=$(date +%s.%N)
cli alice contact introduce "$CHARLIE" "$BOB" >/dev/null
accept charlie "$ALICE"; first=$(elapsed)
accept bob "$ALICE"; second=$(elapsed)
for p in bob charlie; do wait_for "$p" '.handoffs[0].contact | type == "string"' contact introductions; done
handoff=$(elapsed)
wait_for alice '.outgoing[0].status == "Delivered"' contact introductions
delivered=$(elapsed)
# The introduced contact carries keys, not a route: Bob adds Charlie's
# address, as the CLI test does.
cli bob peer add "$(res charlie daemon status | jq -r '.addr')" >/dev/null
contact=$(res bob contact introductions | jq -r '.handoffs[0].contact')
dm=$(res bob message dm "$contact" "direct only" | jq -r '.channel')
wait_for charlie '[.items[]?.text] | index("direct only") != null' message read "$dm"
cli charlie message send "$dm" "received" >/dev/null
wait_for bob '[.items[]?.text] | index("received") != null' message read "$dm"
dm_done=$(elapsed)
alice_dm=$(cli alice message read "$dm" | jq -r '.error.code // "readable"' || true)
jq -cn --arg loss "$LOSS" --arg first "$first" --arg second "$second" \
  --arg handoff "$handoff" --arg delivered "$delivered" --arg dm "$dm_done" --arg alice "$alice_dm" \
  '{loss_percent:($loss|tonumber), first_accept_s:($first|tonumber), second_accept_s:($second|tonumber),
    handoffs_s:($handoff|tonumber), delivered_s:($delivered|tonumber), dm_round_trip_s:($dm|tonumber),
    alice_reads_dm:$alice}'
