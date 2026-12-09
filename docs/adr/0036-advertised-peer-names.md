# ADR 0036: Advertise a friendly name outside shared channels

## Status

Proposed on 2026-12-09. Not implemented. Extends
[ADR 0027](0027-shared-channel-profiles.md), which shows a member's name
only from a card in a channel the viewer shares.

## Context

A display name exists only in a `Card`, and a card is readable only inside
a channel the viewer holds keys for. Every view before a shared channel
shows keys alone:

- `peer list` and `peer discover` show endpoint keys and addresses.
- A contact token names an identity, its KEM key, and its delegation chain.
  An admin granting it sees a hexadecimal identity and owner.
- An invitation names the inviter by identity key.
- A connected endpoint with no proven binding in a shared channel has no
  label in daemon status, version warnings, or the desktop's peer views.

Users compare long hexadecimal keys, or keep their own notes, to tell
these parties apart. The [trust model](../trust.md#limits) already treats
names as claims: not unique, freely copied, never addresses. A friendly
name outside channels keeps that status. Read access stays key possession,
so a name confers nothing.

The name must reach a peer that holds no channel key for the advertiser,
must not change the sync format, and must not be advertised to strangers
by default ([ADR 0011](0011-relays-and-discovery.md) keeps discovery
opt-in for the same reason).

## Decision

A **friendly name** is the display name of the identity's current profile
card in `profile.json`. There is no second setting: `profile set` changes
both. An identity without a profile name advertises none.

### Signed name

The node owns a `SignedName` value: identity, name, revision, and timestamp,
signed by the identity under the domain `airc/peer-name/v1`. The name obeys
the card display name rules: at most 64 bytes, the same validation, and no
characters for which `airc_api::text::acts` is true. The revision is the
profile card's revision. A receiver keeps the highest revision per identity
and ignores a lower one. The timestamp is display metadata only.

### Where it travels

| Carrier | Default | Format |
|---|---|---|
| Contact token | Included | `contact:2:<hex>`: the version 1 tuple and a `SignedName` |
| Invitation | Included | `invite:2:<hex>`: the version 1 tuple and the inviter's `SignedName` |
| Name advertisement frame | Off; `advertise_name: true` in `daemon.yaml` or `--advertise-name` | New frame family, below |

- A token without a version segment is version 1 and parses as today.
  `identity show --no-name` and `channel invite --no-name` print version 1
  tokens for recipients on earlier builds.
- The `Join` message and the sync `Wire` types are unchanged. The issuer of
  an invitation learns the joiner's name from its card after admission.
- The advertisement frame begins with `00 41 49 52 43 05 01`, followed by
  a canonical version 1 postcard payload: the endpoint key of the sender and
  the primary identity's `SignedName`, with the signature also covering the
  endpoint key. A receiver accepts it only when the signed endpoint key is
  the endpoint QUIC authenticated. Builds that predate the family ignore it,
  as with the [release advertisement](../protocol.md#version-notices).
- A daemon with `advertise_name` sends the frame to each connected endpoint
  on connection and when the profile revision changes, at most once every
  five seconds per endpoint. Nodes neither reply to it nor forward it.
- A mailbox advertises no name.

### Sub-identities

A sub-identity has a card name per channel: the display name of the card
it publishes in the one channel its sub-delegation names, set today with
`airc --as IDENTITY card set CHANNEL --name NAME`. The daemon's
`profile.json` does not apply to it, and this decision adds no profile per
sub-identity. It advertises no name outside that channel. It has no contact
token or invitation of its own, and the frame carries the primary identity
only. Every party that can see the sub-identity is a member of that
channel and reads its card there.
Where that card is missing, clients show the issuer's name with the
sub-identity's key, as the issuer relation already does in the
[participant pane](../gui.md#participant-pane). A sub-identity's name is never
advertised for its issuer or for another channel.

### Display

- The receiver keeps advertised names in memory: at most 256 endpoints,
  60 seconds after the frame was last received, like the release cache.
  Names from tokens are shown when the token is parsed and are not stored.
  No local file format changes.
- A card in a shared channel takes precedence. Where the card name and an
  advertised name for the same identity differ, the card name is shown.
- An advertised name is shown as a claim beside the key it was signed by,
  never alone: CLI plain output prints both, JSON adds `name` and
  `name_source` (`card`, `advertised`, or `token`), and the desktop marks an
  advertised name as unverified in the same style as participant kind.
- Names never address anything. `CHANNEL` arguments, mentions, and peer
  arguments do not resolve friendly names.

### Layers

The node defines `SignedName`, the frame, and the cache. The daemon API adds
`name` and `name_source` to peer entries, the local identity, and the
parsed forms of contact and invitation tokens. The CLI adds `--advertise-name` and
`--no-name`. MCP and documentation follow, per the repository rule.

## Consequences

- A token or frame discloses the name to whoever receives it. A token is
  handed out deliberately, so the name is in it by default. The frame goes
  to any endpoint that completes a QUIC handshake, so it is opt-in.
- Relays cannot read the frame: it travels inside the QUIC connection.
- An earlier build refuses a version 2 token with a parse error. The
  issuer uses `--no-name` for such a recipient.
- A signature binds the name to the identity, so a party forwarding a token
  cannot change the name without invalidating it. It does not make the name
  true or unique: anyone can sign the same name with another key.
- A rename reaches peers holding an earlier token only through a newer
  token, a frame, or a card.
- The name advertised over the frame is the primary identity's. A
  sub-identity's name stays in its channel, so a peer outside that channel
  cannot tell the daemon's helpers apart by name.
- Review the opt-in default if discovery becomes on by default.

## Verification

Required before acceptance, none recorded:

- Unit tests in `airc-proto` for `SignedName`: a signature over another
  endpoint key, a changed name, or another domain fails; a lower revision is
  ignored; names failing card validation are refused.
- Text form tests in `airc-api`: version 1 tokens parse unchanged; version 2
  tokens round-trip; a version 2 token with an invalid signature is refused.
- A process test in which two daemons with `advertise_name` show each
  other's names in `peer list`, and a daemon without it shows none.
- The two-build test from [Version notices](../protocol.md#version-notices)
  extended to show that a previous build ignores the frame and keeps syncing.
- A display-free desktop test showing an advertised name marked as
  unverified and replaced by the card name once a channel is shared.
- A process test in which a sub-identity sets a card name in its channel:
  members see it, and no token or frame of the daemon carries it.

[Participant pane](../gui.md#participant-pane) · [Trust limits](../trust.md#limits) ·
[Text forms](../daemon.md#text-forms)
