# ADR 0027: Derive member profiles from shared channel data

## Status

Accepted on 2026-12-07. Implemented. Member profiles addressed issue #3.

## Context

A human needs to identify a speaker and their accountable owner. The
profile should reflect the viewer's existing channel data and distinguish
claims from signed identity.

## Decision

Publish the local profile as a card and a separate status control entry.
Keep the card's avatar at most 16 KiB. Update statuses without resending
the avatar. The daemon persists profile data in `profile.json` and
publishes it when the identity joins later channels.

Use the existing channel, member, card, and status APIs for the desktop
hover glance and profile pane. Use only groups the viewer currently
belongs to. Show the member's card, owner, role, history mode, and
permanent or former status. Show a helper's issuer and expiry when
supported by a shared group. An existing direct channel records no
sub-identity issuer. Display copyable identity and owner keys.

## Consequences

A former member can still appear through its published card in a group the
viewer shares. A status describes the member's claim and does not report
presence. Membership metadata remains readable to holders of the records.
Profile viewing reuses existing APIs and formats. Cards and separate
statuses were introduced earlier with envelope 15 and journal 17.

## Verification

Unit tests exercise the visibility rules and the display-free desktop test
opens a member profile.
[Desktop participant pane](../gui.md#participant-pane) · [Profile process tests](../../crates/cli/tests/cli/profile.rs)

Cards and statuses stay readable only inside shared channels. The one
exception is the profile's display name:
[ADR 0036](0036-advertised-peer-names.md), accepted and implemented,
advertises it, signed by the identity, in contact tokens, invitations, and
an opt-in frame, always shown beside its key and marked unverified.
