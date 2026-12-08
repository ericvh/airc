//! Envelope admission, pending entries, and fork proofs.

use std::collections::BTreeSet;

use airc_crypto::{PublicKey, Registry};
use airc_proto::{AclOp, Body, Envelope, MsgId, Role, Signed, Verified, verify_chain};

use super::{Channel, Entry, Fork, Locals, Reject};
use crate::acl::{AclEntry, Op};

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
pub(crate) struct Incoming {
    signed: Signed<Envelope>,
    verified: Verified,
    source: EntrySource,
}

impl Incoming {
    pub(crate) fn open(
        signed: Signed<Envelope>,
        source: EntrySource,
        registry: &Registry,
    ) -> Result<Self, airc_proto::Error> {
        let verified = Envelope::open(&signed, registry)?;
        Ok(Self {
            signed,
            verified,
            source,
        })
    }

    pub(crate) fn verified(&self) -> &Verified {
        &self.verified
    }

    pub(crate) fn payload_len(&self) -> usize {
        self.signed.payload().len()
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
                self.refresh(locals, &incoming.verified.id, registry, &mut readable);
                accepted.push(incoming.verified.id);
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
                        self.refresh(locals, &incoming.verified.id, registry, &mut readable);
                        accepted.push(incoming.verified.id);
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
        let (id, envelope) = (&incoming.verified.id, &incoming.verified.envelope);
        let signed = &incoming.signed;
        if matches!(incoming.source, EntrySource::Peer(_))
            && !self.retains_at(envelope, self.retention.epoch_ms)
        {
            return Outcome::Rejected(Reject::OutsideRetention);
        }
        if let Some(entry) = self.entries.get_mut(id) {
            if entry.signed.is_some() {
                return Outcome::Duplicate;
            }
            entry.signed = Some(signed.clone());
            entry.envelope = envelope.clone();
            self.unsaved.insert(id.clone());
            return Outcome::Accepted;
        }
        let author = &envelope.author;
        if self
            .forks
            .get(author)
            .is_some_and(|f| envelope.seq >= f.seq)
        {
            return Outcome::Rejected(Reject::Forked);
        }
        if let Some(held) = self.slots.get(&(author.clone(), envelope.seq)) {
            let Some(first) = self.entries[held].signed.clone() else {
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

        let mut acl_entry = None;
        if self.direct.is_none()
            && let Some(op) = op
        {
            let resolved = match op {
                AclOp::Create(genesis, _) => {
                    let Ok(principal) = verify_chain(
                        &genesis.creator_chain,
                        &genesis.creator,
                        Some(&self.id),
                        envelope.timestamp_ms,
                        registry,
                    ) else {
                        return Outcome::Rejected(Reject::Chain);
                    };
                    if principal.sub.is_some() {
                        // A sub-identity creates no channel.
                        return Outcome::Rejected(Reject::Chain);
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
                    let Ok(principal) = verify_chain(
                        &grant.chain,
                        &grant.subject,
                        Some(&self.id),
                        envelope.timestamp_ms,
                        registry,
                    ) else {
                        return Outcome::Rejected(Reject::Chain);
                    };
                    // The window of a sub-delegation is bounded by the
                    // channel, whatever clock its issuer used.
                    if principal.sub.as_ref().is_some_and(|terms| {
                        terms.not_after_ms.saturating_sub(terms.not_before_ms)
                            > self.sub_lifetime_ms
                    }) {
                        return Outcome::Rejected(Reject::Chain);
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
                    dependents: dependents
                        .iter()
                        .map(|d| (d.identity.clone(), d.through_seq))
                        .collect(),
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
                    dependents: dependents
                        .iter()
                        .map(|d| (d.identity.clone(), d.through_seq))
                        .collect(),
                },
                AclOp::Leave => Op::Leave,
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
                        return Outcome::Rejected(Reject::Chain);
                    };
                    let Ok(principal) = verify_chain(
                        &opened.value.replacement_chain,
                        &opened.value.replacement,
                        Some(&self.id),
                        envelope.timestamp_ms,
                        registry,
                    ) else {
                        return Outcome::Rejected(Reject::Chain);
                    };
                    let state = self.acl.state_at(&envelope.auth);
                    if !state.can_rotate_to(
                        author,
                        &opened.value.replacement,
                        &principal.owner,
                        principal.kind,
                    ) {
                        return Outcome::Rejected(Reject::Chain);
                    }
                    Op::Rotate {
                        successor: opened.value.replacement,
                        kem_key: opened.value.replacement_kem,
                        owner: principal.owner,
                        kind: principal.kind,
                        fresh: keys.fresh,
                    }
                }
            };
            acl_entry = Some(AclEntry {
                author: author.clone(),
                seq: envelope.seq,
                auth: envelope.auth.clone(),
                op: resolved,
            });
        }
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

        self.slots
            .insert((author.clone(), envelope.seq), id.clone());
        self.order.push(id.clone());
        for reference in envelope
            .prev
            .iter()
            .chain(&envelope.parents)
            .chain(&envelope.auth)
        {
            self.tips.remove(reference);
        }
        self.tips.insert(id.clone());
        if let Some(key) = envelope.idem {
            let slot = self
                .idem
                .entry((author.clone(), key))
                .or_insert_with(|| id.clone());
            if self
                .entries
                .get(slot)
                .is_some_and(|e| e.envelope.seq > envelope.seq)
            {
                *slot = id.clone();
            }
        }
        // An entry outside an applied cutover's boundary is held so that
        // sync goes on with peers that have not learned the cutover. It
        // changes no membership and delivers no keys.
        let outside = self.outside_boundary(author, envelope.seq);
        if let Some(entry) = acl_entry.filter(|_| !outside) {
            self.acl.insert(id.clone(), entry);
            self.subchannel_cache.clear();
            self.invalidate_addressing();
        }
        if let Some(keys) = op.and_then(AclOp::keys).filter(|_| !outside) {
            self.absorb(id, envelope, keys, locals, registry);
            if !keys.fresh {
                // A delivery of earlier keys answers its recipients' requests.
                let served: BTreeSet<&PublicKey> = keys.recipients().collect();
                self.requests.retain(|_, author| !served.contains(author));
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
                signed: Some(signed.clone()),
                envelope: envelope.clone(),
                arrived_ms,
            },
        );
        self.unsaved.insert(id.clone());
        if op.is_some() && self.retention.since_ms.is_some() {
            self.refresh_retention();
        }
        Outcome::Accepted
    }

    /// Checks the envelope's body form and the references needed to admit it.
    fn check_references<'a>(&self, envelope: &'a Envelope) -> Result<Option<&'a AclOp>, Blocked> {
        let op = match &envelope.body {
            Body::Acl(op) => Some(op),
            Body::KeyRequest { .. } if self.direct.is_none() => None,
            Body::Sealed(sealed) => {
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
            && let Some(held) = self.slots.get(&(author.clone(), before))
            && Some(held) != envelope.prev.as_ref()
        {
            return false;
        }
        self.slots
            .get(&(author.clone(), envelope.seq + 1))
            .is_none_or(|after| self.entries[after].envelope.prev.as_ref() == Some(id))
    }

    /// Checks that a key update is wrapped to exactly the identities the
    /// operation must deliver keys to, under the membership it cites.
    ///
    /// Records that `author` signed two entries at `seq`. Returns whether
    /// this lowered the author's fork point.
    pub fn record_fork(
        &mut self,
        author: PublicKey,
        seq: u64,
        first: Signed<Envelope>,
        second: Signed<Envelope>,
    ) -> bool {
        if self.forks.get(&author).is_some_and(|f| f.seq <= seq) {
            return false;
        }
        self.acl.remove_from(&author, seq);
        self.subchannel_cache.clear();
        self.invalidate_addressing();
        self.forks.insert(author, Fork { seq, first, second });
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
        if let Some((a, b)) = &self.direct {
            return if envelope.author == *a || envelope.author == *b {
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
                        && (m.issuer.as_ref() == Some(&envelope.author)
                            || m.owner == envelope.author)
                }) =>
            {
                Role::Reader
            }
            Body::Acl(AclOp::Grant(_) | AclOp::Revoke { .. } | AclOp::Mailbox { .. }) => {
                Role::Admin
            }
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
