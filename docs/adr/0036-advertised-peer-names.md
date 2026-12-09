# ADR 0036: Advertise a participant's name outside shared channels

## Status

Accepted on 2026-12-09. Extends
[ADR 0027](0027-shared-channel-profiles.md), which shows a member's name
only from a card in a channel the viewer shares.

Implemented in the node, the daemon API, the command line, MCP, and the
desktop client: `SignedName` and the name advertisement frame in
`airc-proto`, the cache in `airc-node`, contact tokens of version 2 and
invitations of version 3 in `airc_api::text`, `name` and `name_source` in
daemon status and peer entries, `unnamed_contact` in daemon status, the
flag `name` of `channel_invite`, `advertise_name` in `daemon.yaml` version
2, `--advertise-name`, `identity show --no-name`, and `channel invite
--no-name`. The desktop client shows the names in its daemon window's peer
views, the grant dialog, and the join flow, and sets `advertise_name` in
its Network form. The two-build test that a previous build ignores the
name advertisement frame has not been run; see
[Verification](#verification).

## Context

A display name exists only in a `Card`, and a card is readable only inside
a channel the viewer holds keys for. Every view before a shared channel
shows keys alone:

- `peer list` and `peer discover` show endpoint keys and addresses.
- A contact token names an identity, its KEM key, and its delegation chain.
  An admin granting it sees a hexadecimal identity and owner.
- An invitation names the inviter by identity key.
- A peer with no proven binding in a shared channel has no label in daemon
  status, version warnings, or the desktop client's peer views.

Users compare long hexadecimal keys, or keep their own notes, to tell
these participants apart. The [trust model](../trust.md#limits) already
treats names as claims: not unique, freely copied, never addresses. An
advertised name keeps that status. Read access stays key possession, so a
name confers nothing.

The name must reach a peer that holds no channel key for the advertising
identity, must not change the sync format, and must not be advertised to
strangers by default ([ADR 0011](0011-relays-and-discovery.md) keeps
discovery opt-in for the same reason).

## Decision

An identity's **advertised name** is the display name of the primary
identity's current profile card in `profile.json`. There is no second
setting: `profile set` changes both. An identity without a profile name,
or whose profile name fails the checks below, advertises none.

### Signed name

The node owns a **signed name**, `SignedName`: identity, name, and
revision, signed by the identity under the domain `airc/peer-name/v1`.
The name obeys the card display name rules: not empty, at most 64 bytes,
and no characters for which `airc_proto::text::acts` (re-exported as
`airc_api::text::acts`) is true. The revision is the profile card's
revision. A receiver keeps the highest revision per identity and ignores a
lower one. Freshness is per identity across endpoints: the cache holds an
entry per endpoint, and an endpoint whose identity has a later revision at
another endpoint shows that later name, so a rename seen at one endpoint
relabels the others. A signed name carries no time, which would tell its receiver
when the daemon last started.

The signature covers the canonical encoding of the identity, name,
revision, and an optional endpoint key, which is never
transmitted inside the `SignedName`. A name in a token is signed without an
endpoint key; a name in the frame is signed with the sender's endpoint
key. Neither verifies in place of the other.

### Where it travels

| Carrier | Default | Format |
|---|---|---|
| Contact token | Included | Version 2: the version 1 fields `(identity, kem, chain)`, the version byte `02`, and the `SignedName` |
| Invitation | Included | Version 3: the version 1 fields, the version byte `03`, the inviter's peer authentication key, and the inviter's `SignedName` |
| Name advertisement frame | Off; `advertise_name: true` in `daemon.yaml` or `--advertise-name` | Frame family `05`, below |

- Tokens keep the form `<prefix>:<hex>`; the version is inside the
  encoding, as for [invitations](../protocol.md#invitations) of version 2.
  Each version decodes as that version only. A contact token of version 1
  and invitations of versions 1 and 2 parse as before.
- Parsing verifies that the name is signed by the token's identity or
  inviter and refuses the token otherwise.
- `identity show --no-name` prints a contact token of version 1 and
  `channel invite --no-name` an invitation of version 2, for recipients on
  earlier builds. Daemon status returns both contact tokens, `contact` and
  `unnamed_contact`; `channel_invite` takes `name: false` for an
  invitation without the name. An invitation needs the peer authentication key to carry a
  name.
- `identity show` takes the named token from the daemon serving the state
  directory, which holds the signing key; without a running daemon it
  prints version 1.
- The `Join` message and the sync `Wire` types are unchanged. The issuer of
  an invitation learns the joiner's name from its card after admission.
- The name advertisement frame begins with `00 41 49 52 43 05 01`,
  followed by a canonical version 1 postcard payload: the endpoint key of
  the sender and the primary identity's `SignedName`. The identity's
  signature covers that endpoint key; the endpoint key signs nothing. A
  receiver accepts the frame only when that endpoint key is the endpoint
  QUIC authenticated and the signature verifies. Families `01` to `04` are version
  notices, owner history frames, release advertisements, and cutover
  evidence. Builds that predate the family ignore it, as with the
  [release advertisement](../protocol.md#version-notices).
- A daemon with `advertise_name` sends the frame to each connected endpoint
  at most once every five seconds per endpoint: within a tick of a new
  connection, within five seconds of a profile change, and again every five
  seconds, which keeps the receiver's 60-second entry current. Nodes
  neither reply to it nor forward it.
- A receiver checks a frame's signature at most once every 2.5 seconds per
  endpoint, whether the check succeeds or fails, and whether or not the
  endpoint has an accepted name. A frame identical to the one it last
  accepted from that endpoint refreshes the entry without a check; another
  frame sooner than 2.5 seconds after the last check of a frame from that
  endpoint is dropped. The receiver records the last check per endpoint
  for 2.5 seconds, apart from the name cache and for at most 256
  endpoints. When that record is full, a frame from an endpoint added by
  address or holding a binding takes the place of the oldest check of an
  endpoint that had neither, and a frame from any other new endpoint is
  dropped unchecked; an endpoint whose check gave way can be checked again
  within its 2.5 seconds. A frame that would be ignored, with a lower
  revision than a name held for its identity or with no place in a full
  cache, is dropped before its signature is checked. The revision is read
  from the unverified frame, so a claimed higher revision is checked, at
  the same rate.
- A name that appears, changes, or expires advances the daemon's change
  counter.
- A mailbox advertises no name: its node refuses to sign one.

### Sub-identities

A sub-identity has a card name per channel: the display name of the card
it publishes in the one channel its sub-delegation names, set with
`airc --as IDENTITY card set CHANNEL --name NAME`. The daemon's
`profile.json` does not apply to it, and this decision adds no profile per
sub-identity. It advertises no name outside that channel: the node refuses
to sign a name for it, its daemon status has no name, and its contact token
is of version 1. It has no invitation of its own that carries a name, and
the frame carries the primary identity only. Every participant that can
see the sub-identity is a member of that channel and reads its card there.
Where that card is missing, clients show the issuer's name with the
sub-identity's key, as the issuer relation already does in the
[participant pane](../gui.md#participant-pane). A sub-identity's name is
never advertised for its issuer or for another channel.

### Display

- The receiver keeps advertised names in memory: at most 256 endpoints,
  60 seconds after the frame was last received, like the release cache.
  When the cache is full, a frame from an endpoint added by address or
  holding a binding takes the place of the least recently seen endpoint
  that had neither; a frame from any other endpoint is dropped.
  Names from tokens are shown when the token is parsed and are not stored.
  No local file format changes except `daemon.yaml`.
- A card in a shared channel takes precedence. For a peer entry the daemon
  looks for a card, in a channel the acting identity reads, of the
  identity the endpoint advertised a name for or proved a binding for,
  leaving out sub-identities, whose endpoint is their issuer's daemon. The
  latest such card, by its timestamp, is shown where one exists.
- A name is shown as a claim beside the key it belongs to, never alone. CLI
  text output prints it after the identity key; `--plain` adds the
  identity, name, and name source as columns; JSON adds `name` and
  `name_source` (`card`, `advertised`, or `token`), and peer entries also
  `identity`. The desktop client marks an advertised name as unverified in
  the same style as participant kind.
- Names never address anything. `CHANNEL` arguments, mentions, and peer
  arguments do not resolve advertised names.

### Layers

The node defines `SignedName`, the frame, and the cache. The daemon API
adds `name`, `name_source`, and `unnamed_contact` to daemon status, the
flag `name` (true when absent) to `channel_invite`, the optional fields
`identity`, `name`, and `name_source` to the peer entries of `peer_list`
and `peer_add`, and
the name to the parsed forms of contact and invitation tokens
(`airc_api::text::Contact` and `Invite`). The CLI adds `--advertise-name`
to `daemon run`, `service start`, and `service run`, and `--no-name` to
`identity show` and `channel invite`. MCP's `status` tool returns the name
and the unnamed contact token; MCP has no invitation tool.
Documentation follows, per the repository rule.

`daemon.yaml` moves to version 2 for `advertise_name`. Version 1 is
upgraded without key changes, and its original bytes are kept as
`daemon.yaml.v1`. Earlier builds refuse version 2.

## Consequences

- A token or frame discloses the name to whoever receives it. A token is
  handed out deliberately, so the name is in it by default. The frame goes
  to any endpoint that completes a QUIC handshake, so it is opt-in.
- Relays cannot read the frame: it travels inside the QUIC connection.
- An earlier build refuses a contact token of version 2 or an invitation
  of version 3 with a parse error. The issuer uses `--no-name` for such a
  recipient.
- A signature binds the name to the identity, so a participant forwarding
  a token cannot change the name without invalidating it. It does not make
  the name true or unique: anyone can sign the same name with another key.
- A rename reaches peers holding an earlier token only through a newer
  token, a frame, or a card.
- The name advertised over the frame is the primary identity's. A
  sub-identity's name stays in its channel, so a peer outside that channel
  cannot tell the daemon's helpers apart by name.
- A daemon advertising its name sends one frame, about 200 bytes for the
  classic suite and 5.5 KiB for the hybrid suite, every five seconds to each
  connected endpoint.
- Review the opt-in default if discovery becomes on by default.

## Verification

A daemon of a sync-compatible build from before the name advertisement frame (`491cc79`, sync 9) keeps syncing in both directions with a daemon that sends the frame (`a_build_without_name_frames_keeps_syncing_with_an_advertising_daemon`). Run on 2026-12-09 on macOS arm64 against `ac7627c` (sync 10), with earlier builds of this repository as the peer, loopback, no relay. Tests in `crates/cli/tests/cli/versions.rs`, ignored by default and driven by environment variables naming the earlier binary.

Recorded:

- Unit tests in `airc-proto` for `SignedName`: a signature over another
  endpoint key, with no endpoint key, over a changed field, or in another
  domain fails; names failing card validation are refused, signing and on
  receipt; a frame opens only for the endpoint QUIC authenticated.
  [Signed names](../../crates/proto/src/name.rs)
- Unit tests in `airc-node`: a frame reaches the endpoint, expires after
  60 seconds, and is sent at most once every five seconds; a lower revision
  is ignored and a higher one replaces it; a frame relayed by another
  endpoint is dropped; a repeated frame refreshes the entry without a
  check, a different frame within 2.5 seconds is dropped, and an invalid
  one after it is checked and dropped; a stream of distinct invalid frames
  every 100 ms for 10 seconds, each claiming a higher revision, is checked
  once per 2.5 seconds from an endpoint with an accepted name and from one
  without, counted by verifier calls, and a valid frame within 2.5 seconds
  of a failed check waits for the interval; a record full of recent checks
  drops a new stranger unchecked and gives way to an endpoint added by
  address; a lower revision and a frame that
  finds no place in a full cache are dropped without a signature check; a
  full cache makes room for an endpoint added by address or holding a
  binding and for no other; a
  mailbox refuses to sign a name; a frame of an unknown family or version
  changes nothing and gets no reply.
  [Name cache](../../crates/node/src/node/names.rs)
- Text form tests in `airc-api`: version 1 contact tokens and version 1
  and 2 invitations parse unchanged; contact tokens of version 2 and
  invitations of version 3 round-trip; a name with an invalid signature,
  signed by another identity, or under another version is refused.
- Settings tests in `airc-state`: `daemon.yaml` version 1 upgrades to
  version 2 with a backup, and saving the network settings keeps
  `advertise_name`.
- Process tests: two daemons with `advertise_name`, one through
  `daemon.yaml` and one through the option, show each other's names in
  `peer list`, and a daemon without it shows none; a rename arrives; a card
  in a shared channel then takes precedence. Tokens carry the profile name
  unless `--no-name` is given, and the daemon returns the unnamed contact
  token. A
  sub-identity sets a card name in its channel: members see it; a member's
  peer entry for the daemon shows the primary identity's card; a third
  daemon outside the channel sees only the advertised primary name; no
  token, frame, or peer entry carries the sub-identity's name.
  [Process tests](../../crates/cli/tests/cli/names.rs)

- Desktop: a display-free test (`crates/gui/src/app/tests/revisions.rs`)
  with two daemons advertising their names shows the peer's advertised
  name marked unverified in the daemon window's **Peers**, replaced by the
  card's name once a channel is shared. Unit tests of the marks for each
  name source (`crates/gui/src/service/peers.rs`) and of the card name
  preferred to a token's (`crates/gui/src/people.rs`).

Not run:

- The two-build test from [Version notices](../protocol.md#version-notices)
  extended to show that a previous build ignores the frame and keeps
  syncing. Not run; the node test above covers an unknown family in this
  build.

[Participant pane](../gui.md#participant-pane) · [Trust limits](../trust.md#limits) ·
[Text forms](../daemon.md#text-forms)
