#!/bin/sh
# Builds the Rust bridge for the platform Xcode builds, as a build phase.
set -eu

case "$PLATFORM_NAME" in
    iphoneos) target=aarch64-apple-ios ;;
    iphonesimulator) target=aarch64-apple-ios-sim ;;
    xros) target=aarch64-apple-visionos ;;
    xrsimulator) target=aarch64-apple-visionos-sim ;;
    *) echo "error: no Rust target for $PLATFORM_NAME" >&2; exit 1 ;;
esac

toolchain=1.100.1
cargo="$HOME/.cargo/bin/cargo"
if [ ! -x "$cargo" ]; then
    echo "error: Rust is missing. Install it from https://rustup.rs" >&2
    exit 1
fi

profile=debug
[ "$CONFIGURATION" = Debug ] || profile=release
output="$SRCROOT/build/rust"

# Xcode's variables name the device SDK, which would break the build scripts
# and macros that run on this Mac, so cargo starts from a clean environment.
env -i HOME="$HOME" USER="$USER" TMPDIR="${TMPDIR:-/tmp}" \
    PATH="$HOME/.cargo/bin:/usr/bin:/bin:/usr/sbin:/sbin" \
    DEVELOPER_DIR="$DEVELOPER_DIR" \
    IPHONEOS_DEPLOYMENT_TARGET="${IPHONEOS_DEPLOYMENT_TARGET:-18.0}" \
    XROS_DEPLOYMENT_TARGET="${XROS_DEPLOYMENT_TARGET:-2.0}" \
    "$cargo" "+$toolchain" build --locked --lib \
    --manifest-path "$SRCROOT/bridge/Cargo.toml" \
    --target "$target" --target-dir "$output" \
    $([ "$profile" = debug ] || echo --release)

mkdir -p "$BUILT_PRODUCTS_DIR"
cp "$output/$target/$profile/libairc_apple.a" "$BUILT_PRODUCTS_DIR/"
