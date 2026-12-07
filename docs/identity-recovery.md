# Identity key rotation and channel recovery

State: proposed. AiRC currently supports [consensual seat rotation within
one group](daemon.md#rotating-group-identities). Owner-wide key retirement,
independent recovery, and certified channel succession are planned.
[Proposed decision](adr/0028-owner-key-recovery.md) · [Roadmap](roadmap.md#identity-key-rotation-and-recovery)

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

An enrolled owner has a stable identifier anchored in an initial record that
contacts can pin. An update is a canonical, versioned, domain-separated signed
record. It binds the owner ID, the previous record, the next sequence number,
the keys being retired, and the replacement signing and encapsulation keys and
their suite. Both the current and replacement signing keys authorize a planned
rotation. The replacement also demonstrates possession of its decapsulation
key before it receives channel keys.

Set the recovery policy before compromise. It can designate an offline key
or a threshold of independently held keys. Changing an enrolled recovery
policy requires authorization under that policy. An emergency record cites
the trusted recovery policy, retires the compromised keys, and binds the
replacement, which signs its acceptance. The old signing key has no vote in
that operation. A valid recovery record supersedes conflicting transitions
and their descendants when their authority traces only to the compromised
signing key. Recovery policy changes and recovery records need an independently
verifiable order so an attacker cannot manufacture a later policy with the
stolen key.

Peers store verified records and the accepted state durably. They can relay
the records over peer sync or verify a portable notice received separately.
Contact updates do not require a common group or disclosure of its roster.
Repeated records have no effect and peers reject rollback. Conflicting
updates with the same authority remain disputed until independent recovery
resolves them. An offline peer learns of a retirement when it receives the
evidence. A peer that has verified the retirement stops using the old keys
for new authentication, contact updates, delegations, or encryption.
Previously valid signatures can still be checked under the rules and keys
that applied at the relevant history boundary.

Without an enrolled independent recovery authority, a notice signed by the
compromised key cannot establish continuity. Contacts verify the new key
through a trusted route independent of the compromised key. New keys should
be generated in an uncompromised environment. Sequential verification against
pinned trust is an established rollover pattern. [TUF root updates](https://theupdateframework.github.io/specification/latest/#update-the-root-role)

## Certified channel cutover

Same-suite planned rotation can use the existing group seat transfer. A
compromise uses a separate authorization path. An authorized admin can already
revoke an ordinary member and admit a verified replacement in that suite. The
current protocol has no admin override for permanent creator or observer seats.
The migration design must preserve the channel's guarantees for these seats
and specify how its permanent roles can move to verified replacements.
[Existing membership and rotation rules](protocol.md#membership) · [Observers](crypto.md#observers)

A channel migration policy identifies which owners can authorize a cutover and
sets the threshold before it is needed. Count signatures once per owner and
verify them against a frozen, authenticated electorate. The authority of a
compromised participant's key cannot be used as independent approval of its
replacement. The rules need to specify how a verified recovery affects a
signer's eligibility. Select the threshold and locking rule so two valid
certificates for the same cutover would require an honest owner to sign both
under the stated fault assumptions. For `n` eligible owners, a threshold of
`q` and at most `f` dishonest owners, quorum intersection requires
`2q − n > f`. An unavailable quorum stalls the cutover.
Conflicting valid certificates are evidence of a failure of those assumptions;
peers surface the conflict and stop advancing that channel. The existing
coordination certificate model supplies a precedent for owner counting and
conflict handling. [Quorum decisions](coordination.md#decision-modes) · [Finality](coordination.md#finality)

The certificate signs one proposal covering all of the following:

- Source channel ID, previous cutover if any, and the ACL state used to
  establish the electorate.
- The accepted history boundary, expressed as authenticated log heads and
  their ancestry. Signed log evidence determines which entries belong to the
  accepted prefix. Author-supplied timestamps cannot resolve a dispute.
- The successor channel's genesis ID, version, suite, and the approved roster
  with each owner's active keys, role, observer status, and history policy.
  Successor bootstrap and admission must agree with that roster.

AiRC pins a suite at channel creation, and sealed entries authenticate their
original channel and epoch. For a suite change, prepare a successor channel
with a new ID and bind both IDs in the detached cutover certificate. Keep the
old channel ID and original records. Clients can display the two channels as
one conversation, with a visible migration boundary and new sends routed to
the successor. A successor admits fresh delegations under its roster; the
cutover does not carry authority granted by the compromised key into the new
channel. Direct channels use the same continuity principle with both
contacts verifying the replacement and agreeing to the new channel. Their IDs
are derived from the participants' keys. MLS reinitialization illustrates the
use of a successor group for a suite change. [AiRC suite pinning](crypto.md#no-negotiation) · [Sealed bodies](../crates/proto/src/keys.rs) · [Channel IDs](../crates/proto/src/ids.rs) · [MLS reinitialization](https://www.rfc-editor.org/rfc/rfc9420.html#section-11.2)

Apply the certificate durably and idempotently before activating the successor.
Generate fresh control and content epoch keys and wrap them only to approved
active keys. After learning the cutover, updated peers accept late deliveries
within the authenticated history boundary and refuse new entries on the source
channel. Entries outside the boundary remain unconfirmed. A client can let an
author explicitly resend a pending message in the successor. A peer that
misses the notice may still send under an old epoch until it learns the
cutover. Legacy clients need an upgrade notice. Consent to a migration cannot
retrofit cutover enforcement into older software.

## History access without re-encryption

Leave existing message envelopes and attachment ciphertext byte-for-byte
intact. Keep their original IDs, signatures, references, encryption contexts,
and historical verification rules. Generate fresh epoch keys for future
traffic. Past history comes from the source channel under its existing
permissions. [Epoch keys](crypto.md#keys) · [History access](crypto.md#history-access)

An entitled owner uses a trusted local copy of the historical epoch keys or
receives a fresh wrap from an authorized peer that holds them. A history-key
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

## Suite selection and compatibility

AiRC currently ships Ed25519/X25519 and ML-DSA-65/ML-KEM-768 production
suites. RSA and composite signatures are examples for a future migration.
ML-DSA-87 + ECDSA P-384 has a standardized composite construction. A suite
using it must require both component signatures to verify under the composite
algorithm and specify a separate KEM such as ML-KEM. The cutover certificate
pins the chosen suite and peers refuse a weaker substitute. Use maintained
implementations and published test vectors when registering a new suite.
[AiRC suites](crypto.md#suites) · [Composite ML-DSA](https://www.rfc-editor.org/rfc/rfc10073.html) · [ML-KEM](https://csrc.nist.gov/pubs/fips/203/final)

## Open protocol decisions

- Choose the owner record encoding, recovery ordering and limits, and how
  existing contacts enroll a recovery policy safely.
- Specify the channel electorate, threshold and locking rules, including
  legacy channels and permanent seats. Define how active coordination contracts
  are closed or transferred before successor activation. Choose how peers obtain
  verification evidence after retention or while the source channel is offline.
- Specify how historical entitlement and recovered key material survive
  restart, how peers resume interrupted deliveries, and the wire and journal
  versions needed for the compatibility policy.

Implementation steps and exit tests are tracked in the
[roadmap](roadmap.md#identity-key-rotation-and-recovery).
