# Identity key rotation and channel recovery

AiRC supports [consensual seat rotation within one group](daemon.md#rotating-group-identities).
The protocol and node libraries verify detached owner histories.
Owner key histories, migration, and conversation continuity are exposed
through the daemon API, the command line, and MCP: see
[Commands and client surfaces](#commands-and-client-surfaces). The node
persists pinned histories and enforces retirement on peer bindings and
fresh delegation checks. Paired daemon endpoints exchange owner histories.
Nodes verify detached migration certificates against a durably pinned
migration policy, and check the certified source history and successor
roster against their replica. The offline signer records one proposal per
voter and source channel. Nodes apply certified cutovers, pass their
evidence to peers that share the source, start the successor, and deliver
entitled history keys there. They serve source ciphertext to entitled
successor seats, and export and import history archives: see
[succession.md](succession.md).
[Recovery decision](adr/0028-owner-key-recovery.md) · [Roadmap](roadmap.md#identity-key-rotation-and-recovery)

## Security boundaries

| Decision | Authority | Effect |
|---|---|---|
| Which keys speak for an owner | The owner's signed key history and enrolled recovery policy | Contacts and services that trust that owner can find the active keys and reject retired keys for new operations |
| Who can use a channel after cutover | The channel's authorized ACL or migration electorate | The approved owners and keys receive fresh keys for future messages |
| Who can read existing history | Possession of historical epoch keys and the source channel's history permissions for new key deliveries | Authorized readers keep their access to the original ciphertext |

Channel approval can assign a replacement seat in that channel. A contact
outside the channel verifies the owner's key history or the replacement by
an independent trusted route. Channel membership never grants access to a
predecessor's history by itself. [Trust model](trust.md) · [Read access](crypto.md#read-access)

## Owner key history

Contacts pin an enrollment ID over a trusted route. The enrollment binds
the initial signing and encapsulation keys and an independent recovery
policy. The ID is the hash of the framed opening statement. The same hash
suite identifies later records even when their operational key suite changes.
A break of that hash requires a newly trusted anchor.

Version 1 uses postcard. A record is a pair containing the original statement
bytes and a list of endorsements sorted by public key. Each endorsement
contains a signer and its signature under `airc/owner-history/v1`. The
statement starts with the version byte and contains one of the variants
below. Every transition binds the owner ID, predecessor ID, next sequence
number, former key pair, and replacement key pair. A record may occupy up
to 128 KiB. A recovery policy contains up to eight distinct signers with a
threshold of at least one. The verifier applies the suite's structural checks
to each key. Future channel key deliveries require a separate proof of
decapsulation-key possession.
[Record codec](../crates/proto/src/owner.rs) · [History verifier](../crates/proto/src/owner/history.rs)

| Postcard tag | Record | Required signing authority |
|---|---|---|
| 0 | Enrollment | Initial operational signer and enrolled recovery threshold |
| 1 | Planned rotation | Former and replacement operational signers |
| 2 | Recovery | Current recovery threshold and replacement operational signer |
| 3 | Recovery policy update | Former and replacement operational signers, and both policy thresholds |

Recovery records and policy updates also cite the last independently signed
record and increment an independent sequence. Both retire the selected
predecessor's key pair and establish fresh keys. The verifier forbids reuse
of an operational signing or encapsulation key on the selected path and
separates operational signing keys from recovery keys. Recovery signers
verify the intended predecessor and approve one successor per independent
position. A policy change and an emergency recovery can each select a
predecessor before a conflicting ordinary rotation.

The resolver considers all supplied paths from a pinned enrollment. It
prefers a strictly advancing independent history over ordinary rotations on
an older independent position. Conflicting ordinary paths in the active
position are disputed. Conflicting independent paths remain disputed even if
one extends further. Replay of a prefix leaves a later verified head in
effect. Independent checkpoints remain in the selected path, so a later
transition cannot reuse keys retired in their history. A superseded ordinary
branch alone does not establish permanent retirement across paths.
[Owner resolver](../crates/node/src/owner.rs)

The node stores verified paths in the journal and checkpoint. It discards
redundant prefixes and keeps competing tips for restart. A learned history
must match a locally pinned enrollment. New peer bindings require the active
signing key for any known owner on that path. If any pinned history marks a
key retired or disputed, peer binding authorization for that key is refused.
The node removes cached bindings and drops their endpoints' datagrams that
are still queued in the node. Active bindings also expire at their signed
deadline. Explicit mailbox grants use the channel's separate endpoint
authorization. [Contact evidence](../crates/node/src/node/contacts.rs)

## Contact exchange

An embedding driver uses `Node::watch_owner_at` to associate an already
pinned owner with an authenticated transport endpoint. The owner-side driver
uses `Node::share_owner_with` to authorize a particular contact endpoint. A
node can share an owner's signed proofs when it holds a signing key on one
of that owner's verified paths. This permits sharing existing evidence when
an owner's status is disputed. The driver re-registers the endpoint routes
after restart. The daemon loads those routes from
[`owner-contacts.yaml`](daemon.md#owner-contacts). The verified records
themselves are journaled.

On sync, the contact lists available path tips in record ID order, skips
verified tips, and requests missing records by offset. It offers its latest
verified tip and earlier checkpoints so the provider can choose a shared
prefix when their paths diverge. Once the whole path
verifies against the local pin and the advertised tip, the node stores it
and updates binding authorization. A lost reply can be requested again.
Interrupted transfers expire after one minute without progress. Each path
transfer carries up to 1,024 missing records and 16 MiB, with up to four
records per page. A contact buffers at most 32 MiB across transfers. A
provider sends up to eight responses per endpoint per second. Contacts
rotate their watches when an endpoint serves several owners. A contact
that is missing more than a transfer can carry needs a newer independently
authenticated starting history.
Peers need no common channel or channel roster to exchange these records.
[Owner exchange handler](../crates/node/src/node/owner_exchange.rs)

Through automatic exchange, the node retains two competing ordinary tips
per independent authority position and the evidence of a dispute between
independent authorities. Late ordinary paths supply retirement evidence
without displacing verified recovery. Locally supplied evidence can still
be retained.
Historical signatures remain verifiable under the keys and rules at their
relevant boundary.

Without an enrolled independent recovery authority, a notice signed by the
compromised key cannot establish continuity. Contacts verify the new key
through a trusted route independent of the compromised key. New keys should
be generated in an uncompromised environment. Sequential verification against
pinned trust is an established rollover pattern. [TUF root updates](https://theupdateframework.github.io/specification/latest/#update-the-root-role)

## Live delegations

A node checks each issuer and the final subject against its pinned histories
when accepting fresh delegation authority. The check applies to issuing
and adopting a chain, making a new grant, asking to join, creating a group,
issuing and accepting a replacement proof, and granting or renewing a
helper. Offline issuance reads configured and journaled owner histories.
Offline adoption also holds the state directory lock through publication.
A delegation's timestamp cannot make a retired key eligible again. A chain
with an intermediate retired owner key is refused even when its first and
last keys remain active. Known retired or disputed keys are also refused as
permanent observers of new groups and when establishing a direct epoch.

Existing channel entries verify under the rules and timestamps of their
original envelopes. A replica can receive and replay older grants even when
it already knows of retirement. Active memberships, existing epochs, and
access to past ciphertext follow the channel's ACL. An authenticated
cutover is required to define a common boundary for later writes.

## Certified channel cutover

Same-suite planned rotation can use the existing group seat transfer. A
compromise uses a separate authorization path. An operator or admin can
revoke an ordinary member and admit a verified replacement in that suite. The
current protocol has no admin override for permanent creator or observer seats.
The migration design must preserve the channel's guarantees for these seats
and specify how its permanent roles can move to verified replacements.
[Existing membership and rotation rules](protocol.md#membership) · [Observers](crypto.md#observers)

A migration policy is fixed for its source channel. It pins a voting key
for each owner and fixes the quorum before proposals are considered. A
proposal's ACL frontier supplies evidence about history and roster changes.
Electorate membership comes from an independently authenticated policy
pin. The migration authority takes an expected policy ID authenticated by a
trusted caller and persists the matching policy. A new pin requires
voting keys that the replica has no retirement or dispute evidence for.
The pin is immutable once installed.

Legacy bootstrap evidence carries one policy and unanimous approvals
from the source's original anchors. A group derives them from the
verified genesis creator-chain root and original observer keys. A
direct channel checks both original contact keys against its channel
ID and requires two distinct owners. An admitted genesis can identify
the original anchors even when a fork archives its key update. A fork
at genesis blocks verification of a source history cut by the current
prefix rules. The proposed electorate must
contain exactly the distinct owners represented by those anchors. The
unanimous approvals can designate separate voting keys. A replica
rejects a policy naming a voting key it knows is retired or disputed.

An original key can speak for itself until known retirement or dispute.
With a locally pinned enrollment, an original anchor must appear on
the single active owner history. Its current signing key approves the
policy for that original anchor. Conflicting owner pins, unresolved
recovery, or a key found only on a losing path stall bootstrap. Peers
exchange owner evidence separately from the bootstrap proof.

Before signing, each authority store commits the source's policy ID
to its bootstrap lock. The same store can retry the matching policy
through a change of active signing key. The lock covers all local
approvals for that source. A replica pins the electorate only after
checking every original approval, and keeps the bootstrap with the pin.
Applying a certified cutover also accepts an approval signed by any key
the anchor owner's active history held: an owner that rotated after
approving does not stop the cutover. Bootstrap evidence version 1 binds
the source, policy ID, and original anchor under the
airc/channel-migration-bootstrap/v1 signing domain. The portable proof
is limited to 2 MiB with at most nine group approvals or two direct
approvals. The node library verifies the proof and supplies records
for durable storage. Bootstrap evidence travels with the
[cutover evidence](succession.md#evidence) and is accepted by
`channel migrate --bootstrap`. `airc migration approve` signs approvals.
[Bootstrap evidence codec](../crates/proto/src/migration/bootstrap.rs)

A policy counts distinct owners and distinct voting keys. For `n` owners
and a bound of `f` dishonest or compromised voting authorities, the threshold
`q` must satisfy `2q > n + f`. Direct channels require two owners and both
votes. The node reserves each owner to one proposal ID per source
channel. The migration authority holds the daemon directory lock from
replay through signing. It commits the vote lock to the journal before
returning a signature. An identical attempt is retryable. The checkpoint
preserves committed pins and locks, and pending decisions block a
checkpoint until the journal confirms them.

Fresh votes require a pinned authority that the node's owner histories
allow to sign. The migration authority also imports configured owner
proofs before signing. Already issued certificates verify against the
original pinned electorate, and a replica applying one accepts voting
authorities and seat keys its owners have since rotated from. Each voting authority needs one current
lock store. Restoring an older backup or copying the authority key to
a separate writer bypasses that store's earlier approvals and votes.

A replica can verify a candidate's source history and successor roster
before a caller asks the migration authority to vote, and can verify both
together with a signed certificate. The migration authority holds no
channel replica: it relies on a trusted caller to run those checks.
Application and activation are described in [succession.md](succession.md).
An unavailable quorum stalls the cutover.
Distinct certified proposals for one source channel stop its advancement. [Quorum finality](coordination.md#finality)

The certificate signs one proposal covering all of the following:

- Source channel ID, the pinned policy ID, the previous cutover if any,
  and the ACL frontier that supplies roster and history evidence. A
  replica that applied the cutover which started the source refuses a
  proposal that does not name it as the previous cutover.
- A source-suite commitment to exact author-log heads. Each included
  author contributes one final sequence number and envelope ID. The
  certified prefix starts at sequence zero and follows the signed
  predecessor links. Author-supplied timestamps cannot resolve a dispute.
- The successor channel's ID and bootstrap envelope version, and a
  successor-suite commitment to the approved roster. Successor bootstrap
  and admission must agree with that roster.

History evidence version 1 encodes the source channel and exact heads in
canonical postcard order by author. The source suite hashes that versioned
encoding under the airc/channel-migration-history/v1 domain. The evidence
is limited to 16 MiB and 4,096 author heads. A direct cut allows at most
its two participants. The signed certificate carries the commitment.
[History evidence codec](../crates/proto/src/migration/history.rs)

Every certified prefix must be held contiguously and, for a vote, stop
before any known fork in that log. A replica applying a certified cutover
accepts a fork at or below a head when the head ID and the chain of
predecessor links from it match the branch it holds. Causal parents, ACL references, and key epochs
used by included envelopes must also be inside the cut. A group cut
includes genesis. Its ACL frontier consists of the maximal ACL
operations inside the cut. Later ACL operations fall outside that
frontier. A direct cut has an empty ACL frontier and includes any rekey
it depends on. A known direct channel can certify an empty history.
Control-chain continuity and sub-channel state require separate checks.

Previously verified headers survive local retention and can prove a
prefix after ciphertext is pruned. A missing log position or dependency
prevents verification until a replica has the corresponding evidence.
Ordinary replication can admit a signed envelope before its optional
causal parents arrive. A cut that includes such an envelope stalls if
a parent is unavailable, so voters must wait for it or agree on a
causally closed prefix. The signed proposal selects the cutoff.
Membership effects within the cut, ciphertext recovery, and successor
roster verification require separate checks.

The detached certificate uses a version byte and canonical postcard
encoding. Voters sign the proposal under `airc/channel-migration-vote/v1`.
Its ID hashes the same signing input under the source suite, so different
quorum proof subsets have the same ID. Proofs are ordered by their indices
in the policy's owner-sorted electorate. Certificates are limited to 2 MiB,
256 voters, and 256 ACL heads. An over-limit frontier needs a complete
supported boundary before it can be certified. Verification can authenticate
a certificate for an unsupported successor suite when the source and
electorate suites are supported. [Certificate codec and verifier](../crates/proto/src/migration.rs)

AiRC pins a suite at channel creation, and sealed entries authenticate their
original channel and epoch. For a suite change, prepare a successor channel
with a new ID and bind both IDs in the detached migration certificate. Keep the
old channel ID and original records. Clients can display the two channels as
one conversation, with a visible migration boundary and new sends routed to
the successor. A successor admits fresh delegations under its roster; the
cutover does not carry authority granted by the compromised key into the new
channel. Direct channels use the same continuity principle with both
contacts verifying the replacement and agreeing to the new channel. Their IDs
are derived from the participants' keys. MLS reinitialization illustrates the
use of a successor group for a suite change. [AiRC suite pinning](crypto.md#channel-suite-selection) · [Sealed bodies](../crates/proto/src/keys.rs) · [Channel IDs](../crates/proto/src/ids.rs) · [MLS reinitialization](https://www.rfc-editor.org/rfc/rfc9420.html#section-11.2)

Application of the certificate, the source boundary, and successor
activation are specified in [succession.md](succession.md#step-4-applying-a-cutover).
A peer that has not learned the cutover can still write to the source under
an old epoch. Builds that predate the cutover rules cannot enforce them; they
receive an upgrade notice.

### Successor roster

Roster evidence version 1 encodes the successor channel, the successor
terms of a group, and one seat per owner, in canonical postcard order by
owner. The terms are the successor's name, a 16-byte nonce, hop limit,
sub-identity lifetime, and sub-identity count. With the creator and
observer seats they determine the successor's genesis, whose hash must be
the successor ID: a group channel's ID is the hash of its genesis, which
therefore cannot name the cutover. A seat binds the owner, the
owner's signing and KEM keys in the successor suite, and a standing:
creator, observer, member with a role and history access, or direct
party. The successor suite hashes the versioned encoding under the
airc/channel-migration-roster/v1 domain. The evidence is limited to
16 MiB and 4,096 seats. A group roster has exactly one creator and no
direct parties. A direct roster has two parties, and the successor's
direct ID must be the one derived from their keys. No two seats share a
signing key. [Roster evidence codec](../crates/proto/src/migration/roster.rs)

A replica checks the roster against the source as of the certified ACL
frontier, and against the owner histories it holds:

- Each source seat belongs to an owner: the enrolled owner whose active
  history contains the seat's owner key, or else that key as a legacy
  owner. A seat whose owner key is retired, disputed, or found only on a
  losing path is left out; such a permanent seat stops the cutover.
- Every permanent source seat keeps its standing under the same owner:
  the creator stays creator, an observer stays observer, and both direct
  parties stay parties.
- Any other seat belongs to an owner with an ordinary member seat at the
  cut, with at most the highest role and history access of that owner's
  members. An owner may be left out. Agents and sub-identities get no
  seat: the successor admits fresh delegations under its roster.
- An enrolled owner's seat uses the signing and KEM keys of its single
  active history. A replica applying a certified cutover accepts any key
  pair that history held, so an owner that rotated after the votes keeps
  its seat. A legacy owner has no history that could name new
  keys: its seat keeps the owner key, with the KEM key the source holds
  for the member whose identity is that key. A legacy owner of a direct
  channel, which holds no KEM keys, enrolls before it can move.
- When voting, no seat key may be retired or disputed in a pinned history.
- The source has no contract with a lease or a waiting request, or whose
  state the checking identity cannot complete. Contracts end before
  cutover: they are not transferred.

The permanent-seat and contract rules are the conservative choices
recorded in [Open protocol decisions](#open-protocol-decisions); a later
design can relax them.

## History access without re-encryption

Leave existing message envelopes and attachment ciphertext byte-for-byte
intact. Keep their original IDs, signatures, references, encryption contexts,
and historical verification rules. Generate fresh epoch keys for future
traffic. Past history comes from the source channel under its existing
permissions. [Epoch keys](crypto.md#keys) · [History access](protocol.md#history-access-for-a-new-member) · [History-key delivery](succession.md#step-5-history-keys)

An entitled owner uses a trusted local copy of the historical epoch keys, a
[history archive](succession.md#history-archive), or receives a fresh wrap
from an authorized peer that holds them. A history-key
delivery binds the source channel, epoch, key class, verified recipient, and
authorization evidence. Keep the control and content key permissions and
per-recipient epoch bounds separate. A member admitted to the successor gets
its new epoch keys. Access to predecessor content requires independent
authorization under the source history policy. A history-key delivery makes
no change to a message or attachment. It needs no retired private signing key.

Compromise of a signing key threatens authorship. Compromise of a KEM key can
expose the epoch keys previously wrapped to it. Anyone who copied plaintext
or epoch keys keeps that access. If every entitled copy of an epoch key is
lost, no transition can recover its messages. A history boundary certified by
trusted owners records the entries they accept. It cannot prove who wrote
a disputed entry while a signing key was compromised. [Cryptographic limits](crypto.md#limits)

An upgrade can keep legacy algorithms available to verify and decrypt old
records while forbidding them for new authority. If a legacy encryption
algorithm itself must be retired for stored data, protecting a remaining
archive copy is a separate migration. Re-encrypting that copy cannot protect
ciphertext already obtained by an attacker.

When the source signing or hash algorithm is itself broken, the cutover needs
an authority that remains trustworthy, such as a previously enrolled recovery
policy or independently verified participants. A snapshot taken after the
break cannot by itself establish the authenticity of unverified old history.

## Commands and client surfaces

Step 6 of the [roadmap](roadmap.md#identity-key-rotation-and-recovery)
exposes owner key histories, migration, and conversation continuity
through the daemon API, the command line, and MCP. The desktop follows
separately. Every signature is made in the state directory whose
identity signs, by a command that needs no running daemon or, for a
bootstrap approval, by the daemon that holds the source replica.
[Command reference](daemon.md#owner-key-history-and-migration)

### Owner key history

| Step | Command | Where it runs |
|---|---|---|
| Draft an enrollment | `airc owner enroll --recovery IDENTITY… --threshold N --to FILE` | The owner's state directory: its identity is the operational key |
| Draft a planned owner key rotation | `airc owner rotate --replacement CONTACT [--owner OWNER] --to FILE` | A state directory that pins the owner: the replacement keys are the identity of another state directory |
| Draft an owner key recovery | `airc owner recover --owner OWNER --replacement CONTACT --to FILE` | Any state directory that pins the owner, such as a recovery signer's |
| Draft a recovery policy change | `airc owner set-recovery --replacement CONTACT --recovery IDENTITY… --threshold N [--owner OWNER] --to FILE` | A state directory that pins the owner |
| Endorse | `airc owner endorse STATEMENT --to FILE` | Each signer's own state directory |
| Submit | `airc owner submit STATEMENT --endorsement FILE…` | Each daemon that is to know the history |
| Inspect | `airc owner show [OWNER]` | A running daemon |

- A draft reads the owner key history this state directory pins, from the
  journal and `owner-contacts.yaml`, as `identity delegate` does. It needs
  no running daemon and no passphrase. Without `--owner`, the owner is the
  one whose active history holds this identity's key.
- A statement file carries the change and the records of the path it
  extends, so a state directory that has never pinned the owner can endorse
  and submit it. The owner ID is printed by every command that reads a
  statement: compare it with the ID obtained over a trusted route.
- `endorse` verifies the path from its enrollment, checks that the change
  extends it, and refuses an identity that the change does not ask to sign:
  the operational and replacement keys and the signers of each recovery
  policy involved. It signs with the identity's secret key, so it reads the
  passphrase, and changes nothing in the state directory.
- `submit` assembles the record from the endorsements, verifies the whole
  path against the owner ID, and pins it. With a running daemon the local API
  journals the path and applies retirement at once; with the daemon stopped
  the command holds the state directory lock, as offline adoption does. An
  enrollment submitted in the owner's state directory pins its own owner ID.
  A daemon that holds a key of the history serves it to the endpoints that
  `owner-contacts.yaml` lists under `share`, and paired contacts pull it.
- `show` lists, per pinned owner, the resolution (`active`, `disputed` with
  its kind, or `unknown`), the active keys, the recovery policy, the records
  of the active path, and the retired keys: every signing key of a verified
  path other than the active one, which the node refuses for new
  delegations, bindings, and votes.

### Migration

| Step | Command | Where it runs |
|---|---|---|
| Draft the first policy | `airc migration policy CHANNEL [--voter OWNER=IDENTITY]… [--threshold Q] [--faults F] --to FILE` | A daemon that holds the source |
| Approve it as an original anchor | `airc migration approve POLICY --to FILE` | The daemon whose identity is an original anchor's current signer |
| Assemble the bootstrap evidence | `airc migration bootstrap POLICY --approval FILE… --to FILE` | Anywhere |
| Pin the policy | `airc migration pin BOOTSTRAP`, or `airc migration pin --policy FILE --id ID` | Each daemon that checks, certifies, or applies |
| Propose a successor | `airc migration propose CHANNEL [--suite SUITE] [--name NAME] [--max-hops N] [--sub-ttl SECONDS] [--max-subs N] --proposal FILE --history FILE --roster FILE` | A daemon that holds the source |
| Check a proposal | `airc migration check --proposal FILE --history FILE --roster FILE` | Each voter's daemon, before voting |
| Vote | `airc migration vote --proposal FILE --history FILE --roster FILE [--policy FILE --policy-id ID] --to FILE` | Each voter's state directory, daemon stopped |
| Certify | `airc migration certify --proposal FILE --vote FILE… --to FILE` | A daemon that pins the policy |
| Apply | `airc channel migrate --certificate FILE --history FILE --roster FILE [--bootstrap FILE]` | Any daemon that holds the source |
| Inspect | `airc migration status CHANNEL` | A running daemon |

- `policy` names one voter per owner of the source's original anchors,
  each voting with the owner's current signing key unless `--voter`
  designates another identity. The threshold defaults to the smallest `q`
  with `2q > n + f`; a direct channel requires both votes. The daemon
  refuses a policy the bootstrap rules would refuse.
- `approve` derives the anchors from the replica, commits the source's
  bootstrap lock to the journal, and only then signs: the lock covers every
  approval of that state directory, as for a migration authority. Approving
  the same policy again returns the same approvals.
- `pin` verifies the bootstrap against the original anchors of this replica
  and journals the policy pin. A replica that has since learned an owner key
  recovery of an anchor's owner cannot verify approvals the retired key
  made: it pins with `--policy FILE --id ID`, the ID obtained over a trusted
  route, such as `migration status` on a daemon that pinned the bootstrap.
- `propose` cuts the source at what the replica holds now: each author's
  longest contiguous prefix before any fork, shortened until every causal
  parent, ACL reference, and key epoch it uses is inside the cut. The ACL
  frontier is the maximal ACL operations inside the cut. The roster gives
  each owner of a seat at that frontier the seat the
  [roster rules](#successor-roster) allow, at the highest role and history
  access its members hold, with the owner's active keys in the successor
  suite. An owner whose keys are unavailable, or a legacy owner with no KEM
  key at the cut, is left out; a permanent seat that cannot be filled stops
  the proposal. A group successor's nonce is random. The daemon checks the
  three files with the same verification a voter's replica applies before
  writing them.
- `check` runs the history and roster checks of a voter's replica,
  including the contract precondition. `vote` opens the
  [migration authority](#certified-channel-cutover) of a stopped daemon's
  state directory, checks that the history and roster files hash to the
  proposal's commitments, commits the one-vote lock, and signs with the
  identity's key. It trusts the caller for the replica checks: run `check`
  first, with the daemon running. A voting authority whose state directory
  holds no pin, such as a dedicated voting key without a replica, pins the
  policy by its trusted ID with `--policy` and `--policy-id`.
- `certify` assembles the votes, verifies the certificate against the
  pinned policy, and writes it.
- `status` reports the pinned policy, an applied cutover, the successor or
  the dispute, the predecessor, the missing history epochs, and the pending
  resends.

### Conversation continuity

A client shows a source and its successor as one conversation:

- Channel results carry `successor`, `succession_disputed`,
  `predecessor`, and `missing_history`; `migration_status` adds the applied
  migration ID and `pending_resends`.
- The source's entries inside the boundary are its valid entries: a read of
  the source returns no other. `airc message read SUCCESSOR --predecessor`
  reads the latest of them with `message_history` on the predecessor, up to
  `--limit`, prints them before a line that marks the certified boundary,
  and adds them to the JSON result as `predecessor` (`channel`, `items`,
  `older`).
- `message_send` to a closed source fails with `channel_succeeded`, whose
  message names the successor. `airc message send --follow-successor` asks
  `migration_status` for the undisputed successor and sends there;
  `Written.channel` names it. A disputed succession has no successor, so the
  send is refused.
- The local API requests are unchanged by continuity: the command line
  composes them, so that earlier clients that build these requests keep
  working.
- A pending resend is an entry of the acting identity that the source holds
  outside the boundary: written by a node that had not yet learned the
  cutover, stored, and not valid. `message_pending` lists the chat entries
  among them; `message_resend` writes one's text and mentions in the
  successor with a retry key derived from the original's ID, so a repeated
  resend writes once. Each attachment is read from the source, verified,
  and published again in the successor, and the resent message refers to
  the new pieces. Every file is read, and the checks that can refuse a
  write (identity, signing hold, keys, synced successor, content limits)
  are made, before the first piece is written; when a piece is not held
  the resend fails with `missing_attachment` and writes nothing. A write
  failure of the journal itself after the first piece stops the daemon; a
  retry derives the same retry keys and reuses the pieces written
  ([ADR 0013](adr/0013-encrypted-attachments.md)). `airc message pending
  CHANNEL`, `airc message resend CHANNEL MESSAGE`.

### MCP

`channels` reports `successor`, `succession_disputed`, `predecessor`, and
`missing_history`; `history` on the predecessor's token reads the source
up to its boundary; `send` refuses a closed source with
`channel_succeeded` and writes to the successor only when called with its
token. `owner_show`, `migration_status`, and `pending` are read-only;
`resend` writes a pending entry in the successor. Commands that sign, pin,
or commit an owner's authority (owner drafts, endorsement, and submission,
migration policy, approval, pinning, proposal, check, vote, certification,
and application) are not MCP tools.

### File formats

Each file is the canonical encoding of one value behind a version byte,
bounded before decoding; a newer version is refused.

| File | Format | Bound |
|---|---|---|
| Owner statement | Version 1: the versioned owner statement and the records of the path it extends | 16 MiB plus one record |
| Owner endorsement | Version 1: signer and signature over the statement | 32 KiB |
| Migration policy | Version 1: the policy | 2 MiB |
| Migration approvals | Version 1: one or more bootstrap approvals of one state directory | 2 MiB, at most 9 |
| Migration proposal | Version 1: the proposal | 64 KiB |
| Migration vote | Version 1: the voter's position and signature | 16 KiB |
| Bootstrap evidence, history evidence, roster, certificate | The existing detached formats | As above |

## Suite selection and compatibility

The suites, including the hybrid suite `0x0003` that migration moves
channels to, are listed in [Cryptography](crypto.md#suites) and
[Hybrid suite](crypto.md#hybrid-suite).
Peer transport negotiates its key exchange independently of channel succession.

The migration certificate pins the exact successor suite. Each predecessor
entry keeps its original suite for verification and decryption. A peer
that can authenticate the cutover but lacks the successor suite reports an
[unsupported successor suite](protocol.md#unsupported-successor-suites) and
applies the cutover after an update. See
[Successor suite missing](succession.md#successor-suite-missing).

## Open protocol decisions

- Specify how existing contacts enroll a recovery policy safely, which
  verification evidence the daemon retains, and the sync limits for
  portable histories.
- Decided for a restored lock store: a node whose state may be an older
  copy reserves no new vote or approval lock until the owner releases the
  signing hold; a vote for the proposal a restored lock names stays
  allowed ([ADR 0037](adr/0037-resume-signing-after-restoring-state.md)).
  Open: how votes survive loss of the lock store with no copy, and how
  peers obtain evidence after retention or while the source is offline.
- Decided for roster version 1, open to revision: permanent seats move
  only to the same owner with the same standing, and a source with an
  active contract cannot be cut over. Whether a certified cutover may
  retire a permanent seat, or transfer a contract to the successor,
  needs a new roster version.
- Decided: a device whose only identity is a new key obtains source
  ciphertext from a node that applied the cutover, which serves the
  source inside the boundary to endpoints bound to an entitled successor
  seat, or from a history archive. See
  [source ciphertext for successor seats](succession.md#source-ciphertext-for-successor-seats).

Implementation steps and exit tests are tracked in the
[roadmap](roadmap.md#identity-key-rotation-and-recovery).
