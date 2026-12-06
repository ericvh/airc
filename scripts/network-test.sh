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
work=$(mktemp -d "${TMPDIR:-/tmp}/airc-nettest.XXXXXX")
pids=""

cleanup() {
    for dir in "$work"/*; do
        [ -d "$dir" ] && "$AIRC" --state-dir "$dir" daemon stop >/dev/null 2>&1 || true
    done
    for pid in $pids; do
        kill "$pid" 2>/dev/null || true
    done
    rm -rf "$work"
}
trap cleanup EXIT INT TERM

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
    pids="$pids $!"
    tries=0
    until "$AIRC" --state-dir "$work/$name" daemon status >/dev/null 2>&1; do
        tries=$((tries + 1))
        if [ "$tries" -gt 100 ]; then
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

# expect NAME CHANNEL TEXT: waits until TEXT can be read in CHANNEL.
expect() {
    deadline=$(($(date +%s) + WAIT))
    while :; do
        if run "$1" --json message read "$2" --after 0 --wait 5 | grep -q "\"text\":\"$3\""; then
            return 0
        fi
        if [ "$(date +%s)" -ge "$deadline" ]; then
            echo "FAIL: $1 did not receive '$3' within $WAIT s" >&2
            exit 1
        fi
    done
}

report() {
    echo "$1: relays $(run "$1" --json daemon status | field relays)"
    echo "$1: peers  $(run "$1" --json peer list | python3 -c 'import json, sys
print([(p["peer"][:8], p["connected"]) for p in json.load(sys.stdin)["result"]["peers"]])')"
}

mode=${1:-}
[ $# -gt 0 ] && shift
case "$mode" in
local)
    start host "$@"
    start guest "$@"
    channel=$(run host --json channel create nettest | field channel)
    run host --quiet message send "$channel" "from host"
    invite=$(run host channel invite "$channel" --history full)
    run guest --quiet channel join "$invite"
    expect guest "$channel" "from host"
    run guest --quiet message send "$channel" "from guest"
    expect host "$channel" "from guest"
    report host
    report guest
    echo "PASS"
    ;;
host)
    start host "$@"
    channel=$(run host --json channel create nettest | field channel)
    run host --quiet message send "$channel" "from host"
    echo "Run on the other machine:"
    echo "  $0 guest $(run host channel invite "$channel" --history full) $*"
    WAIT=${WAIT_GUEST:-900}
    expect host "$channel" "from guest"
    report host
    echo "PASS"
    ;;
guest)
    invite=${1:?usage: network-test.sh guest INVITE [DAEMON FLAGS]}
    shift
    start guest "$@"
    channel=$(run guest --json channel join "$invite" | field channel)
    expect guest "$channel" "from host"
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
