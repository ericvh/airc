#!/usr/bin/env bash
# Introduction across three NATs with route hints (ADR 0094): intro.sh
# without its `peer add` step. Bob and Charlie share no channel and no peer
# address; the only route between them is what the introduction carries.
# Every daemon runs with the field relay (ft.sh), so a hint names a relay
# the receiver is configured with. Needs a build with ADR 0094 stage 3.
# Run after ft.sh up, on a fresh topology: a previous run leaves routes
# behind. Honours AIRC_FIELD_NAME and AIRC_FIELD_NET as ft.sh does.
#   intro-hints.sh CONSENT [DM_TIMEOUT_S] [TIMEOUT_S]
# CONSENT is both, none, bob or charlie: who accepts with
# --share-route-hints. INTRO_DELAY (seconds, default 0) waits between the
# channel joins and the introduction. PROBE_FROM (bob or charlie): when
# the DM is not delivered, that participant runs `peer add` with the other's
# endpoint and no relay or socket address, which starts a dial whose only
# route is a received hint; the DM wait then repeats. Prints one JSON line;
# excerpts go to stderr.
set -euo pipefail
cd "$(dirname "$0")"
CONSENT=${1:?usage: intro-hints.sh both|none|bob|charlie [DM_TIMEOUT_S] [TIMEOUT_S]}
DM_TIMEOUT=${2:-120}
TIMEOUT=${3:-600}
FT=./ft.sh
NAME=${AIRC_FIELD_NAME:-airc-ft} SUBNET=${AIRC_FIELD_NET:-231}
cli() { "$FT" cli "$@" </dev/null; }
res() { cli "$@" | jq -c '.result'; }
id() { res "$1" daemon status | jq -r '.identity'; }
start=$(date +%s.%N)
elapsed() { echo "$(date +%s.%N) - $start" | bc; }
log() { echo "[$(elapsed)] $*" >&2; }
# Poll `cli NAME ARGS...` until jq filter FILTER on the result is true,
# for at most LIMIT seconds (default TIMEOUT).
wait_for() {
  local name=$1 filter=$2; shift 2
  local deadline=$(( $(date +%s) + ${LIMIT:-$TIMEOUT} ))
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
shares() { [ "$CONSENT" = both ] || [ "$CONSENT" = "$1" ]; }
accept() { # recipient introducer-identity -> prints the listed route hints
  wait_for "$1" '.requests[0].approved == false' contact requests
  local page request flag=()
  page=$(res "$1" contact requests)
  log "$1 contact requests: $page"
  request=$(jq -r '.requests[0].request' <<<"$page")
  if shares "$1"; then flag=(--share-route-hints); fi
  log "$1 contact accept ${flag[*]:-(no consent)}: $(cli "$1" contact accept "$request" --trust-introducer "$2" "${flag[@]}" | jq -c .)"
  jq -c '.requests[0].route_hints' <<<"$page"
}
# Packet counters on Bob's router, wan side: to the relay, and to
# Charlie's router (direct UDP after hole punching).
RELAY_IP=10.$SUBNET.0.10 CHARLIE_WAN=10.$SUBNET.0.4
docker exec "$NAME-r-bob" sh -c "iptables -A FORWARD -d $RELAY_IP && iptables -A FORWARD -s $RELAY_IP && iptables -A FORWARD -d $CHARLIE_WAN && iptables -A FORWARD -s $CHARLIE_WAN"
counters() { docker exec "$NAME-r-bob" iptables -L FORWARD -v -n -x | awk 'NR>2 {printf "%s>%s:%spkt/%sB ", $(NF-1), $NF, $1, $2}'; }

ALICE=$(id alice); BOB=$(id bob); CHARLIE=$(id charlie)
admit alice bob work >/dev/null
admit alice charlie other >/dev/null
log "bob peers before introduction: $(res bob peer list | jq -c '[.peers[] | {peer, connected}]')"
sleep "${INTRO_DELAY:-0}"
start=$(date +%s.%N)
cli alice contact introduce "$CHARLIE" "$BOB" >/dev/null
charlie_offer=$(accept charlie "$ALICE"); first=$(elapsed)
bob_offer=$(accept bob "$ALICE"); second=$(elapsed)
for p in bob charlie; do wait_for "$p" '.handoffs[0].contact | type == "string"' contact introductions; done
handoff=$(elapsed)
for p in bob charlie; do log "$p contact introductions: $(res "$p" contact introductions | jq -c '.handoffs')"; done
bob_received=$(res bob contact introductions | jq -c '.handoffs[0].route_hints')
charlie_received=$(res charlie contact introductions | jq -c '.handoffs[0].route_hints')
wait_for alice '.outgoing[0].status == "Delivered"' contact introductions
delivered=$(elapsed)
log "bob peers after handoff: $(res bob peer list | jq -c '[.peers[] | {peer, connected, addr}]')"
before=$(counters)
contact=$(res bob contact introductions | jq -r '.handoffs[0].contact')
dm_start=$(elapsed)
dm=$(res bob message dm "$contact" "hinted only" | jq -r '.channel')
log "bob message dm -> channel $dm"
outcome=delivered dm_one= dm_done=
if LIMIT=$DM_TIMEOUT wait_for charlie '[.items[]?.text] | index("hinted only") != null' message read "$dm"; then
  dm_one=$(elapsed)
  cli charlie message send "$dm" "received" >/dev/null
  if LIMIT=$DM_TIMEOUT wait_for bob '[.items[]?.text] | index("received") != null' message read "$dm"; then
    dm_done=$(elapsed)
  else outcome=reply_not_delivered; fi
else
  outcome=not_delivered
  log "charlie message read $dm: $(cli charlie message read "$dm" | jq -c . || true)"
fi
probe= probe_dm=
if [ "$outcome" != delivered ] && [ -n "${PROBE_FROM:-}" ]; then
  other=$([ "$PROBE_FROM" = bob ] && echo charlie || echo bob)
  endpoint=$(res "$PROBE_FROM" contact introductions | jq -r '.handoffs[0].endpoint')
  probe=$(elapsed)
  log "$PROBE_FROM peer add peer:20${endpoint}0000 ($other's endpoint, no address): $(cli "$PROBE_FROM" peer add "peer:20${endpoint}0000" | jq -c .)"
  if LIMIT=$DM_TIMEOUT wait_for charlie '[.items[]?.text] | index("hinted only") != null' message read "$dm"; then
    probe_dm=$(elapsed)
    log "$PROBE_FROM peers after probe: $(res "$PROBE_FROM" peer list | jq -c '[.peers[] | {peer, connected}]')"
  else
    log "$PROBE_FROM peers after probe: $(res "$PROBE_FROM" peer list | jq -c '[.peers[] | {peer, connected, state}]')"
  fi
fi
log "bob peers at end: $(res bob peer list | jq -c '[.peers[] | {peer, connected, addr}]')"
log "bob router counters before DM: $before"
log "bob router counters at end:    $(counters)"
jq -cn --arg consent "$CONSENT" --argjson bob_offer "$bob_offer" --argjson charlie_offer "$charlie_offer" \
  --argjson bob_received "$bob_received" --argjson charlie_received "$charlie_received" \
  --arg first "$first" --arg second "$second" --arg handoff "$handoff" --arg delivered "$delivered" \
  --arg dm_start "$dm_start" --arg dm_one "$dm_one" --arg dm_done "$dm_done" --arg outcome "$outcome" \
  --arg timeout "$DM_TIMEOUT" --arg delay "${INTRO_DELAY:-0}" \
  --arg probe_from "${PROBE_FROM:-}" --arg probe "$probe" --arg probe_dm "$probe_dm" \
  'def n: if . == "" then null else tonumber end;
   {consent:$consent, intro_delay_s:($delay|n), offered:{bob:$bob_offer, charlie:$charlie_offer},
    received:{bob:$bob_received, charlie:$charlie_received},
    first_accept_s:($first|n), second_accept_s:($second|n), handoffs_s:($handoff|n),
    delivered_s:($delivered|n), dm_sent_s:($dm_start|n), dm_received_s:($dm_one|n),
    dm_round_trip_s:($dm_done|n), dm_timeout_s:($timeout|n), outcome:$outcome,
    probe:{from:$probe_from, added_s:($probe|n), dm_received_s:($probe_dm|n)}}'
