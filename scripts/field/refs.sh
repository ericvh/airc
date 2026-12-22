#!/usr/bin/env bash
# Traffic at Charlie's NAT router while Alice sends Bob a DM that refers to
# Charlie (ADR 0078). Run on a fresh `ft.sh up`. Alice shares "work" with
# Bob and "other" with Charlie; Bob holds no evidence of Charlie until the
# shared phase adds a group with all three.
#   refs.sh [WINDOW_S] [ROUNDS]
set -euo pipefail
cd "$(dirname "$0")"
WINDOW=${1:-30}
ROUNDS=${2:-3}
cli() { ./ft.sh cli "$@"; }
res() { cli "$@" | jq -c '.result'; }
id() { res "$1" daemon status | jq -r '.identity'; }
wait_for() {
  local name=$1 filter=$2; shift 2
  for _ in $(seq 300); do
    res "$name" "$@" | jq -e "$filter" >/dev/null 2>&1 && return 0
    sleep 1
  done
  echo "timeout: $name $* ($filter)" >&2; return 1
}
admit() { # owner channel-name guest...
  local owner=$1 name=$2 channel invite; shift 2
  channel=$(res "$owner" channel create "$name" | jq -r '.channel')
  for guest in "$@"; do
    invite=$(res "$owner" channel invite "$channel" | jq -r '.invite')
    cli "$guest" channel join "$invite" >/dev/null
    wait_for "$guest" ".channels | any(.channel == \"$channel\" and .member == true)" channel list
  done
  echo "$channel"
}
wan=$(docker exec airc-ft-r-charlie sh -c "ip -o -4 addr show | awk '/10\.231\.0\./{print \$2}'")
# Packets and bytes through Charlie's router during WINDOW seconds while
# running the given command at the start of the window.
window() {
  local label=$1; shift
  docker exec -d airc-ft-r-charlie sh -c "timeout $WINDOW tcpdump -n -i $wan -w /tmp/$label.pcap 2>/dev/null"
  sleep 1
  "$@" >/dev/null
  sleep "$WINDOW"
  docker exec airc-ft-r-charlie sh -c "tcpdump -n -r /tmp/$label.pcap 2>/dev/null | wc -l; tcpdump -n -r /tmp/$label.pcap -q 2>/dev/null | awk '{s+=\$NF} END {print s+0}'" | paste -sd' ' |
    awk -v l="$label" '{printf "{\"window\":\"%s\",\"packets\":%d,\"bytes\":%d}\n", l, $1, $2}'
}
noop() { true; }

CHARLIE=$(id charlie)
admit alice work bob >/dev/null
admit alice other charlie >/dev/null
contact=$(res bob contact issue | jq -r '.contact' | cli alice contact resolve | jq -r '.result.contact')
dm=$(res alice message dm "$contact" "hello Bob" | jq -r '.channel')
wait_for bob '[.items[]?.text] | index("hello Bob") != null' message read "$dm"
sleep 20 # let initial sync settle

plain() { cli alice message send "$dm" "ordinary note $1"; }
refer() { cli alice message send "$dm" "Charlie can review this $1" --mention "$CHARLIE"; }
for r in $(seq "$ROUNDS"); do
  window "idle-$r" noop
  window "plain-$r" plain "$r"
  window "unshared-ref-$r" refer "$r"
done
wait_for bob '[.items[]?.text] | index("Charlie can review this 1") != null' message read "$dm"
res bob message read "$dm" | jq -c '[.items[] | select(.text | startswith("Charlie")) | {text, mentions: (.mentions // [])}] | {unshared_copies: .}'

admit alice evidence bob charlie >/dev/null
sleep 20
for r in $(seq "$ROUNDS"); do
  window "shared-ref-$r" refer "shared $r"
done
wait_for bob '[.items[]?.text] | index("Charlie can review this shared 1") != null' message read "$dm"
res bob message read "$dm" | jq -c '[.items[] | select(.text | startswith("Charlie can review this shared")) | {text, mentions: (.mentions // [])}] | {shared_copies: .}'
