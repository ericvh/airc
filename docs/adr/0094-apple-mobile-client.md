# ADR 0094: Run the daemon inside the iPhone, iPad and Vision Pro app

## Status

Proposed on 2026-12-22. A [SwiftUI client and its bridge](../../apple/README.md)
are written. The bridge is tested. See [Verification](#verification) for
what remains.

## Context

The [desktop client](0009-desktop-daemon-client.md) reaches a daemon in
another process over a socket. An iOS or visionOS application cannot start
a process, and iOS suspends it seconds after it leaves the screen. Its
container path is longer than a Unix socket address holds. The desktop's
egui layout assumes a wide window, a pointer and a keyboard.

## Decision

Build a native SwiftUI client. Embed the daemon in the application and let
the client use the local API over connections made inside the process. The
daemon creates no socket, so no other process can reach it. A C interface
in its own workspace holds the only `unsafe` code.

Each device is a participant with its own keys. Two devices never share an
identity: both would sign the same log positions. An owner can
[delegate](../trust.md) to a device to show whose it is.

Seal the key file under a random passphrase kept in the Keychain for this
device only. Exclude the state directory from backups, since a restored
copy would put the identity under a [signing hold](../daemon.md#signing-hold).

Stop the daemon when the application leaves the screen and start it on
return. Use the system's background refresh to catch up and notify.

## Consequences

- The client needs no Mac, account or server, and works offline.
- Messages wait with other participants or a [mailbox](0007-keyless-mailbox.md)
  while every device that holds them is away.
- Notifications can be late. Prompt ones would need a push service that
  learns when a device has something to fetch. Review this decision if one
  is proposed.
- Losing the device or deleting the application loses that identity.
- `netdev` and `netwatch` are [patched for visionOS](../../apple/vendor/README.md)
  until the published crates support it.

## Verification

`cargo test --manifest-path apple/bridge/Cargo.toml` runs two embedded
daemons through the C interface in directories longer than a socket
address. It covers invitation, messages in both directions, a stop and
restart that misses a message, and each start failure as a reply.

Still required: delivery between a physical device and a desktop over
relays, background refresh on a device, and battery use.
