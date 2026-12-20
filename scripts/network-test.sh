#!/bin/sh
# Network test: two daemons exchange a channel invitation and messages
# through relays. See docs/network-test.md.
#
#   network-test.sh local [DAEMON FLAGS]         both parties on this machine
#   network-test.sh host [DAEMON FLAGS]          first party; prints an invitation
#   network-test.sh guest INVITE [DAEMON FLAGS]  second party, on another network
#
# DAEMON FLAGS are passed to 'airc daemon run', for example --relay-only or
# --relay URL. AIRC names the binary (default: airc).
set -eu

AIRC=${AIRC:-airc}
WAIT=${WAIT:-60}
WAIT_GUEST=${WAIT_GUEST:-900}
for timeout in "$WAIT" "$WAIT_GUEST"; do
    case $timeout in
        ''|*[!0-9]*|0*) echo "WAIT and WAIT_GUEST must be positive integers" >&2; exit 2 ;;
    esac
done
work=$(mktemp -d "${TMPDIR:-/tmp}/airc-nettest.XXXXXX")
pids=""

cleanup() {
    for pid in $pids; do
        kill "$pid" 2>/dev/null || true
    done
    for pid in $pids; do
        wait "$pid" 2>/dev/null || true
    done
    rm -rf "$work"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

field() {
    python3 -c 'import json, sys
value = json.load(sys.stdin)["result"]
for key in sys.argv[1:]:
    value = value[int(key)] if key.isdigit() else value[key]
print(value)' "$@"
}

# start NAME [DAEMON FLAGS]: creates a state directory and runs its daemon.
start() {
    name=$1
    shift
    "$AIRC" --state-dir "$work/$name" --quiet init
    HOME="$work" XDG_STATE_HOME="$work" APPDATA="$work" \
        "$AIRC" --state-dir "$work/$name" daemon run "$@" >"$work/$name.log" 2>&1 &
    pid=$!
    pids="$pids $pid"
    tries=0
    until "$AIRC" --state-dir "$work/$name" daemon status >/dev/null 2>&1; do
        tries=$((tries + 1))
        if [ "$tries" -gt 100 ] || ! kill -0 "$pid" 2>/dev/null; then
            echo "FAIL: the daemon of $name did not start" >&2
            cat "$work/$name.log" >&2
            exit 1
        fi
        sleep 0.2
    done
}

run() {
    name=$1
    shift
    "$AIRC" --state-dir "$work/$name" "$@"
}

# expect NAME CHANNEL TEXT [REPLY_TO] [SECONDS]: set awaited_message.
# Keep the wait loop in the parent shell so a signal waits at most one read.
expect() {
    wait_seconds=${5:-$WAIT}
    deadline=$(($(date +%s) + wait_seconds))
    cursor=0
    while :; do
        remaining=$((deadline - $(date +%s)))
        if [ "$remaining" -le 0 ]; then
            echo "FAIL: $1 did not receive '$3' within $wait_seconds s" >&2
            return 1
        fi
        [ "$remaining" -le 5 ] || remaining=5
        page=$(run "$1" --json message read "$2" --after "$cursor" --wait "$remaining")
        match=$(printf '%s\n' "$page" | python3 -c '
import json, sys
page = json.load(sys.stdin)["result"]
print(page["next"])
for item in page["items"]:
    if (item.get("kind", "chat") == "chat" and item["text"] == sys.argv[1]
            and (not sys.argv[2] or item.get("refers_to") == sys.argv[2])):
        print(item["id"])
        break
' "$3" "${4:-}")
        cursor=$(printf '%s\n' "$match" | sed -n '1p')
        awaited_message=$(printf '%s\n' "$match" | sed -n '2p')
        if [ -n "$awaited_message" ]; then
            return 0
        fi
    done
}

report() (
    status=$(run "$1" --json daemon status)
    connections=$(run "$1" --json peer list)
    relays=$(printf '%s\n' "$status" | field relays)
    peers=$(printf '%s\n' "$connections" | python3 -c 'import json, sys
print([(p["peer"][:8], p["connected"], p.get("key_exchange")) for p in json.load(sys.stdin)["result"]["peers"]])')
    printf '%s: relays %s\n%s: peers  %s\n' "$1" "$relays" "$1" "$peers"
)

guest_command() {
    python3 -c 'import shlex, sys; print("  " + " ".join(map(shlex.quote, sys.argv[1:])))' "$0" guest "$@"
}

channel_from() (
    reply=$(run "$1" --json channel "$2" "${3}")
    printf '%s\n' "$reply" | field channel
)

offer_host() {
    host_channel=$(channel_from host create nettest)
    greeting=$(run host --plain message send "$host_channel" "from host")
    invite=$(run host channel invite "$host_channel" --history full)
}

reply_guest() {
    guest_channel=$(channel_from guest join "$1")
    expect guest "$guest_channel" "from host"
    reply=$(run guest --plain message send "$guest_channel" "from guest" --reply-to "$awaited_message")
}

receipt_host() {
    expect host "$host_channel" "from guest" "$greeting" "$1"
    host_receipt=$(run host --plain message send "$host_channel" "host received reply" --reply-to "$awaited_message")
}

confirm_guest() {
    expect guest "$guest_channel" "host received reply" "$reply"
    report guest
    run guest --quiet message send "$guest_channel" "guest received receipt" --reply-to "$awaited_message"
}

confirm_host() {
    expect host "$host_channel" "guest received receipt" "$host_receipt"
    report host
}

# Leave time to reconnect and deliver the confirmation after a brief drop.
# The confirmation is verified on the host, independently of this check.
await_disconnect() {
    disconnect_deadline=$(($(date +%s) + WAIT))
    disconnected=0
    while :; do
        connections=$(run guest --json peer list)
        connected=$(printf '%s\n' "$connections" | python3 -c 'import json, sys
print(any(p["addr"] and p["connected"] for p in json.load(sys.stdin)["result"]["peers"]))')
        now=$(date +%s)
        if [ "$connected" = False ]; then
            disconnected=$((disconnected + 1))
            if [ "$disconnected" -ge 3 ] || [ "$now" -ge "$disconnect_deadline" ]; then
                return 0
            fi
        else
            disconnected=0
        fi
        if [ "$now" -ge "$disconnect_deadline" ]; then
            echo "FAIL: host connection stayed open for $WAIT s after confirmation" >&2
            return 1
        fi
        sleep 1
    done
}

mode=${1:-}
[ $# -gt 0 ] && shift
case "$mode" in
local)
    start host "$@"
    start guest "$@"
    offer_host
    reply_guest "$invite"
    receipt_host "$WAIT"
    confirm_guest
    confirm_host
    echo "PASS"
    ;;
host)
    start host "$@"
    offer_host
    echo "Run on the other machine:"
    guest_command "$invite" "$@"
    receipt_host "$WAIT_GUEST"
    confirm_host
    echo "PASS"
    ;;
guest)
    invite=${1:?usage: network-test.sh guest INVITE [DAEMON FLAGS]}
    shift
    start guest "$@"
    reply_guest "$invite"
    confirm_guest
    await_disconnect
    echo "PASS"
    ;;
*)
    sed -n '2,11p' "$0" | sed 's/^# \{0,1\}//'
    exit 2
    ;;
esac
