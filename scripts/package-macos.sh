#!/bin/sh
# Builds AiRC.app and a disk image of the desktop client with cargo-packager.
# The bundle also holds the airc command, which the client installs at
# ~/.local/bin/airc before it starts the daemon.
#
#   scripts/package-macos.sh
#
# Output: target/packager/AiRC.app and target/packager/AiRC_VERSION_ARCH.dmg.
#
# Signing. The identity is read from the keychain at each run and is written
# only under target/, which Git ignores:
#   AIRC_SIGNING_IDENTITY  the identity to sign with, or "-" for an ad hoc
#                          signature. Unset: the first "Developer ID
#                          Application" identity of the keychain, else the
#                          first identity valid for code signing, else ad hoc.
# An image opens on other machines without a warning only when it is signed
# with a "Developer ID Application" identity and notarized.
#
# Notarization. cargo-packager submits the app when one of these is set:
#   APPLE_KEYCHAIN_PROFILE                 a profile of `notarytool store-credentials`
#   APPLE_ID, APPLE_PASSWORD, APPLE_TEAM_ID
#   APPLE_API_KEY, APPLE_API_ISSUER, APPLE_API_KEY_PATH
set -eu

[ "$(uname -s)" = Darwin ] || { echo "package-macos: macOS only" >&2; exit 1; }
cargo packager --version >/dev/null 2>&1 || {
    echo "package-macos: cargo-packager is missing: cargo install cargo-packager --locked" >&2
    exit 1
}

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

identities() { security find-identity -v -p codesigning 2>/dev/null | sed -n 's/^ *[0-9]*) [0-9A-F]* "\(.*\)"$/\1/p'; }
identity=${AIRC_SIGNING_IDENTITY-}
if [ -z "$identity" ]; then
    identity=$(identities | grep '^Developer ID Application' | head -n 1 || true)
fi
if [ -z "$identity" ]; then
    identity=$(identities | head -n 1)
fi
[ -n "$identity" ] || identity=-

case $identity in
-) echo "package-macos: no signing identity; the signature is ad hoc" >&2 ;;
"Developer ID Application"*) ;;
*) echo "package-macos: '${identity%% (*}' is no Developer ID Application identity; other machines will warn about the image" >&2 ;;
esac

cargo build --release --locked -p airc-gui -p airc-cli

version=$(cargo metadata --no-deps --format-version 1 --locked |
    python3 -c 'import json, sys; print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"] == "airc-gui"))')

out=$root/target/packager
mkdir -p "$out"
config=$out/config.json
IDENTITY=$identity VERSION=$version ROOT=$root python3 - >"$config" <<'EOF'
import json, os

root = os.environ["ROOT"]
print(json.dumps({
    # Without a name, cargo-packager 0.11.8 looks for one beside this file
    # and fails on its path.
    "name": "airc",
    "productName": "AiRC",
    "version": os.environ["VERSION"],
    "identifier": "com.github.hugoferreira.airc",
    "description": "Peer-to-peer chat and coordination for people and coding agents.",
    "category": "SocialNetworking",
    "licenseFile": os.path.join(root, "LICENSE"),
    "binariesDir": os.path.join(root, "target", "release"),
    "binaries": [{"path": "airc-gui", "main": True}, {"path": "airc", "main": False}],
    "outDir": os.path.join(root, "target", "packager"),
    "icons": [os.path.join(root, "crates", "gui", "assets", "icon", "airc.icns")],
    "macos": {"signingIdentity": os.environ["IDENTITY"], "minimumSystemVersion": "11.0"},
}, indent=2))
EOF

# The image's window is laid out by Finder, which needs the Automation
# permission for the terminal. Without it the image is made with Finder's
# default layout.
rm -f "$out"/*.dmg
if ! cargo packager --config "$config" --formats app --formats dmg; then
    echo "package-macos: retrying without the Finder layout of the image" >&2
    rm -f "$out"/*.dmg
    CI=true cargo packager --config "$config" --formats app --formats dmg
fi
ls -1 "$out"/*.dmg
