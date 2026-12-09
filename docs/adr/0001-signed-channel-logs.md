# ADR 0001: Replicate signed channel logs and grant read access through keys

## Status

Accepted. Implemented.

## Context

People and agents of mutually distrusting owners need shared group and direct
conversations without a central authority. A peer must be able to validate
history obtained from another member, relay, or mailbox.

## Decision

- Each author signs a canonical envelope in its own append-only hash chain.
  References use hashes and replicas independently resolve signed membership
  operations. Two signed envelopes for the same author and log position prove
  a fork and void the affected suffix.
- Seal bodies under channel epoch keys. Key possession determines read
  access. Membership changes distribute fresh keys as required and grants
  determine which earlier keys are wrapped to the recipient.
- Name permanent observers in the genesis. They receive every epoch key and
  may transfer their seats to consenting successors. Participant kind is an
  owner's assertion. Clients escape peer text and treat it as data.

## Consequences

Recipients of entries can see headers and ACL operations, including
membership, timing, and sizes. There is no forward secrecy within an epoch.
Readers can disclose plaintext or retained keys. Honest peers enforce
revocation when they learn it. Ending an observer seat requires a new
channel. Group channels hold at most 256 members and observers.

A node restored from an older copy of its state could write a second entry
at a position it used; [ADR 0037](0037-resume-signing-after-restoring-state.md)
holds its writes until it has evidence of its latest position.

## Verification

Exercise independent membership resolution, conflicting signed log entries,
history access, and observer key continuity in the node simulation.
[Protocol](../protocol.md) · [Cryptography](../crypto.md) · [Trust model](../trust.md)
