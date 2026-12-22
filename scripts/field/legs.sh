#!/usr/bin/env bash
# The two legs of one introduction under sustained loss, then after the loss
# is removed (ADR 0078). Run on a fresh `ft.sh up`. Prints one JSON line
# every STEP seconds with the introducer's outgoing status and each
# recipient's request and handoff.
#   legs.sh LOSS_PERCENT LOSSY_S RECOVERY_S [STEP_S]
set -euo pipefail
cd "$(dirname "$0")"
LOSS=$1 LOSSY=$2 RECOVERY=$3 STEP=${4:-30}
cli() { ./ft.sh cli "$@"; }
res() { cli "$@" | jq -c '.result'; }
id() { res "$1" daemon status | jq -r '.identity'; }
wait_for() {
  local name=$1 filter=$2; shift 2
  for _ in $(seq 300); do
    res "$name" "$@" | jq -e "$filter" >/dev/null 2>&1 && return 0
    sleep 1
  done
  return 1
}
admit() {
  local channel invite
  channel=$(res "$1" channel create "$3" | jq -r '.channel')
  invite=$(res "$1" channel invite "$channel" | jq -r '.invite')
  cli "$2" channel join "$invite" >/dev/null
  wait_for "$2" ".channels | any(.channel == \"$channel\" and .member == true)" channel list
}
# Approves the first pending request once it arrives, in the background of
# the observation loop.
approve_when_pending() {
  local request
  request=$(res "$1" contact requests | jq -r '[.requests[] | select(.approved == false)][0].request // empty')
  [ -n "$request" ] && cli "$1" contact accept "$request" --trust-introducer "$ALICE" >/dev/null || true
}
snapshot() {
  jq -cn --arg phase "$1" --argjson t "$2" \
    --argjson alice "$(res alice contact introductions | jq -c '[.outgoing[].status]')" \
    --argjson bob "$(res bob contact introductions | jq -c '{handoffs: (.handoffs | length)}')" \
    --argjson bob_req "$(res bob contact requests | jq -c '[.requests[].approved]')" \
    --argjson charlie "$(res charlie contact introductions | jq -c '{handoffs: (.handoffs | length)}')" \
    --argjson charlie_req "$(res charlie contact requests | jq -c '[.requests[].approved]')" \
    '{phase:$phase, t_s:$t, alice_outgoing:$alice, bob_requests:$bob_req, bob:$bob,
      charlie_requests:$charlie_req, charlie:$charlie}'
}

ALICE=$(id alice); BOB=$(id bob); CHARLIE=$(id charlie)
# Leave no loss behind, whatever ends the run.
trap './ft.sh loss 0' EXIT
admit alice bob work
admit alice charlie other
./ft.sh loss "$LOSS"
cli alice contact introduce "$CHARLIE" "$BOB" >/dev/null
t=0
while [ "$t" -le "$LOSSY" ]; do
  approve_when_pending charlie; approve_when_pending bob
  snapshot "loss $LOSS%" "$t" || echo "{\"phase\":\"loss $LOSS%\",\"t_s\":$t,\"snapshot\":\"failed\"}"
  sleep "$STEP"; t=$((t + STEP))
done
./ft.sh loss 0
end=$((t + RECOVERY))
while [ "$t" -le "$end" ]; do
  approve_when_pending charlie; approve_when_pending bob
  snapshot "no loss" "$t" || echo "{\"phase\":\"no loss\",\"t_s\":$t,\"snapshot\":\"failed\"}"
  sleep "$STEP"; t=$((t + STEP))
done
