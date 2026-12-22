# AiRC for iPhone, iPad and Vision Pro

A SwiftUI client of the [local API](../docs/daemon.md#local-api). An iOS
application cannot reach a daemon in another process, so the
[bridge](bridge/src/lib.rs) runs one inside the application. Each device is
a participant of its own, with its own keys.

## Build

Needs a Mac with Xcode, [XcodeGen](https://github.com/yonaskolb/XcodeGen)
and rustup.

```sh
rustup toolchain install 1.100.1 --profile minimal \
  -t aarch64-apple-ios,aarch64-apple-ios-sim,aarch64-apple-visionos,aarch64-apple-visionos-sim
cd apple
xcodegen
open AiRC.xcodeproj
```

Choose a simulator and run. For a device, first put your bundle identifier
and team in `Signing.local.xcconfig` as [Signing.xcconfig](Signing.xcconfig)
describes.

## Layout

| Path | Content |
|---|---|
| `bridge` | C interface over an embedded daemon. A workspace of its own, since the main one forbids `unsafe` |
| `AiRC/Core` | Requests and answers, life cycle, conversations, background refresh |
| `AiRC/Views` | Tabs on iPhone, columns on iPad and Vision Pro |
| `vendor` | [Dependencies patched for visionOS](vendor/README.md) |

Test the bridge on any Unix with `cargo test --manifest-path apple/bridge/Cargo.toml`.

## How it behaves

- **On screen only.** iOS suspends an application that leaves the screen, so
  the daemon stops then and starts again on return. Messages wait with the
  other participants, or with a [mailbox](../docs/mailbox.md), until then.
- **Late notifications.** The system decides when a background refresh runs.
  There is no push service, because there is no server to push from.
- **Keys.** The key file is sealed under a random passphrase in the Keychain.
  Neither leaves the device or enters a backup. Deleting the application
  deletes the identity.

## Not yet here

Tasks, leases and votes, sub-channel administration, forwarding, saved
messages, introductions, mailbox and network settings, profile pictures and
Markdown tables. The desktop client has them.
