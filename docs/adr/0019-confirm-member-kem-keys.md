# ADR 0019: Require member confirmation of asserted KEM keys for direct channels

## Status

Accepted. Implemented with envelope 17 and sync 8.

## Context

A group operator or admin states the member's KEM public key in an
admission. Other members need evidence from that member before using the
asserted key to open a direct channel.

## Decision

Reject local group writes with `wrong_key` if the admission records a KEM
key different from the node's own. To open a direct channel from a group
record, require a version 17 or newer entry signed by the member under
that admission. A creator's signature on its own key also qualifies.
Enforce the build boundary with sync 8.

## Consequences

Older signed entries stay readable and give no confirmation of a key
asserted by another member. A verified contact token provides a route
before group confirmation arrives. Already tracked direct channels keep
their keys. A modified recipient can still disclose messages addressed to
its own identity.

## Verification

Check group writes with both matching and mismatched admission keys,
direct-channel refusal before confirmation, and success following a
qualifying entry or with a contact token.
[KEM confirmation boundary](../trust.md#limits) · [Direct channel commands](../daemon.md#commands)
