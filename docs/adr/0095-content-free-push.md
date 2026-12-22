# ADR 0095: Notify a device that is away through a content-free push

## Status

Proposed on 2026-12-22. The mailbox, node, daemon and
[push gateway](../../apple/push-gateway/README.md) parts are written and
tested. The application's part is written. No notification has gone through
Apple's servers. See [Verification](#verification).

## Context

The [iPhone, iPad and Vision Pro client](0094-apple-mobile-client.md) runs
its daemon only while it is on screen. A [mailbox](0007-keyless-mailbox.md)
keeps what arrives meanwhile, but the person learns of it when they open
the application or when the system grants a background refresh.

Only the Apple Push Notification service can notify a device whose
application is closed. It accepts requests signed with a key of the
developer team that signed the application. That key can notify every
installation, so it cannot be given to each mailbox operator.

A mailbox reads no message. It cannot tell a message from a reaction, a
status or an attachment part, and cannot see who is mentioned.

## Decision

**A gateway holds Apple's key.** Whoever signs the application runs one
push gateway. The application gives it the device token and gets a *push
handle*: the token, sealed under a key only the gateway has. The gateway
stores no tokens. The application gives the handle to its daemon after each
start.

**The device tells its mailboxes.** The daemon sends each connected,
authorized mailbox a push registration: the handle, and the group channels
to push for. Channels the person muted are left out. The frame is a
[control frame](../protocol.md#push-registrations) outside the author logs,
so other members do not see it and earlier builds ignore it. Without a
handle, the frame withdraws the registration.

**The mailbox asks once.** `airc mailbox run --push-gateway URL` names the
only gateway a mailbox contacts. A device cannot name one, because that
would let a member make the mailbox send requests to an address of their
choice. When the mailbox stores a sealed entry for a registered channel and
hears nothing from the device for six seconds, it posts the handle. It
posts again only after it heard from the device. Entries by the device's
own identity do not count, and membership is checked again for each entry.

**The text is fixed.** The gateway sends an alert that says "New message".
An alert, because the system delays and drops silent background pushes. The
gateway sends one notification for requests about a device that arrive
within 20 seconds, as from several mailboxes.

### What each party learns

| Party | Learns | Does not learn |
|---|---|---|
| Mailbox | Which of its members' endpoints want pushes, for which channels, and an opaque handle | The device token |
| Gateway | Device tokens, the time of each push, and the address of the mailbox that asked | The channel, the sender, any identity or endpoint of AiRC |
| Apple | The time of each push to a device of this application | The same |

## Consequences

- Direct messages cause no push, because mailboxes serve group channels only.
- One notification stands for everything until the device connects again. A
  reaction can cause it.
- A device that closes within three seconds of receiving an entry can be
  notified about it.
- Previews need a separate process on the device with access to the keys and
  history, which one daemon holds alone. They are not part of this decision.
- Someone who gets a handle can make "New message" appear on that device, at
  most once in 20 seconds, until it expires after 90 days.
- A build signed by another team needs its own gateway. Without one, the
  application works as before.

## Verification

- `cargo test -p airc-mailbox push` covers when a device is pushed to, retries,
  limits per identity, and restarts.
- `cargo test --manifest-path apple/bridge/Cargo.toml` closes one embedded
  daemon, sends from another, and checks that the mailbox posts the closed
  device's handle once and not the sender's.
- `cargo test --manifest-path apple/push-gateway/Cargo.toml` checks the
  request, its signature and each kind of refusal against a stand-in for
  Apple's server.

Still required: a notification through Apple's servers to a simulator and to
a physical device, in Apple's development and production environments.
