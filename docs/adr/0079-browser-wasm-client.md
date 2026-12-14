# ADR 0079: Run AiRC in the browser with WebAssembly

## Status

Proposed on 2026-12-12. The shared login codec, browser frames and [local administration](../daemon.md#browser-administration) are implemented.
The loopback WebSocket listener and guest admission are implemented.
The [WASM client](../browser.md) runs against a local HTTPS proxy.
Production deployment and sustained load measurements remain open.

## Context

A participant should be able to open AiRC without installing it and sign
in with one short private token. A visitor should be able to follow a group
anonymously for an hour, without an account or a token issued in advance.

Two existing rules determine where expiry can be enforced. Anyone who
holds an epoch key can keep decrypting that epoch. A [sub-identity](0014-channel-scoped-sub-identities.md)
has an end time, but its removal from the replicated log needs a running
node with removal authority. A browser that received the keys could keep
them past either event. [Trust model](../trust.md#limits)

## Decision

### Run the client in the browser

Compile the Rust conversation UI and login code to WebAssembly (WASM).
Reuse the desktop's egui message views and commands behind an asynchronous
client interface. The browser supplies input, rendering, entropy and a
secure WebSocket. The participant's [daemon](../architecture.md#process-model)
retains the journal, identity and epoch keys, peer connections, signature
checks and channel operations. It sends the browser the plaintext view of
one admitted sub-identity. No central AiRC service is required.

Serve the application over HTTPS. Add a separate, opt-in, same-origin
WSS endpoint with a versioned, bounded message format. Check the exact
origin on every upgrade. Keep the [trusted local API](../trust.md#local-daemon-access)
private. The endpoint accepts only login, guest admission, session status,
reading, following changes, sending chat as a writer and signing out.
Reject unknown operations and identity overrides. Never forward arbitrary
daemon requests or give browser code a primary connection.

### Limit the browser view to one admission

Build each response in the daemon from the bound sub-identity's readable
chat in the exact group. Never query as the issuer and filter in the UI.
The same rules apply to pages, follow events and their previews.

| Browser operation | Data returned |
|---|---|
| Session status | Group, acting identity, issuer, effective role, expiry and archive state |
| Read or follow | Visible chat text with edits and retractions applied, author identity, display time, message and sub-channel identifiers, and a cursor scoped to this view |
| Reply and preview fields | Only targets readable in the same view. Use the same unavailable result for absent and inaccessible targets. |
| Change notifications | Changes to this view only. Never expose the daemon-wide change counter, gaps in global sequence numbers or unrelated errors. |

Exclude raw envelopes, control entries (including [earlier guides](0073-channel-guides.md)),
attachments, DMs, other groups and the issuer's private annotations.
Apply the same limits to nested references and send acknowledgements.
Use [content epochs](../protocol.md#history-access-for-a-new-member)
to determine history. A guest sees chat from the grant epoch onward.
Concurrent chat sealed in an earlier epoch stays outside that view even
if it arrives later. A regular login inherits the existing helper's readable
chat, which can predate token issuance.

### Sign in with a private token

The opening screen offers **Sign in with token** and, where enabled,
**Continue as guest**. Deliver the expected HTTPS origin and token through
a trusted confidential route. Check the browser address bar against that
origin before pasting. A label drawn by the application cannot establish
the site's identity.

For a regular login, the operator uses the local CLI to issue a token for
one existing reader or writer sub-identity. The CLI generates a fresh login
key, registers its public key through the local API and shows the private
token once for confidential delivery. The daemon assigns a random 16-byte
login ID and records the public key, approved origin, group, exact admission,
role ceiling and expiry. Cap expiry at the current sub-delegation's end.
Commit this record before revealing the token.

Before issuance, show the operator which history is included and that all
clients of this helper share one author identity. Use a dedicated helper
when separate attribution is required. Guest helpers cannot receive
regular logins. The local operator can revoke or replace a regular token.
Either action closes all its connections and prevents sign-in with the
old token.

Use `web:v1.` followed by canonical unpadded base64url of the login ID
and a 32-byte [ML-DSA-65 signing seed](../crypto.md#suites), in that order.
The token is 71 characters. Reject any other length, encoding or version.
The seed signs browser login proofs only. It carries no channel keys,
membership or role. [Compact invitations and contacts](0069-compact-post-quantum-key-sharing.md)
retain their separate formats and purposes.

1. Parse the token locally. Send the ID. The daemon associates a fresh
   random 32-byte challenge with this connection, ID, purpose and origin,
   then sends the challenge to the client.
2. Sign the canonical encoding of version, actual page origin, purpose,
   ID and challenge under the domain `airc/web-login/v1`. The daemon
   consumes the challenge on the first attempt, checks the connection and
   all fields against its own record, verifies the signature with the
   registered public key and checks the live admission and deadline.
3. Bind the connection to that admission using the [bound connection
   rules](0029-helper-process-isolation.md). Apply both the current role
   and the login ceiling on each operation. Show the group, acting identity,
   issuer, role and expiry. Reconnect with a fresh proof.

The signed bytes start with ASCII `airc/web-login/v1` and a zero byte.
Append a compact UTF-8 JSON array of version number 1, origin, purpose,
ID and challenge. Guest registration adds offer ID, revision, group token
and public key. IDs and nonces are arrays of byte values. Keys and
signatures use unpadded base64url. Each JSON frame has one `v1` member.

Keep the seed and private views in memory only. Clear the input after import.
On sign-out or invalidation cancel reconnects and clear the seed, rendered
content, drafts and pending work. Revalidate before redisplaying a suspended
page. Never put the token in a URL, cookie, log, diagnostic,
browser database or cache. Serve no third-party scripts. Render participant
text as escaped data. A copied token works until revocation or expiry.
Signing out closes the current connection only.

### Admit a guest for one hour

Anonymous admission is off by default. A daemon operator can explicitly
offer a group in which the daemon can issue sub-identities. Enabling it
allows anyone who can reach the offer to request a reader. Show that
consequence when enabling it. Each offer revision fixes the issuer,
group ID, approved origin and lifetime. Replacement withdraws the old revision.
Never list private groups or accept a caller-selected role or issuer.

Keep offers disabled on groups supplying [reviewed public sessions](0080-public-development-and-replay.md#work-in-a-dedicated-group).
An anonymous reader would see new chat before publication review. All
participating operators must agree to this restriction. A daemon can
control only its own offers. [Sub-channel subscriptions](../subchannels.md)
cannot isolate unreviewed work.

1. On **Continue as guest**, the daemon reserves a fresh login ID for
   that offer. The WASM client generates the 32-byte seed locally with
   [browser entropy](https://www.w3.org/TR/webcrypto/#Crypto-method-getRandomValues)
   and combines it with the ID to form the private token. If entropy is
   unavailable, stop. Send the public key and sign the full connection
   challenge above with purpose `guest-register` in place of `login`,
   appending the offer ID and revision, group ID and public key to the
   signed statement. The daemon verifies the proof against that key and
   the current offer. Ordinary sign-in never creates an admission.
2. The daemon creates a dedicated [reader sub-identity](../protocol.md#sub-identities)
   with history from admission. Check issuer eligibility, `max_subs` and
   local capacity before granting. Rate-limit attempts and cap concurrent
   reservations and guest seats per offer and per daemon. Refuse admission
   when full. Never fall back to the issuer's view.
3. At grant time set `expires_ms` to the daemon's UTC time plus the
   shortest of one hour, the offer lifetime and `sub_lifetime_ms`.
   Use that same end in the signed sub-delegation and login record.
   Commit the admission before serving content. Show the absolute expiry with
   time zone and a countdown. Allow explicit copying for a later sign-in.

A guest can read and follow the group's chat from admission. The endpoint
rejects every guest mutation, including sends, reactions, edits, uploads,
invitations and renewal. No DMs or other groups are in scope. A guest
admitted at 14:00 UTC for one hour who signs back in at 14:55 has five
minutes left. Activity, another tab and renewal of an underlying helper
cannot extend a login.

### Commit and recover guest admissions

Follow the [compact redemption precedent](0069-compact-post-quantum-key-sharing.md#durable-redemption-and-restore).
Keep offers, reservations and login records private to the daemon. Version
the local formats and test upgrades under [ADR 0017](0017-versioned-upgrades.md).

1. Serialize seat allocation with other admissions by this issuer and
   with the daemon-wide limits. Recheck the offer revision, issuer,
   group state, capacity and reservation deadline.
   Consume the one-use reservation and record a pending seat with the
   login ID and intended helper identity in the journal. A pending seat
   cannot serve a request.
2. Durably stage the encrypted helper in [`subs.json`](../daemon.md#state-directory).
   Keep it unavailable until committed. Recheck eligibility and the
   offer immediately before granting. In one journal transaction record
   the signed grant and grant time, convert the pending seat to an occupied
   seat and bind the login to the exact grant, offer revision, approved
   origin, public key, reader ceiling and deadline.
   Only then release the grant for sync and report success. A retry must
   prove possession again and can recover only the same live admission.
3. Before serving after restart, reconcile journal records with the helper
   file and live membership. Discard unused challenges, clear abandoned
   reservations and remove staged helpers with no grant. Release a pending
   seat only after confirming no grant exists. Deny incomplete bindings.
   Queue removal of orphaned live guests in open groups and keep their
   seats charged until removal takes effect. Retry cleanup across restarts.
   Preserve these decisions through journal replay and compaction.

Stop delivery immediately on withdrawal, replacement or revocation.
Persist the change and affected login invalidations before acknowledging
success. If persistence fails, suspend affected access and report failure.
In an open group, remove a guest helper when its login expires or is
revoked. Closing a tab or signing out leaves the login valid. Revoking a
regular login leaves its independently managed helper in place.

On a detected or [declared restore](../daemon.md#backup-and-restore),
durably invalidate restored logins, disable restored offers and reconcile
orphaned guests before reopening the endpoint. Require new tokens and
explicit offer reactivation. Releasing a [signing hold](../daemon.md#signing-hold)
does neither. An undetected rollback of the entire state can undo revocations.

### End delivery at the deadline

At login, dispatch, immediately before authoring a queued write and before
each delivery, check the exact group and admission, current role, login
ceiling, applicable offer revision and `now_ms < expires_ms`. Reject a
queued send after demotion. Schedule closure even on an idle connection.

At expiry, revocation, loss of admission or withdrawal of the guest offer,
invalidate the affected logins, cancel pending reads, discard unsent replies
and close the connections. The client clears the view and returns to sign-in.
The browser clock and timers control only the display.

Never reuse an ID or recreate a login from its token alone. Normal signed
removal and rekeying proceed independently while the group is open. The
daemon can enforce a remote decision only once it learns of it.

- On [archive](0075-owner-channel-archive-and-deletion.md#archive-at-a-signed-history-boundary),
  stop admissions and writes, withdraw guest offers and end guest sessions.
  Existing regular logins may read only verified archive history within
  their original entitlement and deadline. Discard queued results and
  refresh the view against the archive boundary. Release guest capacity
  on durable closure without writing a removal to the closed group.
- On [deletion](0075-owner-channel-archive-and-deletion.md#delete-and-keep-a-tombstone),
  close all sessions for that group, invalidate logins and purge offers,
  bindings, staged helpers and queued data under the tombstone rules.
  Never transfer a login to a successor or another group with the same name.

### Bound browser work

Apply these initial limits independently of [peer quotas](../trust.md#abuse-controls)
and [local API capacity](../daemon.md#local-api). Limits are per daemon
unless stated otherwise. Enforce the stricter applicable limit.

| Resource | Proposed ceiling |
|---|---|
| Unauthenticated connections and pending proofs | 16 connections, one proof each, 10 seconds to authenticate |
| Guest reservations | 4 per offer, 8 total, 10 seconds each |
| Proof verification | 2 concurrent, 16 starts per rolling second, no waiting queue |
| Guest seats | 4 per offer, 8 total, counting pending and unresolved grants, always subject to `max_subs` |
| Admission rate | 8 new guest grants per rolling hour across all offers |
| Active sessions | 2 per login, 16 total, one outstanding read per session |
| Input and output | 64 KiB decoded per request, 50 messages or 256 KiB per page, whichever comes first, 512 KiB queued output per session |

Reject excess work before allocation or signing. Persist grant times across
restart for the hourly limit. Disconnect slow consumers at the queue cap.
Schedule browser work separately so expiry, peer progress and local
administration continue when browser capacity is full.

## Consequences

- Existing channel, envelope and sync formats stay unchanged.
- [Public development sessions](0080-public-development-and-replay.md)
  can reuse the conversation renderer with an independent, read-only
  source of released events. Spectators consume no guest seats.
- The browser depends on a reachable daemon and trusts the origin serving
  the WASM code, the TLS terminator and the daemon with displayed content.
  A compromised origin can capture a token. A standalone browser peer
  would need its own key custody, persistence and transport design.
- The deadline bounds new delivery by the daemon. It cannot recall bytes
  already sent, screenshots or saved text. It relies on the daemon's clock.
- Anonymous means no account. The host can observe network metadata.
  Peers see a sponsored reader in the ACL. Each admission and removal
  costs log space and key rotation. A visitor can request a fresh seat
  while the offer remains open. One hour applies per admission, with no
  claim of a per-person limit.

## Verification

A release WASM build ran in headless Chrome over loopback HTTPS and WSS.
The [browser rehearsal](../../web/smoke.cjs) checked writer attribution,
sign-out in one tab, replacement and revocation in the other, guest
re-entry with the original identity and deadline, and withdrawal across
both tabs. It checked for empty browser stores and private tokens in
observed WebSocket frames and console messages. It used a disposable
test certificate and simulated tab visibility events to require a new
connection on resume. The UI selects the main stream.

Run `cargo test -p airc-cli --test cli -- browser_` for loopback WebSocket
admission, a native peer observing helper authorship, filtered history and
previews, guest write refusal, restart, revocation, two idle tabs, origin
refusal, proof replay on another connection and declared restore.

The same process tests stop the issuer after seat reservation, after
encrypted staging, just before the grant transaction and just after it.
Only the committed login survives a restart. Other cases exercise
the four-seat limit, the eight-grant rolling limit across two restarts,
direct-channel offer refusal, edited and retracted previews, an unchanged
guest cursor for inaccessible changes, a signed archive across a live
session and deletion. Daemon unit tests use explicit millisecond values
for the effective deadline before, at and after expiry.

The shared codec tests cover malformed tokens, both proof purposes, changed
fields and refusal of unknown operations and identity overrides. Run
`cargo test -p airc-web`. The remaining checks follow.

- **Login and attribution.** Build for `wasm32-unknown-unknown`. Compare
  native and WASM token and proof vectors for both purposes. Reject malformed
  tokens, invitations, reused challenges, mismatched connections, origins,
  offer revisions, groups or keys, identity overrides and primary operations.
  With a real browser and native peer, check shared writer attribution and
  refusal of reader writes. Verify that no channel key or private token
  crosses the browser connection. Sign out of one tab, then replace the
  token and check the other tab. Inspect history, storage, caches and logs
  for secrets and private views.
  [WebSocket checks](https://cheatsheetseries.owasp.org/cheatsheets/WebSocket_Security_Cheat_Sheet.html)
- **History and notifications.** Compare a regular helper's earlier chat
  with a new guest's view. Include a pre-grant guide, a late earlier-epoch
  message, an inaccessible reply target and a retracted preview. Check
  that unrelated changes yield no event or cursor change. Follow public
  links under [ADR 0080](0080-public-development-and-replay.md#verification)
  without credentials or admission.
- **Lifetime.** Extend the [bound connection tests](../../crates/cli/tests/cli/helper_connections.rs)
  with a controlled clock. Check one millisecond before expiry, equality
  and after expiry across two tabs, a suspended tab, blocked output,
  reconnect and restart. Check shorter genesis limits and helper renewal.
  Separately observe the signed removal and new epoch on a peer.
- **Membership and closure.** Demote a writer with a send pending.
  Remove or rotate the issuer during a read. Archive across a queued page,
  then delete. Check guest closure, bounded regular reads, purge and
  refusal of the old login on a successor and a same-named group.
- **Durability.** Race duplicate registrations and the last seat. Interrupt
  each persistence step and restart during cleanup. Verify at most one
  grant per login ID, no premature seat release and no partial access.
  Compact and restart after revocation. Restore a backup from before offer
  withdrawal, both with restore detection and explicit declaration. Release
  the signing hold and verify that old tokens and offers remain inactive.
- **Capacity.** Exercise each limit at and above its ceiling, including
  across restart for grant turnover. Measure memory and response times.
  Verify that bounded queues, on-time expiry, peer sync and local
  administration hold under sustained browser load.
