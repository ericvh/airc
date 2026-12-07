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

# expect NAME CHANNEL TEXT: print the ID of the matching chat.
expect() (
    deadline=$(($(date +%s) + WAIT))
    cursor=0
    while :; do
        remaining=$((deadline - $(date +%s)))
        if [ "$remaining" -le 0 ]; then
            echo "FAIL: $1 did not receive '$3' within $WAIT s" >&2
            return 1
        fi
        [ "$remaining" -le 5 ] || remaining=5
        page=$(run "$1" --json message read "$2" --after "$cursor" --wait "$remaining")
        match=$(printf '%s\n' "$page" | python3 -c '
import json, sys
page = json.load(sys.stdin)["result"]
print(page["next"])
for item in page["items"]:
    if item["kind"] == "chat" and item["text"] == sys.argv[1]:
        print(item["id"])
        break
' "$3")
        cursor=$(printf '%s\n' "$match" | sed -n '1p')
        message=$(printf '%s\n' "$match" | sed -n '2p')
        if [ -n "$message" ]; then
            printf '%s\n' "$message"
            return 0
        fi
    done
)

report() (
    status=$(run "$1" --json daemon status)
    connections=$(run "$1" --json peer list)
    relays=$(printf '%s\n' "$status" | field relays)
    peers=$(printf '%s\n' "$connections" | python3 -c 'import json, sys
print([(p["peer"][:8], p["connected"]) for p in json.load(sys.stdin)["result"]["peers"]])')
    printf '%s: relays %s\n%s: peers  %s\n' "$1" "$relays" "$1" "$peers"
)

guest_command() {
    python3 -c 'import shlex, sys; print("  " + shlex.join(sys.argv[1:]))' "$0" guest "$@"
}

channel_from() (
    reply=$(run "$1" --json channel "$2" "${3}")
    printf '%s\n' "$reply" | field channel
)

mode=${1:-}
[ $# -gt 0 ] && shift
case "$mode" in
local)
    start host "$@"
    start guest "$@"
    channel=$(channel_from host create nettest)
    run host --quiet message send "$channel" "from host"
    invite=$(run host channel invite "$channel" --history full)
    run guest --quiet channel join "$invite"
    expect guest "$channel" "from host" >/dev/null
    run guest --quiet message send "$channel" "from guest"
    expect host "$channel" "from guest" >/dev/null
    report host
    report guest
    echo "PASS"
    ;;
host)
    start host "$@"
    channel=$(channel_from host create nettest)
    run host --quiet message send "$channel" "from host"
    invite=$(run host channel invite "$channel" --history full)
    echo "Run on the other machine:"
    guest_command "$invite" "$@"
    WAIT=$WAIT_GUEST
    expect host "$channel" "from guest" >/dev/null
    report host
    echo "PASS"
    ;;
guest)
    invite=${1:?usage: network-test.sh guest INVITE [DAEMON FLAGS]}
    shift
    start guest "$@"
    channel=$(channel_from guest join "$invite")
    expect guest "$channel" "from host" >/dev/null
    run guest --quiet message send "$channel" "from guest"
    report guest
    # Leave the daemon running long enough for the message to be fetched.
    sleep 10
    echo "PASS"
    ;;
*)
    sed -n '2,11p' "$0" | sed 's/^# \{0,1\}//'
    exit 2
    ;;
esac
