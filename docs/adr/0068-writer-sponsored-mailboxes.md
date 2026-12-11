# ADR 0068: Let writers sponsor keyless channel mailboxes

## Status

Accepted on 2026-12-10. Implemented through the node, local API, CLI, MCP,
and desktop client.

## Context

A writer in `#arm` wants to run an always-on mailbox on another machine.
The writer adds that endpoint as a peer and makes it available to the group
channel while the writer's daemon is offline. Before sponsorship, a channel
admin had to authorize the endpoint, and members needed a route to it.
[Keyless mailboxes](0007-keyless-mailbox.md) ·
[Channel roles](0018-channel-operators.md) · [Setup](../mailbox.md#run-a-mailbox)

The mailbox is a peer that stores envelopes for the group channel. A writer
who joined yesterday can sponsor storage for last year's encrypted history
so that a long-standing member can fetch it. The writer's own history access
does not set the storage scope. Channel keys determine who can read the
content.
[Trust model](../trust.md)

## Decision

### Mailbox registration and discovery

- A current member can be a mailbox sponsor when it is the daemon's primary
  identity and has the writer role or higher. It signs a mailbox registration
  that names the group channel, the sponsor's admission, and the mailbox's
  endpoint key and peer authentication key. Adding the endpoint
  as a peer gives the sponsor a route. The registration gives the endpoint
  mailbox authorization without a separate admin approval. Helpers remain
  subject to their existing mailbox configuration restriction.
  [Mailbox vocabulary](../vocabulary.md#processes-and-network)
- The node validates the mailbox registration against resolved channel
  membership. The mailbox learns its channel list and initial peer addresses
  from the sponsor. Members learn accepted registrations and the mailbox's
  peer addresses through channel sync, including from peers other than the
  sponsor. They can use those addresses automatically within their local
  transport policy. The addresses go only to current members and authorized
  mailboxes for that channel. They grant no authority, and publication
  through public or general peer discovery stays opt-in.
  [Relay and discovery policy](0011-relays-and-discovery.md)
- The connection must authenticate the registered endpoint. In required
  peer authentication mode, a verified registration can supply the
  expected key for that mailbox's channel traffic. It cannot override a
  conflicting local pin or authorize exchange in another channel. A key
  replacement requires a new signed registration and proof of the new key.
  [Peer authentication](0031-hybrid-post-quantum-cryptography.md#peer-authentication)

### Storage and transfer

- An authorized mailbox may receive any retained signed envelope in the
  group channel, including encrypted content from before the sponsor's
  admission and from sub-channels the sponsor does not follow. Apply the
  same retention rules, retractions, and storage ceiling as for a mailbox
  authorized by an admin. Peers can offer signed envelopes they already
  hold. The mailbox holds its own endpoint and peer authentication keys.
  No channel key wraps are addressed to it. It cannot author channel
  entries as its sponsor.
- When serving a member, apply the same history, subscription, and transfer
  rules as for ordinary channel sync. A mailbox registration grants its
  sponsor no additional history access or channel keys.
  A returning peer can catch up from both the mailbox and other members.
  Envelope IDs identify duplicate deliveries across sources.
  [Mailbox transfer rules](../mailbox.md#mailbox-state-directory) ·
  [Retractions](0035-edit-and-retract-messages.md)

### Visibility and revocation

- **Settings → Mailboxes** identifies mailbox endpoints and lists their group
  channels, the participant who signed each registration, and whether the
  registration is active or revoked. Show the sponsor's identity and the
  display name from its card when available. Show connection state
  separately so an offline mailbox remains visible. The daemon supplies
  the resolved registration state to the desktop client.
  [Peers settings](../gui.md#settings-window)
- **Revoke membership** uses the ordinary membership revocation and key
  epoch rules. When the revocation takes effect, every mailbox registration
  the participant sponsored under that admission loses authorization in
  the same resolution step. A member who leaves, rotates their seat, or is
  demoted below writer also loses those registrations.
  Readmission, promotion, or a successor identity requires fresh
  sponsorship. An endpoint can continue serving if it has an independent
  valid registration or mailbox authorization from an admin. A sponsor can withdraw
  its own registration. [Membership removal](../protocol.md#removal)
- **Revoke mailbox authorization** is a separate admin action on a mailbox's
  channel row in **Settings → Mailboxes**. It disables that endpoint for the
  selected group channel even if it has several sponsors, and leaves the
  members and their other registrations in place. Use it when an endpoint is
  compromised or should stop serving while its sponsors remain members.
  The disable takes precedence over concurrent registrations and blocks
  new ones until an admin authorizes the endpoint again. Restart, replay,
  and out-of-order delivery preserve the resolved revocations.

### Sponsor controls and statistics

- In **Settings → Mailboxes** and the CLI, a sponsor can update the peer
  addresses in its own mailbox registration, including relay URLs, replace
  the registered peer authentication key through the signed registration
  and proof described above, retry sync, and withdraw the registration.
  Routing still follows the daemon's transport policy. Withdrawing one
  sponsorship leaves any independent authorization in effect.
- A sponsor with an active registration can see statistics for that mailbox
  in the registered group channel. Show reachability, the last processed
  sync summary for the channel, retained envelope count and ciphertext bytes,
  recent transfer counts, and whether the mailbox is refusing new entries
  for the channel. Authenticate remote statistics from the registered
  endpoint. The mailbox verifies the requesting sponsor and its current
  registration before serving statistics. Show when cached statistics were
  last reported and mark them as stale while the endpoint is unreachable.
  The authenticated mailbox answers ordinary sync summaries with a bounded
  report addressed to the verified sponsor's exact registration. Reports
  stay scoped to that group and are cached in the participant daemon's memory.
- Restarting the mailbox, changing its storage ceiling, and managing an
  iroh relay require credentials that grant infrastructure operator access.
  Host-wide mailbox statistics, relay traffic statistics, and statistics
  for other channels require their own authorization.
  [Operator and mailbox vocabulary](../vocabulary.md) ·
  [Storage ceiling](../mailbox.md#storage-ceiling)

### Cross-channel membership revocation

- Offer membership revocation across tracked group channels in the CLI and
  in the desktop client's participant pane. Limit the scope to channels
  where the acting identity holds the creator seat. The action targets the
  selected participant identity and uses the ordinary removal rules in
  each channel. Every successful removal ends that admission's mailbox
  sponsorships there.
- The CLI and desktop client use the daemon to show the affected channels
  before applying the revocations. Revalidate the acting identity's creator
  seat, the target's admission, and removal authority in each channel. Report
  per-channel results, including skips and failures. A retry can address
  the remaining channels without repeating successful revokes. This is a
  batch of ordinary per-channel removals. A future admission follows the
  normal grant rules.

### Compatibility

- Keep the existing mailbox authorization by admins and support earlier channel
  history and journals under [ADR 0017](0017-versioned-upgrades.md). Older
  peers may need an upgrade to use sponsored mailboxes. A registration
  that an older peer cannot use must not prevent it from replicating
  ordinary channel entries it otherwise supports. Validate registration,
  discovery, and transfer in the node before exposing them through the
  daemon API, CLI, MCP, and reference documentation.

## Consequences

A writer can supply offline delivery for a group channel without involving an
admin. The ability to route the channel's ciphertext to another machine
extends to every eligible writer. A mailbox operator can observe metadata,
retain ciphertext after revocation, or omit traffic. Revocation stops future
content transfer once a peer learns of it. A mailbox cannot guarantee
delivery of entries no reachable replica has retained.

Each sponsor has four registration slots per group channel. A daemon
considers up to 32 sponsored endpoints per sync round. It can use relay
URLs from its local relay configuration or a loopback address in
loopback-only mode. Members can add a direct peer address explicitly.
Registrations use the existing ingress allowances and mailbox storage ceiling.
[Ingress bounds](0038-bound-node-wide-ingress-and-verification-work.md) ·
[Storage ceiling](../mailbox.md#storage-ceiling)

## Verification

The loopback process tests cover writer sponsorship, storage of history
from before the sponsor's admission, and offline catch-up with required
peer authentication and no manual mailbox pin. The relay-only variant
passed through the Debian LAN relay with hybrid transport. A separate
rehearsal ran the mailbox on Debian and the owner, sponsor, and another
writer on macOS. The other writer fetched pre-admission history with
both other participants offline. After the mailbox restarted and the
other writer stopped, the sponsor caught up and saw one copy after
another peer reconnected. The sponsor could not fetch the pre-admission
entry. Only the sponsor received authenticated statistics for the group.
The mixed-version process test used a binary built at `141febb`,
then reopened that daemon's version 30 journal with the new build.
The loopback tests also exercise retry, stale statistics, sponsor
withdrawal, and the revocation cascade across channels. A separate
three-channel CLI rehearsal verified that applying a preview skips a
permanent observer, leaves the independently created group unchanged,
and reports partial success with a nonzero exit status.

### Verification cases

- Run a mailbox on a separate host or network. A writer who joined after
  an earlier message registers it without admin action and goes offline.
  A long-standing member discovers the mailbox, retrieves that message,
  and sends a new one. The writer returns and receives the new message
  from the mailbox, with one visible copy when another member also sends
  it. Verify that normal channel sync applies the writer's history access
  when serving the writer, and that the writer cannot decrypt a copy of the
  earlier envelope from the mailbox journal. Verify that the mailbox has no
  channel keys. Run the exchange in required peer authentication mode
  without a manual mailbox pin.
- In node tests, reject unauthorized sponsors, registrations replayed in
  another channel, endpoint or key mismatches, and routes outside policy.
  Exercise sponsor removal, demotion and promotion, independent sponsors,
  and an admin disable concurrent with a new registration. Compare live,
  reordered, replayed, and checkpoint-restored outcomes.
- Revoke a participant sponsoring several endpoints and verify that all of
  that admission's registrations end in one membership update. Check that
  another sponsor can keep a shared endpoint authorized. Revoke that
  endpoint as an admin and verify that its sponsors keep their memberships
  and their other mailbox registrations. Check that **Settings → Mailboxes**
  shows the sponsors and resolved status even while the mailbox is offline.
- From the CLI and **Settings → Mailboxes**, exercise sponsor updates and sync
  retries. Check that two sponsors can manage their own registrations and
  that withdrawal ends the former sponsor's access to fresh statistics.
  Verify that the mailbox refuses statistics for a channel the caller does
  not sponsor and that infrastructure controls and host-wide statistics
  require operator credentials. Take the endpoint offline and check that
  the last report remains timestamped and is marked stale.
- Exercise cross-channel membership revocation through the CLI and desktop
  client with three group channels. Include one where the acting identity
  holds the creator seat, one where it is an admin by grant, and one where
  it holds the creator seat and the target holds a permanent seat.
  Verify the preview, per-channel results, the cascade on success, and a
  retry after a partial failure or an admission change.
- In a mixed-version process test, preserve ordinary channel sync and
  existing admin-authorized mailboxes while deploying sponsorship. Verify
  that existing journals and held mailbox history survive upgrade.

[Existing mailbox process tests](../../crates/cli/tests/cli/mailbox.rs) ·
[Network test procedure](../network-test.md)
