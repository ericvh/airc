//! Envelope admission, pending entries, and fork proofs.

use std::collections::BTreeSet;
use std::sync::Arc;

use airc_crypto::{PublicKey, Registry};
use airc_proto::{
    AclOp, Body, Delegation, Dependent, Envelope, MsgId, Principal, Role, Signed, Verified,
    verify_chain,
};

use super::{Channel, Entry, Fork, Locals, Reject};
use crate::acl::{AclEntry, Op};

/// The cutoffs a removal or demotion names for sub-identities.
fn dependent_cutoffs(dependents: &[Dependent]) -> Vec<(PublicKey, Option<u64>)> {
    dependents
        .iter()
        .map(|dependent| (dependent.identity.clone(), dependent.through_seq))
        .collect()
}

/// Envelopes held back until their references arrive.
const MAX_PENDING: usize = 1024;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum EntrySource {
    Local(u64),
    Peer(u64),
    Journal(Option<u64>),
}

impl EntrySource {
    fn arrived_ms(self) -> Option<u64> {
        match self {
            Self::Local(now_ms) | Self::Peer(now_ms) => Some(now_ms),
            Self::Journal(arrived_ms) => arrived_ms,
        }
    }
}

/// A signed envelope and the verified data opened from the same bytes.
/// The decoded envelope is shared with the entry that stores it.
pub(crate) struct Incoming {
    signed: Signed<Envelope>,
    id: MsgId,
    envelope: Arc<Envelope>,
    source: EntrySource,
}

impl Incoming {
    /// An entry `verified` was opened from: by [`Envelope::open`] or
    /// [`Envelope::open_peeked`] for `signed`.
    pub(crate) fn opened(
        signed: Signed<Envelope>,
        verified: Verified,
        source: EntrySource,
    ) -> Self {
        Self {
            signed,
            id: verified.id,
            envelope: Arc::new(verified.envelope),
            source,
        }
    }

    /// An entry this node signed: [`Envelope::seal_verified`] already
    /// produced what verification would.
    pub(crate) fn signed_here(signed: Signed<Envelope>, verified: Verified, now_ms: u64) -> Self {
        Self::opened(signed, verified, EntrySource::Local(now_ms))
    }

    /// The entry's ID.
    pub(crate) fn id(&self) -> &MsgId {
        &self.id
    }

    /// The verified envelope.
    pub(crate) fn envelope(&self) -> &Envelope {
        &self.envelope
    }
}

/// Result of offering one envelope to a replica.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Outcome {
    Accepted,
    Duplicate,
    /// Held until missing ACL references arrive.
    Pending,
    Rejected(Reject),
    /// The envelope conflicts with a held one at the same log position.
    Fork,
}

pub(crate) struct Ingested {
    pub outcome: Outcome,
    /// Entries stored by this call, including released pending ones.
    pub accepted: Vec<MsgId>,
    /// Streams gaining readable content as the replica stored these entries.
    pub readable: BTreeSet<(PublicKey, Option<MsgId>)>,
    /// Authors newly proven forked by this call.
    pub forked: Vec<PublicKey>,
}

enum Blocked {
    Pending,
    Rejected(Reject),
}

impl From<Blocked> for Outcome {
    fn from(blocked: Blocked) -> Self {
        match blocked {
            Blocked::Pending => Self::Pending,
            Blocked::Rejected(reason) => Self::Rejected(reason),
        }
    }
}

impl Channel {
    /// Offers an envelope, retries held ones, and updates what each local
    /// identity can read.
    pub fn ingest(&mut self, incoming: Incoming, registry: &Registry, locals: &Locals) -> Ingested {
        let mut forked = Vec::new();
        let arrived_ms = incoming.source.arrived_ms();
        let outcome = self.offer(&incoming, arrived_ms, registry, locals, &mut forked);
        let mut accepted = Vec::new();
        let mut readable = BTreeSet::new();
        match outcome {
            Outcome::Accepted => {
                self.refresh(locals, &incoming.id, registry, &mut readable);
                accepted.push(incoming.id);
            }
            Outcome::Pending => {
                if self.pending.len() == MAX_PENDING {
                    self.pending.remove(0);
                }
                self.pending.push(incoming);
            }
            _ => {}
        }
        // Each accepted entry can release held ones.
        let mut progress = outcome == Outcome::Accepted;
        while progress && !self.pending.is_empty() {
            progress = false;
            for incoming in std::mem::take(&mut self.pending) {
                let accepted_ms = match incoming.source {
                    EntrySource::Journal(stored_ms) => stored_ms,
                    _ => arrived_ms,
                };
                match self.offer(&incoming, accepted_ms, registry, locals, &mut forked) {
                    Outcome::Accepted => {
                        progress = true;
                        self.refresh(locals, &incoming.id, registry, &mut readable);
                        accepted.push(incoming.id);
                    }
                    Outcome::Pending => self.pending.push(incoming),
                    _ => {}
                }
            }
        }
        Ingested {
            outcome,
            accepted,
            readable,
            forked,
        }
    }

    fn offer(
        &mut self,
        incoming: &Incoming,
        arrived_ms: Option<u64>,
        registry: &Registry,
        locals: &Locals,
        forked: &mut Vec<PublicKey>,
    ) -> Outcome {
        let (id, envelope) = (&incoming.id, &*incoming.envelope);
        let signed = &incoming.signed;
        if matches!(incoming.source, EntrySource::Peer(_))
            && let Some(reject) = self.refuses_from_peer(id, envelope)
        {
            return Outcome::Rejected(reject);
        }
        if let Some(entry) = self.entries.get(id) {
            // A copy brings back a pruned entry, or the body of one held as
            // a header alone, unless a retraction removed it.
            let restores = !entry.is_signed() || (!entry.has_body() && envelope.has_body());
            if !restores || self.refuses_body(id, envelope, registry) {
                return Outcome::Duplicate;
            }
            let entry = self.entries.get_mut(id).expect("held");
            entry.held = super::Held::Memory(signed.clone());
            self.summary.take();
            entry.envelope = Arc::clone(&incoming.envelope);
            entry.shed = None;
            self.unsaved.insert(id.clone());
            self.shed_body(id);
            return Outcome::Accepted;
        }
        let author = &envelope.author;
        if self.forked_at(author, envelope.seq) {
            return Outcome::Rejected(Reject::Forked);
        }
        if let Some(held) = self.slots().get(&(author.clone(), envelope.seq)) {
            let Some(first) = self.signed(held) else {
                return Outcome::Rejected(Reject::BrokenChain);
            };
            if self.record_fork(author.clone(), envelope.seq, first, signed.clone()) {
                forked.push(author.clone());
            }
            return Outcome::Fork;
        }
        if !self.links_held(id, envelope) {
            return Outcome::Rejected(Reject::BrokenChain);
        }

        let op = match self.check_references(envelope) {
            Ok(op) => op,
            Err(blocked) => return blocked.into(),
        };

        let acl_entry = match op.filter(|_| self.direct.is_none()) {
            Some(op) => match self.acl_op(op, envelope, registry) {
                Ok(resolved) => Some(AclEntry {
                    author: author.clone(),
                    seq: envelope.seq,
                    auth: envelope.auth.clone(),
                    op: resolved,
                }),
                Err(reject) => return Outcome::Rejected(reject),
            },
            None => None,
        };
        let sub_issuer = match acl_entry.as_ref().map(|entry| &entry.op) {
            Some(Op::Grant {
                sub: Some((issuer, _)),
                ..
            }) => Some(issuer.clone()),
            _ => None,
        };
        if let Err(reject) = self.authorized(envelope, sub_issuer.as_ref()) {
            return Outcome::Rejected(reject);
        }
        let replacement = match acl_entry.as_ref().map(|entry| &entry.op) {
            Some(Op::Rotate { successor, .. }) => Some(successor),
            _ => None,
        };
        if let Some(op) = op
            && let Err(reject) = self.check_keys(envelope, op, replacement)
        {
            return Outcome::Rejected(reject);
        }

        self.store_admitted(incoming, acl_entry, op, arrived_ms, locals, registry);
        Outcome::Accepted
    }

    /// Stores an admitted entry and applies what it changes: tips, retry
    /// keys, membership, keys, and key requests.
    fn store_admitted(
        &mut self,
        incoming: &Incoming,
        acl_entry: Option<AclEntry>,
        op: Option<&AclOp>,
        arrived_ms: Option<u64>,
        locals: &Locals,
        registry: &Registry,
    ) {
        let (id, envelope) = (&incoming.id, &*incoming.envelope);
        let author = &envelope.author;
        self.name_author(author);
        let arrival = self.order.len();
        let index = super::arrival_index(arrival);
        self.slot_index
            .insert((author.clone(), envelope.seq), index);
        self.order.push(id.clone());
        for reference in envelope
            .prev
            .iter()
            .chain(&envelope.parents)
            .chain(&envelope.auth)
        {
            if !self.tips.remove(reference) && !self.entries.contains_key(reference) {
                self.awaited.insert(reference.clone());
            }
        }
        // An entry that a held entry already refers to arrived after it.
        if !self.awaited.remove(id) {
            self.tips.insert(id.clone());
        }
        if let Some(key) = envelope.idem {
            let slot = self
                .idem_index
                .entry((author.clone(), key))
                .or_insert(index);
            if self
                .entries
                .get(&self.order[*slot as usize])
                .is_some_and(|e| e.envelope.seq > envelope.seq)
            {
                *slot = index;
            }
        }
        // An entry outside an applied cutover's boundary is held so that
        // sync goes on with peers that have not learned the cutover. It
        // changes no membership and delivers no keys.
        let outside = self.outside_boundary(author, envelope.seq);
        let archive_excludes = !self.archived_position(author, envelope.seq);
        let mut before = None;
        if let Some(entry) = acl_entry.filter(|_| !outside) {
            before = Some(self.acl.current());
            self.acl.insert(id.clone(), entry);
            self.subchannel_cache.clear();
            self.invalidate_addressing();
        }
        if let Some(keys) = op.and_then(AclOp::keys).filter(|_| !outside) {
            let no_keys = Locals::new();
            self.absorb(
                id,
                envelope,
                keys,
                if archive_excludes { &no_keys } else { locals },
                registry,
            );
            if !keys.fresh && !archive_excludes {
                // A delivery of earlier keys answers its recipients' requests.
                self.requests.retain(|_, author| !keys.delivers_to(author));
            }
        }
        if matches!(envelope.body, Body::KeyRequest { .. }) {
            self.requests.insert(id.clone(), author.clone());
        }
        if op.is_some() {
            // Membership decides who sees ACL operations.
            self.dirty.extend(locals.keys().cloned());
        }
        self.entries.insert(
            id.clone(),
            Entry {
                arrival,
                held: super::Held::Memory(incoming.signed.clone()),
                envelope: Arc::clone(&incoming.envelope),
                arrived_ms,
                shed: None,
            },
        );
        self.unsaved.insert(id.clone());
        if envelope.has_body() {
            self.summary_stored(author, envelope.seq, id);
        } else {
            self.summary_changed();
        }
        if op.is_some() && self.retention.since_ms.is_some() {
            self.refresh_retention();
        }
        self.index_revision(id, envelope);
        // A retraction removes its target, a target arriving after its
        // retraction is kept without its body, and so is an edit, reaction,
        // or attachment piece of a retracted message.
        self.note_stored(id, registry);
        if let Some(target) = envelope.body.retracts() {
            self.enforce_retraction(&target.clone(), registry);
        } else if self.revisions.holds_retraction_of(id) {
            self.enforce_retraction(id, registry);
        }
        if op.is_some() {
            // A membership change can make a retraction hold or stop
            // holding. Retention that moved can too.
            match before {
                Some(before) if self.retention.since_ms.is_none() => {
                    self.revisions.mark_membership_recheck(before, id);
                }
                _ => self.revisions.mark_recheck(),
            }
        }
        self.recheck_retractions(registry);
        if op.is_some() {
            self.revision_changed();
        }
        self.shed_body(id);
    }

    /// Translates an ACL operation into the form the ACL graph resolves,
    /// verifying the delegation chains it carries at the entry's own
    /// timestamp, so that every peer reaches the same verdict.
    fn acl_op(
        &mut self,
        op: &AclOp,
        envelope: &Envelope,
        registry: &Registry,
    ) -> Result<Op, Reject> {
        let author = &envelope.author;
        Ok(match op {
            AclOp::Create(genesis, _) => {
                let principal = self.chain_principal(
                    &genesis.creator_chain,
                    &genesis.creator,
                    envelope,
                    registry,
                )?;
                if principal.sub.is_some() {
                    // A sub-identity creates no channel.
                    return Err(Reject::Chain);
                }
                self.max_hops = genesis.max_hops;
                self.sub_lifetime_ms = genesis.sub_lifetime_ms;
                Op::Create {
                    max_subs: genesis.max_subs,
                    owner: principal.owner,
                    kind: principal.kind,
                    creator_kem: genesis.creator_kem.clone(),
                    observers: genesis
                        .observers
                        .iter()
                        .map(|o| (o.identity.clone(), o.kem_key.clone()))
                        .collect(),
                }
            }
            AclOp::Grant(grant) => {
                // Evaluated at the grant's own timestamp so that every
                // peer reaches the same verdict.
                let principal =
                    self.chain_principal(&grant.chain, &grant.subject, envelope, registry)?;
                // The window of a sub-delegation is bounded by the
                // channel, whatever clock its issuer used.
                if principal.sub.as_ref().is_some_and(|terms| {
                    terms.not_after_ms.saturating_sub(terms.not_before_ms) > self.sub_lifetime_ms
                }) {
                    return Err(Reject::Chain);
                }
                Op::Grant {
                    subject: grant.subject.clone(),
                    owner: principal.owner,
                    kind: principal.kind,
                    role: grant.role,
                    history: grant.history,
                    kem_key: grant.kem_key.clone(),
                    sub: principal
                        .sub
                        .map(|terms| (terms.issuer, terms.not_after_ms)),
                }
            }
            AclOp::Revoke {
                subject,
                through_seq,
                dependents,
                ..
            } => Op::Revoke {
                subject: subject.clone(),
                through: *through_seq,
                dependents: dependent_cutoffs(dependents),
            },
            AclOp::Demote {
                subject,
                admission,
                role,
                through_seq,
                dependents,
            } => Op::Demote {
                subject: subject.clone(),
                admission: admission.clone(),
                role: *role,
                through: *through_seq,
                dependents: dependent_cutoffs(dependents),
            },
            AclOp::Leave => Op::Leave,
            AclOp::ChannelPolicy {
                edits,
                operator_retraction,
            } => Op::ChannelPolicy(crate::acl::Policy {
                edits: *edits,
                operator_retraction: *operator_retraction,
            }),
            AclOp::Mailbox {
                transport,
                endpoint,
                enabled,
            } => Op::Mailbox {
                transport: *transport,
                endpoint: endpoint.clone(),
                enabled: *enabled,
            },
            AclOp::Rekey(_) => Op::Rekey,
            AclOp::Rotate { consent, keys } => {
                let Ok(opened) = consent.open(registry) else {
                    return Err(Reject::Chain);
                };
                let principal = self.chain_principal(
                    &opened.value.replacement_chain,
                    &opened.value.replacement,
                    envelope,
                    registry,
                )?;
                let state = self.acl.state_at(&envelope.auth);
                if !state.can_rotate_to(
                    author,
                    &opened.value.replacement,
                    &principal.owner,
                    principal.kind,
                ) {
                    return Err(Reject::Chain);
                }
                Op::Rotate {
                    successor: opened.value.replacement,
                    kem_key: opened.value.replacement_kem,
                    owner: principal.owner,
                    kind: principal.kind,
                    fresh: keys.fresh,
                }
            }
        })
    }

    /// The principal of a delegation chain for `subject` in this channel, at
    /// the entry's timestamp.
    fn chain_principal(
        &self,
        chain: &[Signed<Delegation>],
        subject: &PublicKey,
        envelope: &Envelope,
        registry: &Registry,
    ) -> Result<Principal, Reject> {
        verify_chain(
            chain,
            subject,
            Some(&self.id),
            envelope.timestamp_ms,
            registry,
        )
        .map_err(|_| Reject::Chain)
    }

    /// Checks the envelope's body form and the references needed to admit it.
    fn check_references<'a>(&self, envelope: &'a Envelope) -> Result<Option<&'a AclOp>, Blocked> {
        let op = match &envelope.body {
            Body::Acl(op) => Some(op),
            Body::KeyRequest { .. } if self.direct.is_none() => None,
            body if let Some(sealed) = body.sealed() => {
                if !self.epochs.contains_key(&sealed.epoch) {
                    return Err(self.missing_reference(&sealed.epoch, Reject::BadEpoch));
                }
                None
            }
            _ => return Err(Blocked::Rejected(Reject::Plaintext)),
        };
        if self.direct.is_none() && !matches!(op, Some(AclOp::Create(..))) {
            if !self.acl.has_genesis() {
                return Err(Blocked::Pending);
            }
            for reference in &envelope.auth {
                if !self.acl.contains(reference) {
                    return Err(self.missing_reference(reference, Reject::BadAuth));
                }
            }
        }
        Ok(op)
    }

    fn missing_reference(&self, id: &MsgId, wrong_kind: Reject) -> Blocked {
        if self.entries.contains_key(id) {
            Blocked::Rejected(wrong_kind)
        } else {
            Blocked::Pending
        }
    }

    pub(super) fn links_held(&self, id: &MsgId, envelope: &Envelope) -> bool {
        let author = &envelope.author;
        if let Some(before) = envelope.seq.checked_sub(1)
            && let Some(held) = self.slots().get(&(author.clone(), before))
            && Some(held) != envelope.prev.as_ref()
        {
            return false;
        }
        self.slots()
            .get(&(author.clone(), envelope.seq + 1))
            .is_none_or(|after| self.entries[after].envelope.prev.as_ref() == Some(id))
    }

    /// Checks that a key update is wrapped to exactly the identities the
    /// operation must deliver keys to, under the membership it cites.
    ///
    /// Records that `author` signed two entries at `seq`. Returns whether
    /// this lowered the author's fork point.
    /// Why an entry from a peer is refused on its header alone: outside
    /// the retained or archived history, or at or after a proven fork of
    /// its author when not already held. The fields need not be verified:
    /// a refusal changes no state, and a copy with other fields is another
    /// entry (ADR 0089).
    pub(crate) fn refuses_from_peer(&self, id: &MsgId, envelope: &Envelope) -> Option<Reject> {
        if !self.retains_at(envelope, self.retention.epoch_ms) {
            return Some(Reject::OutsideRetention);
        }
        if !self.expects_archive_entry(id, envelope) {
            return Some(Reject::OutsideArchive);
        }
        (!self.entries.contains_key(id) && self.forked_at(&envelope.author, envelope.seq))
            .then_some(Reject::Forked)
    }

    /// Whether `author`'s log is proven forked at or before `seq`. An entry
    /// there is refused, and a further proof there adds nothing.
    pub(crate) fn forked_at(&self, author: &PublicKey, seq: u64) -> bool {
        self.forks.get(author).is_some_and(|f| seq >= f.seq)
    }

    pub fn record_fork(
        &mut self,
        author: PublicKey,
        seq: u64,
        first: Signed<Envelope>,
        second: Signed<Envelope>,
    ) -> bool {
        if self.forked_at(&author, seq) {
            return false;
        }
        self.acl.remove_from(&author, seq);
        self.subchannel_cache.clear();
        self.invalidate_addressing();
        // The author's entries from `seq` on, and memberships its
        // operations made, stop counting.
        self.revisions.mark_recheck();
        self.forks.insert(author, Fork { seq, first, second });
        self.refresh_archive_access();
        self.summary_changed();
        if self.retention.since_ms.is_some() {
            self.refresh_retention();
        }
        true
    }

    /// Checks the author's standing under the ACL state the entry cites.
    ///
    /// `sub_issuer` is the issuer of the sub-delegation a grant's subject
    /// presents, if it presents one.
    fn authorized(
        &mut self,
        envelope: &Envelope,
        sub_issuer: Option<&PublicKey>,
    ) -> Result<(), Reject> {
        if let Some(party) = self.direct_party(&envelope.author) {
            return if party {
                Ok(())
            } else {
                Err(Reject::NotMember)
            };
        }
        let state = self.acl.state_at(&envelope.auth);
        let role = state
            .members
            .get(&envelope.author)
            .map(|member| member.role);
        let needed = match &envelope.body {
            Body::Acl(AclOp::Create(..)) => return Ok(()),
            Body::Acl(AclOp::Demote {
                subject,
                admission,
                role: lower,
                dependents,
                ..
            }) => {
                if !role.is_some_and(|actor| state.may_demote(actor, subject, admission, *lower))
                    || !state
                        .demoted_helpers(subject, *lower)
                        .eq(dependents.iter().map(|d| &d.identity))
                {
                    return Err(Reject::Role);
                }
                Role::Operator
            }
            Body::Acl(AclOp::Grant(grant))
                if let Some(issuer) = sub_issuer
                    && (envelope.version >= airc_proto::OPERATOR_ENVELOPE_VERSION
                        || role == Some(Role::Operator)) =>
            {
                if !state.may_grant_sub(
                    &envelope.author,
                    issuer,
                    &grant.subject,
                    grant.role,
                    grant.history,
                ) {
                    return Err(Reject::Role);
                }
                Role::Reader
            }
            // Earlier versions retained a grant even when the resolver
            // declined to apply it.
            Body::Acl(AclOp::Grant(_)) if sub_issuer == Some(&envelope.author) => Role::Reader,
            Body::Acl(AclOp::Grant(grant)) if role == Some(Role::Operator) => {
                if !state.may_grant_member(
                    Role::Operator,
                    &grant.subject,
                    grant.role,
                    grant.history,
                ) {
                    return Err(Reject::Role);
                }
                Role::Operator
            }
            Body::Acl(AclOp::Revoke { subject, .. }) if role == Some(Role::Operator) => {
                if !state.may_revoke(&envelope.author, Role::Operator, subject) {
                    return Err(Reject::Role);
                }
                Role::Operator
            }
            Body::Acl(AclOp::Revoke { subject, .. })
                if state.members.get(subject).is_some_and(|m| {
                    m.issuer.is_some()
                        && (m.issued_by(&envelope.author) || m.owner == envelope.author)
                }) =>
            {
                Role::Reader
            }
            Body::Acl(
                AclOp::Grant(_)
                | AclOp::Revoke { .. }
                | AclOp::Mailbox { .. }
                | AclOp::ChannelPolicy { .. },
            ) => Role::Admin,
            Body::Acl(AclOp::Rekey(_)) => Role::Operator,
            body if body.is_control() => Role::Reader,
            _ => Role::Writer,
        };
        match role {
            None => Err(Reject::NotMember),
            Some(role) if role < needed => Err(Reject::Role),
            Some(_) => Ok(()),
        }
    }
}
