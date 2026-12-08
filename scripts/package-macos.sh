#!/usr/bin/env bash
# Builds AiRC.app, a disk image of it, and a zip of the airc command.
#
#   scripts/package-macos.sh [--arch native|aarch64|x86_64|universal] [--skip-build] [--sign]
#
# Output in target/macos:
#   AiRC.app                                 the desktop client, with the airc command beside
#                                            it in Contents/MacOS; the client installs the
#                                            command at ~/.local/bin/airc
#   AiRC-<version>-macos-<arch>.dmg          AiRC.app on a drag-to-Applications disk image
#   airc-<version>-macos-<arch>.zip          the airc command with the licence
#
# --arch defaults to the host's architecture. universal joins aarch64 and x86_64 with lipo
# and needs both Rust targets (rustup target add aarch64-apple-darwin x86_64-apple-darwin).
# --skip-build packages the binaries already under <cargo target dir>/<rust-target>/release.
#
# Signing. Without --sign every program gets an ad hoc signature: Apple silicon runs no
# unsigned code, and other machines block the first launch of a downloaded copy
# (docs/gui.md, "Opening an unsigned build"). --sign signs the programs, the bundle and
# the image with the hardened runtime and a secure timestamp, using AIRC_SIGNING_IDENTITY
# (a "Developer ID Application" name or its SHA-1 hash), else the keychain's first
# "Developer ID Application" identity.
#
# Notarization. With --sign and one of these credentials, the app is notarized and stapled
# before the image is made, then the image is notarized and stapled, and the zip is
# notarized (a zip cannot be stapled):
#   APPLE_KEYCHAIN_PROFILE                     a profile of `xcrun notarytool store-credentials`
#   APPLE_API_KEY, APPLE_API_ISSUER, APPLE_API_KEY_PATH
#                                              an App Store Connect API key: its ID, its
#                                              issuer ID, and the .p8 file
#   APPLE_ID, APPLE_PASSWORD, APPLE_TEAM_ID    an Apple ID with an app-specific password
set -euo pipefail

[ "$(uname -s)" = Darwin ] || { echo "package-macos: macOS only" >&2; exit 1; }

ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
HERE=$ROOT/scripts/macos
BUNDLE_ID=com.github.hugoferreira.airc
# Keep in sync with LSMinimumSystemVersion in scripts/macos/Info.plist.in.
export MACOSX_DEPLOYMENT_TARGET=11.0

say() { echo "==> $*"; }
fail() { echo "package-macos: $*" >&2; exit 1; }

ARCH=native
SKIP_BUILD=0
SIGN=0
while [ $# -gt 0 ]; do
    case $1 in
    --arch) ARCH=${2:?--arch needs a value}; shift 2 ;;
    --skip-build) SKIP_BUILD=1; shift ;;
    --sign) SIGN=1; shift ;;
    -h | --help) awk 'NR > 1 && !/^#/ { exit } NR > 1 { sub(/^# ?/, ""); print }' "$0"; exit 0 ;;
    *) echo "package-macos: unknown argument: $1" >&2; exit 2 ;;
    esac
done
if [ "$ARCH" = native ]; then
    case $(uname -m) in
    arm64) ARCH=aarch64 ;;
    x86_64) ARCH=x86_64 ;;
    *) fail "unknown host architecture $(uname -m)" ;;
    esac
fi
case $ARCH in
universal) TARGETS=(aarch64-apple-darwin x86_64-apple-darwin); WANT=(arm64 x86_64) ;;
aarch64) TARGETS=(aarch64-apple-darwin); WANT=(arm64) ;;
x86_64) TARGETS=(x86_64-apple-darwin); WANT=(x86_64) ;;
*) echo "package-macos: unknown --arch $ARCH" >&2; exit 2 ;;
esac

# ---- Signing and notarization settings ----------------------------------------------------
SIGN_IDENTITY=
NOTARY=()
if [ "$SIGN" = 1 ]; then
    SIGN_IDENTITY=${AIRC_SIGNING_IDENTITY:-}
    if [ -z "$SIGN_IDENTITY" ]; then
        SIGN_IDENTITY=$(security find-identity -v -p codesigning |
            awk '/"Developer ID Application/ { print $2; exit }')
    fi
    [ -n "$SIGN_IDENTITY" ] ||
        fail "--sign needs AIRC_SIGNING_IDENTITY or a Developer ID Application identity in the keychain"
    if [ -n "${APPLE_KEYCHAIN_PROFILE:-}" ]; then
        NOTARY=(--keychain-profile "$APPLE_KEYCHAIN_PROFILE")
    elif [ -n "${APPLE_API_KEY:-}" ] && [ -n "${APPLE_API_ISSUER:-}" ] && [ -n "${APPLE_API_KEY_PATH:-}" ]; then
        NOTARY=(--key "$APPLE_API_KEY_PATH" --key-id "$APPLE_API_KEY" --issuer "$APPLE_API_ISSUER")
    elif [ -n "${APPLE_ID:-}" ] && [ -n "${APPLE_PASSWORD:-}" ] && [ -n "${APPLE_TEAM_ID:-}" ]; then
        NOTARY=(--apple-id "$APPLE_ID" --password "$APPLE_PASSWORD" --team-id "$APPLE_TEAM_ID")
    else
        say "signed without notarization: no notarization credentials are set"
    fi
else
    say "no --sign: ad hoc signatures, no notarization; other machines block the first launch of a downloaded copy"
fi

# sign_code <path> [identifier]: Developer ID with the hardened runtime and a secure
# timestamp, else an ad hoc signature.
sign_code() {
    local args=(--force)
    if [ -n "$SIGN_IDENTITY" ]; then
        args+=(--sign "$SIGN_IDENTITY" --options runtime --timestamp)
    else
        args+=(--sign - --timestamp=none)
    fi
    if [ -n "${2:-}" ]; then args+=(--identifier "$2"); fi
    codesign "${args[@]}" "$1"
}

# notarize <path>: submits and waits up to 30 minutes. A rejection or a timeout fails the
# build and prints Apple's log.
notarize() {
    local out id status
    out=$(xcrun notarytool submit "$1" "${NOTARY[@]}" --wait --timeout 30m --output-format json || true)
    echo "$out"
    id=$(printf '%s' "$out" | plutil -extract id raw -o - - 2>/dev/null || true)
    status=$(printf '%s' "$out" | plutil -extract status raw -o - - 2>/dev/null || true)
    if [ "$status" != Accepted ]; then
        [ -z "$id" ] || xcrun notarytool log "$id" "${NOTARY[@]}" >&2 || true
        fail "notarization of $1 was not accepted"
    fi
}

# retry <command...>: stapling fails with error 65 for a while after Apple accepts a
# submission, and validation can lose its connection to Apple.
retry() {
    local i
    for i in 1 2 3 4 5 6; do
        if "$@"; then return 0; fi
        echo "package-macos: '$*' failed (attempt $i), retrying" >&2
        sleep "${STAPLE_RETRY_SLEEP:-20}"
    done
    fail "'$*' failed"
}

staple() {
    retry xcrun stapler staple "$1"
    retry xcrun stapler validate "$1"
}

# ---- Build ---------------------------------------------------------------------------------
cd "$ROOT"
METADATA=$(cargo metadata --no-deps --format-version 1 --locked)
VERSION=$(python3 -c 'import json, sys; print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"] == "airc-gui"))' <<<"$METADATA")
# Cargo's own directory, which CARGO_TARGET_DIR or a configuration file can move.
TARGET_DIR=$(python3 -c 'import json, sys; print(json.load(sys.stdin)["target_directory"])' <<<"$METADATA")
WORK=$ROOT/target/macos
APP=$WORK/AiRC.app
DMG=$WORK/AiRC-$VERSION-macos-$ARCH.dmg
ZIP=$WORK/airc-$VERSION-macos-$ARCH.zip
ICNS=$ROOT/crates/gui/assets/icon/airc.icns

say "AiRC $VERSION for macOS ($ARCH)"
if [ "$SKIP_BUILD" = 0 ]; then
    args=()
    for t in "${TARGETS[@]}"; do args+=(--target "$t"); done
    cargo build --release --locked -p airc-gui -p airc-cli "${args[@]}"
fi

rm -rf "$WORK"
mkdir -p "$WORK/bin"
for bin in airc-gui airc; do
    inputs=()
    for t in "${TARGETS[@]}"; do inputs+=("$TARGET_DIR/$t/release/$bin"); done
    # lipo skips a missing input without an error, which would make a one-architecture
    # universal program.
    for i in "${inputs[@]}"; do [ -s "$i" ] || fail "missing $i"; done
    lipo -create -output "$WORK/bin/$bin" "${inputs[@]}"
    lipo -info "$WORK/bin/$bin"
done
BUILD_VERSION=$("$WORK/bin/airc" --version | awk '{ print $NF }')

# ---- AiRC.app ------------------------------------------------------------------------------
say "assembling $APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources/Licenses"
# The client keeps the name airc-gui: on a case-insensitive volume AiRC and airc would be
# one file.
cp "$WORK/bin/airc-gui" "$APP/Contents/MacOS/airc-gui"
cp "$WORK/bin/airc" "$APP/Contents/MacOS/airc"
cp "$ICNS" "$APP/Contents/Resources/AiRC.icns"
cp "$ROOT/LICENSE" "$APP/Contents/Resources/Licenses/LICENSE"
cp "$ROOT/crates/gui/assets/fonts/OFL.txt" "$APP/Contents/Resources/Licenses/Lato-OFL.txt"
sed -e "s/@VERSION@/$VERSION/g" -e "s/@BUILD_VERSION@/$BUILD_VERSION/g" \
    "$HERE/Info.plist.in" >"$APP/Contents/Info.plist"
plutil -lint "$APP/Contents/Info.plist"
printf 'APPL????' >"$APP/Contents/PkgInfo"

# Nested code first: the bundle's signature refuses an unsigned program in Contents/MacOS.
# The client copies airc to ~/.local/bin; its signature is embedded, so the copy keeps it.
sign_code "$APP/Contents/MacOS/airc" "$BUNDLE_ID.cli"
sign_code "$APP"
codesign --verify --strict --deep --verbose=2 "$APP"
if [ -n "$SIGN_IDENTITY" ]; then
    # Match a captured string: grep -q closing a pipe can end codesign with SIGPIPE.
    for code in "$APP" "$APP/Contents/MacOS/airc"; do
        info=$(codesign --display --verbose=2 "$code" 2>&1)
        grep -q 'flags=.*runtime' <<<"$info" || fail "$code lacks the hardened runtime"
        grep -q '^Timestamp=' <<<"$info" || fail "$code lacks a secure timestamp"
    done
fi
if [ "${#NOTARY[@]}" -gt 0 ]; then
    # The app itself is stapled, so a copy dragged out of the image opens offline.
    say "notarizing $APP"
    ditto -c -k --keepParent "$APP" "$WORK/AiRC-app.zip"
    notarize "$WORK/AiRC-app.zip"
    rm -f "$WORK/AiRC-app.zip"
    staple "$APP"
fi

# ---- Disk image ----------------------------------------------------------------------------
say "building $DMG"
VENV=$ROOT/target/dmg-venv
[ -x "$VENV/bin/python3" ] || python3 -m venv "$VENV"
"$VENV/bin/pip" install --quiet --disable-pip-version-check --require-hashes \
    -r "$HERE/dmg-requirements.txt"
"$VENV/bin/dmgbuild" -s "$HERE/dmg/settings.py" \
    -D "app=$APP" -D "readme=$HERE/dmg/README.txt" -D "icns=$ICNS" \
    AiRC "$DMG"

# Check the image as a user gets it: mount it and look inside.
MNT=$(mktemp -d)
hdiutil attach -readonly -nobrowse -mountpoint "$MNT" "$DMG" >/dev/null
trap 'hdiutil detach "$MNT" >/dev/null 2>&1 || true' EXIT
M=$MNT/AiRC.app
[ -L "$MNT/Applications" ] && [ "$(readlink "$MNT/Applications")" = /Applications ] ||
    fail "the image lacks its Applications link"
[ -s "$MNT/.DS_Store" ] && [ -s "$MNT/.VolumeIcon.icns" ] || fail "the image lacks its window layout or icon"
cmp "$HERE/dmg/README.txt" "$MNT/README.txt"
plutil -lint "$M/Contents/Info.plist"
plist() { /usr/libexec/PlistBuddy -c "Print :$1" "$M/Contents/Info.plist"; }
for key in CFBundleName CFBundleDisplayName CFBundleIconFile; do
    [ "$(plist "$key")" = AiRC ] ||
        fail "$key of Info.plist is not AiRC"
done
[ "$(plist CFBundleExecutable)" = airc-gui ] || fail "CFBundleExecutable of Info.plist is not airc-gui"
[ "$(plist CFBundleIdentifier)" = "$BUNDLE_ID" ] ||
    fail "CFBundleIdentifier of Info.plist is not $BUNDLE_ID"
cmp "$ICNS" "$M/Contents/Resources/AiRC.icns"
for arch in "${WANT[@]}"; do
    lipo "$M/Contents/MacOS/airc-gui" -verify_arch "$arch"
    lipo "$M/Contents/MacOS/airc" -verify_arch "$arch"
done
# Not --strict: the mounted HFS+ volume adds Finder information that strict verification
# rejects.
codesign --verify --deep --verbose=2 "$M"
# Each program answers with its own name, so neither has replaced the other.
[ "$("$M/Contents/MacOS/airc-gui" --version)" = "AiRC $BUILD_VERSION" ] || fail "the bundle's client is not airc-gui"
[ "$("$M/Contents/MacOS/airc" --version)" = "airc $BUILD_VERSION" ] || fail "the bundle's command is not airc"
hdiutil detach "$MNT" >/dev/null
trap - EXIT

if [ -n "$SIGN_IDENTITY" ]; then
    sign_code "$DMG"
    codesign --verify --verbose=2 "$DMG"
fi
if [ "${#NOTARY[@]}" -gt 0 ]; then
    say "notarizing $DMG"
    notarize "$DMG"
    staple "$DMG"
    # Gatekeeper's verdict on the image and on the app as a user gets it.
    spctl --assess --type open --context context:primary-signature --verbose=2 "$DMG"
    MNT=$(mktemp -d)
    hdiutil attach -readonly -nobrowse -mountpoint "$MNT" "$DMG" >/dev/null
    trap 'hdiutil detach "$MNT" >/dev/null 2>&1 || true' EXIT
    spctl --assess --type execute --verbose=4 "$MNT/AiRC.app"
    hdiutil detach "$MNT" >/dev/null
    trap - EXIT
fi

# ---- Command zip ---------------------------------------------------------------------------
say "building $ZIP"
CLI=$WORK/airc-$VERSION-macos-$ARCH
mkdir -p "$CLI"
cp "$WORK/bin/airc" "$ROOT/LICENSE" "$CLI/"
sign_code "$CLI/airc" "$BUNDLE_ID.cli"
# Without extended attributes: they would unpack as ._ files outside Finder. The
# signature is inside the program.
ditto -c -k --norsrc --noextattr --keepParent "$CLI" "$ZIP"
if [ "${#NOTARY[@]}" -gt 0 ]; then
    # Gatekeeper finds the ticket of a bare program online.
    say "notarizing $ZIP"
    notarize "$ZIP"
fi
"$CLI/airc" --version

rm -rf "$WORK/bin" "$CLI"
say "done"
ls -ldh "$APP" "$DMG" "$ZIP"
