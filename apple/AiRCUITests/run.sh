#!/bin/sh
# Runs the interface tests on one simulator, with an `airc` daemon on this
# Mac as the other participant. The daemon has a state directory of its own,
# which is removed afterwards.
#
#   apple/AiRCUITests/run.sh <simulator UDID> [results directory]
#
# The application is first deleted from that simulator, with its identity.
#
#   AIRC_APPEARANCE=dark              dark mode (not on Vision Pro)
#   TEST_RUNNER_AIRC_LANDSCAPE=1      turn the device on its side
#   AIRC_PEER_OPTIONS=--relay-only    options of the other daemon
set -eu

device=${1:?give the UDID of a simulator}
here=$(cd "$(dirname "$0")/.." && pwd)
results=${2:-$here/build/results}
cargo="$HOME/.cargo/bin/cargo"
export PATH="$HOME/.cargo/bin:$PATH"

platform=iOS
xcrun simctl list devices -j | /usr/bin/python3 -I -c '
import json, sys
for runtime, devices in json.load(sys.stdin)["devices"].items():
    if any(d["udid"] == sys.argv[1] for d in devices): sys.exit("xrOS" in runtime)
sys.exit("no such simulator")' "$device" || platform=visionOS

"$cargo" +1.100.1 build --quiet --locked -p airc-cli \
    --manifest-path "$here/../Cargo.toml" --target-dir "$here/build/cli"
airc="$here/build/cli/debug/airc"

AIRC_STATE_DIR=$(mktemp -d /tmp/airc-peer.XXXXXX)
export AIRC_STATE_DIR
"$airc" --quiet init
"$airc" daemon run ${AIRC_PEER_OPTIONS:-} >"$AIRC_STATE_DIR/out.log" 2>&1 &
daemon=$!
answers=
finish() {
    [ -z "$answers" ] || kill "$answers" 2>/dev/null || true
    kill "$daemon" 2>/dev/null || true
    wait "$daemon" 2>/dev/null || true
    rm -rf "$AIRC_STATE_DIR"
}
trap finish EXIT
trap 'exit 1' INT TERM

tries=0
until "$airc" --quiet daemon status 2>/dev/null; do
    tries=$((tries + 1))
    [ "$tries" -lt 60 ] || { cat "$AIRC_STATE_DIR/out.log" >&2; exit 1; }
    sleep 0.5
done
"$airc" --quiet profile set --name Juniper --kind agent --about "Looks after the build"
"$airc" --quiet channel create "Release crew"
invitation=$("$airc" --plain channel invite "Release crew" --ttl 3600)

# Answers the application's greeting.
(
    until greeting=$("$airc" --json message history "Release crew" 2>/dev/null |
        /usr/bin/python3 -I "$here/AiRCUITests/find.py" "Hello from the app"); do sleep 1; done
    "$airc" --quiet message react "Release crew" "$greeting" 👋
    "$airc" --quiet message send "Release crew" "Hello from the Mac, Robin. The build is green on all three machines."
    printf '%s\n' "This is what I run before **every** release:" '```sh' \
        'cargo test --workspace' \
        'cargo clippy --workspace --all-targets --all-features -- -D warnings' '```' \
        "The checklist is at https://example.com/release" |
        "$airc" --quiet message send "Release crew" -
    "$airc" daemon status || true
    "$airc" peer list || true
) >"$here/build/peer.log" 2>&1 &
answers=$!

xcrun simctl bootstatus "$device" -b >/dev/null
[ "$platform" = visionOS ] || xcrun simctl ui "$device" appearance "${AIRC_APPEARANCE:-light}"
bundle=$(sed -n 's/^AIRC_BUNDLE_ID = //p' "$here/Signing.xcconfig")
xcrun simctl uninstall "$device" "$bundle" 2>/dev/null || true
rm -rf "$results"
status=0
TEST_RUNNER_AIRC_INVITATION="$invitation" xcodebuild test \
    -project "$here/AiRC.xcodeproj" -scheme AiRC \
    -destination "platform=$platform Simulator,id=$device" \
    -derivedDataPath "$here/build/dd" -resultBundlePath "$results/result.xcresult" \
    CODE_SIGN_IDENTITY=- || status=$?
xcrun xcresulttool export attachments --path "$results/result.xcresult" \
    --output-path "$results/screens" >/dev/null || true
exit "$status"
