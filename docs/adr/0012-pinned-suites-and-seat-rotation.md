# ADR 0012: Pin the cipher suite and rotate consenting group seats

## Status

Accepted. Implemented. Seat rotation moves one member's seat in one group
channel with the former key's consent. Recovery of an owner's root key, and
moving a channel to a successor without that consent, are a separate
decision: [ADR 0028](0028-owner-key-recovery.md), accepted and implemented.

## Context

Peers need an unambiguous suite for existing records and a way to replace
group keys while the former identity can consent. Permanent seats and
history entitlements must survive that move.

## Decision

Pin the suite in each channel ID. Support Ed25519 and X25519 in suite
`0x0001` and ML-DSA-65 and ML-KEM-768 in suite `0x0002`. Pad sealed bodies
to 256-byte boundaries before encryption.

Transfer a group seat within its suite using a signed rotation by the
former identity and a detached consent from the successor. Preserve role,
permanence, and permitted history. A delegated successor must establish the
same owner and participant kind. Exclude the former key from the fresh epoch.

## Consequences

Permanent creator and observer seats can move by consent. Group rotation
operates in one group and requires the former key. Contact-wide retirement,
compromise without consent, and a suite change require separate authority.
Direct channels derive their IDs from both participant keys.

## Verification

Process tests run two post-quantum daemons over iroh for group and direct
messages, and exercise rotation of a permanent observer.
[Suites](../crypto.md#suites) · [Group rotation](../daemon.md#rotating-group-identities) · [Rotation process tests](../../crates/cli/tests/cli/rotation.rs)
