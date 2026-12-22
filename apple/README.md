# AiRC for iPhone, iPad and Vision Pro

A SwiftUI client of the [local API](../docs/daemon.md#local-api). An iOS
application cannot reach a daemon in another process, so the
[bridge](bridge/src/lib.rs) runs one inside the application. Each device is
a participant of its own, with its own keys.

| iPhone | iPad |
|---|---|
| <img src="images/iphone.jpg" width="260" alt="A channel on iPhone, with a reaction, a code block and a link"> | <img src="images/ipad.jpg" width="520" alt="The same channel on iPad in dark mode, beside the list of conversations"> |

<img src="images/vision.jpg" width="800" alt="The channel in a window on Vision Pro">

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

Push notifications need a paid Apple developer membership and a running
[push gateway](push-gateway/README.md). Set `AIRC_ENTITLEMENTS` and
`AIRC_PUSH_GATEWAY_HOST` in the same file. Without them, the application
builds and runs without pushes.

## Test

```sh
apple/AiRCUITests/run.sh <simulator UDID>    # `xcrun simctl list devices` shows them
```

The interface tests run the application against an `airc` daemon on the Mac,
which has a temporary state directory. They first delete AiRC, with its
identity, from that simulator. Joining looks for the other participant over
the network and usually takes seconds, sometimes minutes.

Test the bridge on any Unix with `cargo test --manifest-path apple/bridge/Cargo.toml`.

## Layout

| Path | Content |
|---|---|
| `bridge` | C interface over an embedded daemon. A workspace of its own, since the main one forbids `unsafe` |
| `AiRC/Core` | Requests and answers, life cycle, conversations, background refresh |
| `AiRC/Views` | Tabs on iPhone, columns on iPad and Vision Pro |
| `AiRCUITests` | Interface tests, and the script that runs them |
| `push-gateway` | [Service that sends the push notifications](push-gateway/README.md) |
| `vendor` | [Dependencies patched for visionOS](vendor/README.md) |

## How it behaves

- **On screen only.** iOS suspends an application that leaves the screen, so
  the daemon stops then and starts again on return. Messages wait with the
  other participants, or with a [mailbox](../docs/mailbox.md), until then. On Vision
  Pro the Home View does not take the application off the screen.
- **Notifications.** A mailbox with a push gateway has the device notified at
  once, with the text "New message". Otherwise the system decides when a
  background refresh looks for messages, so notifications are late. Direct
  messages always use the refresh, since mailboxes serve group channels only.
- **Keys.** The key file is sealed under a random passphrase in the Keychain.
  Neither leaves the device or enters a backup. Deleting the application
  deletes the identity.

- **Invitation codes.** A channel's details show an invitation as a QR code,
  valid once and for 10 minutes. iPhone and iPad scan it. Vision Pro shows
  codes but joins by pasting, since visionOS lets applications read codes
  only under an enterprise licence. A hybrid channel's compact invitation
  fits in one code. Others are cut into parts that take turns, in the format
  that [InvitationCode](AiRC/Core/InvitationCode.swift) describes.

## Not yet here

Tasks, leases and votes, sub-channel administration, forwarding, saved
messages, introductions, mailbox and network settings, profile pictures and
Markdown tables. The desktop client has them.
