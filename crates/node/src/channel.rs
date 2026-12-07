//! Replica of one channel.

use std::collections::{BTreeMap, BTreeSet};

use airc_crypto::{KemSecretKey, PublicKey, Registry};
use airc_proto::{
    AclOp, AuthorLog, Body, Chain, ChannelId, ContractOp, EntryRef, Envelope, EpochKeys,
    HistoryAccess, IdemKey, KeyUpdate, LogWindow, MsgId, ParticipantKind, Principal, Role, Signed,
    Slot, SubOp, Summary, TransportKind, Verified, limits, verify_chain,
};

mod attachments;
mod checkpoint;
mod quorum;
mod retention;
mod social;

pub(crate) use checkpoint::{decode_row, row_key, version_3};
pub use retention::Retention;

use crate::acl::{AclEntry, AclGraph, Member, Op, is_cut};
use crate::contract::{ArbiterLog, Contract, Known, Move, resolve};
use crate::subchannel::{self, Subchannel};

/// KEM secret keys of the identities held by this node.
pub(crate) type Locals = BTreeMap<PublicKey, KemSecretKey>;

/// Envelopes held back until their ACL references arrive.
const MAX_PENDING: usize = 1024;

/// Why a replica refused an envelope.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
pub enum Reject {
    /// The author's log is proven forked at or before this position.
    #[error("author's log is forked")]
    Forked,
    /// `prev` disagrees with the neighbouring entry held for the author.
    #[error("entry does not chain to the author's log")]
    BrokenChain,
    /// The author is not a member under the ACL state the entry cites.
    #[error("author is not a member")]
    NotMember,
    /// The author's role does not permit the entry.
    #[error("author's role is insufficient")]
    Role,
    /// An `auth` reference names an entry that is not an ACL operation.
    #[error("auth references a non-ACL entry")]
    BadAuth,
    /// A delegation chain in the entry does not verify.
    #[error("delegation chain does not verify")]
    Chain,
    /// A key update is not wrapped to exactly the identities that must
    /// receive it.
    #[error("key update has the wrong recipients")]
    Keys,
    /// A sealed body names an entry that created no key epoch.
    #[error("sealed under an unknown epoch")]
    BadEpoch,
    /// The envelope predates this replica's retention boundary.
    #[error("entry precedes the retained epochs")]
    OutsideRetention,
    /// The body is not encrypted. Only ACL operations travel in the clear.
    #[error("body is not sealed")]
    Plaintext,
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
    /// Authors newly proven forked by this call.
    pub forked: Vec<PublicKey>,
}

pub(crate) struct Entry {
    pub signed: Option<Signed<Envelope>>,
    pub envelope: Envelope,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct Fork {
    pub seq: u64,
    pub first: Signed<Envelope>,
    pub second: Signed<Envelope>,
}

/// Entries one local identity can read, in the order they became readable.
#[derive(Default, serde::Serialize, serde::Deserialize)]
struct View {
    #[serde(skip)]
    social: BTreeMap<Option<MsgId>, social::Index>,
    order: Vec<MsgId>,
    seen: BTreeSet<MsgId>,
    /// The contract entries among them.
    contracts: Vec<MsgId>,
    quorum: Vec<MsgId>,
    announcements: Vec<MsgId>,
    tagged: BTreeMap<MsgId, Vec<MsgId>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum MailboxAccess {
    None,
    Active,
    Revoked,
}

pub(crate) struct Reader<'a> {
    pub identity: &'a PublicKey,
    pub owner: &'a PublicKey,
    pub agent: bool,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct Channel {
    id: ChannelId,
    /// Members of a direct channel.
    direct: Option<(PublicKey, PublicKey)>,
    /// Saved as one checkpoint row each, not with the replica state: the
    /// field encodes to nothing. See [`checkpoint::entries`].
    #[serde(with = "checkpoint::entries")]
    entries: BTreeMap<MsgId, Entry>,
    /// Entries added or changed since the last checkpoint was written.
    #[serde(skip)]
    unsaved: BTreeSet<MsgId>,
    /// Arrival order.
    order: Vec<MsgId>,
    slots: BTreeMap<(PublicKey, u64), MsgId>,
    forks: BTreeMap<PublicKey, Fork>,
    acl: AclGraph,
    #[serde(skip)]
    pending: Vec<(Verified, Signed<Envelope>, bool)>,
    /// Entries no held entry refers to.
    tips: BTreeSet<MsgId>,
    idem: BTreeMap<(PublicKey, IdemKey), MsgId>,
    /// Recipients of each key epoch, by the operation that created it.
    epochs: BTreeMap<MsgId, BTreeSet<PublicKey>>,
    /// Epoch keys held by each local identity.
    #[serde(skip)]
    keyring: BTreeMap<PublicKey, BTreeMap<MsgId, EpochKeys>>,
    /// Decrypted bodies.
    #[serde(skip)]
    opened: BTreeMap<MsgId, Body>,
    views: BTreeMap<PublicKey, View>,
    /// Resolved sub-channel metadata, invalidated when controls change.
    #[serde(skip)]
    subchannel_cache: BTreeMap<PublicKey, BTreeMap<MsgId, Subchannel>>,
    /// Local identities whose view must be rebuilt from every held entry.
    #[serde(skip)]
    dirty: BTreeSet<PublicKey>,
    /// Hop limit: the genesis value, or the default before it is held and
    /// in direct channels.
    max_hops: u8,
    /// Longest validity window of a sub-delegation admitted here: the
    /// genesis value, or the default before it is held.
    sub_lifetime_ms: u64,
    retention: Retention,
    #[serde(skip)]
    pruned: bool,
    /// Key requests no later delivery has answered, with their authors.
    requests: BTreeMap<MsgId, PublicKey>,
    /// Operations whose wrap for a local identity did not open.
    #[serde(skip)]
    failed: Vec<(PublicKey, MsgId)>,
    /// What each local identity chose for a thread, by the thread's first
    /// message: true to be addressed by every reply, false by none. The
    /// node's owner saves it; it is not part of a checkpoint.
    #[serde(skip)]
    watches: BTreeMap<PublicKey, BTreeMap<MsgId, bool>>,
}

fn is_acl(envelope: &Envelope) -> bool {
    matches!(envelope.body, Body::Acl(_))
}

impl Channel {
    pub fn group(id: ChannelId) -> Self {
        Self::new(id, None)
    }

    pub fn direct(id: ChannelId, a: PublicKey, b: PublicKey) -> Self {
        Self::new(id, Some((a, b)))
    }

    fn new(id: ChannelId, direct: Option<(PublicKey, PublicKey)>) -> Self {
        Self {
            id,
            direct,
            entries: BTreeMap::new(),
            unsaved: BTreeSet::new(),
            order: Vec::new(),
            slots: BTreeMap::new(),
            forks: BTreeMap::new(),
            acl: AclGraph::default(),
            pending: Vec::new(),
            tips: BTreeSet::new(),
            idem: BTreeMap::new(),
            epochs: BTreeMap::new(),
            keyring: BTreeMap::new(),
            opened: BTreeMap::new(),
            views: BTreeMap::new(),
            subchannel_cache: BTreeMap::new(),
            dirty: BTreeSet::new(),
            max_hops: limits::DEFAULT_MAX_HOPS,
            sub_lifetime_ms: limits::DEFAULT_SUB_LIFETIME_MS,
            retention: Retention {
                since_ms: None,
                epoch_ms: None,
            },
            pruned: false,
            requests: BTreeMap::new(),
            failed: Vec::new(),
            watches: BTreeMap::new(),
        }
    }

    /// Key requests no later delivery has answered, with their authors.
    pub fn open_requests(&self) -> Vec<(MsgId, PublicKey)> {
        self.requests
            .iter()
            .map(|(id, author)| (id.clone(), author.clone()))
            .collect()
    }

    /// Owner and asserted kind of the author of held entry `id`, under the
    /// membership the entry cites. An author without a recorded
    /// delegation, and any author in a direct channel, is its own owner.
    pub fn principal(&mut self, id: &MsgId) -> Option<(PublicKey, Option<ParticipantKind>)> {
        let envelope = &self.entries.get(id)?.envelope;
        let principal = self.principal_for(envelope.clone(), id);
        Some(principal)
    }

    fn principal_for(
        &mut self,
        envelope: Envelope,
        id: &MsgId,
    ) -> (PublicKey, Option<ParticipantKind>) {
        let Envelope { author, auth, .. } = envelope;
        if self.direct.is_some() {
            return (author, None);
        }
        // The genesis cites no membership: look up its author in the state it creates.
        let heads = if auth.is_empty() {
            vec![id.clone()]
        } else {
            auth
        };
        match self.acl.state_at(&heads).members.get(&author) {
            Some(member) => (member.owner.clone(), member.kind),
            None => (author, None),
        }
    }

    /// Whether this identity has an open key request.
    pub fn has_open_request(&self, identity: &PublicKey) -> bool {
        self.requests.values().any(|author| author == identity)
    }

    /// Whether a fork proof for `author` concerns this replica: the author
    /// is or was a member, or an entry of its log is held. Proofs for
    /// other keys cost nothing to make and are not kept.
    pub fn concerns(&mut self, author: &PublicKey) -> bool {
        if let Some((a, b)) = &self.direct {
            return author == a || author == b;
        }
        let current = self.acl.current();
        current.members.contains_key(author)
            || current.cutoffs.contains_key(author)
            || self
                .slots
                .range((author.clone(), 0)..=(author.clone(), u64::MAX))
                .next()
                .is_some()
    }

    /// Whether `identity` was a member and has been removed.
    pub fn removed(&mut self, identity: &PublicKey) -> bool {
        let current = self.acl.current();
        !current.members.contains_key(identity) && current.cutoffs.contains_key(identity)
    }

    /// Stops tracking a key request.
    pub fn close_request(&mut self, id: &MsgId) {
        self.requests.remove(id);
    }

    /// Operations whose wrap for a local identity did not open, found
    /// since the last call.
    pub fn take_failed(&mut self) -> Vec<(PublicKey, MsgId)> {
        std::mem::take(&mut self.failed)
    }

    /// The keys local identity `holder` holds that `member` is entitled
    /// to: every control key, and the content key of each epoch the member
    /// was a recipient of, or of every epoch with full history.
    pub fn entitled(&mut self, holder: &PublicKey, member: &PublicKey) -> Vec<(MsgId, EpochKeys)> {
        let current = self.acl.current();
        let member_state = current.members.get(member);
        self.held_keys(holder)
            .into_iter()
            .map(|(epoch, keys)| {
                let content = member_state.is_some_and(|record| {
                    record.history == HistoryAccess::Full
                        || self
                            .epochs
                            .get(&epoch)
                            .is_some_and(|recipients| record.reads_epoch(member, recipients))
                });
                let keys = if content { keys } else { keys.control_only() };
                (epoch, keys)
            })
            .collect()
    }

    /// The channel's hop limit.
    pub fn max_hops(&self) -> u8 {
        self.max_hops
    }

    /// Longest validity window of a sub-delegation admitted here.
    pub fn sub_lifetime_ms(&self) -> u64 {
        self.sub_lifetime_ms
    }

    /// Sub-identities one issuer may have as members at a time.
    pub fn max_subs(&mut self) -> u8 {
        self.acl.current().max_subs
    }

    /// Hops of entry `id` as local identity `reader` can establish them:
    /// the author's claim, raised to what the chain of answered entries
    /// implies where their authors are known to be agents.
    ///
    /// In a direct channel no kind is known and the claims alone count.
    pub fn hops(&mut self, reader: &PublicKey, id: &MsgId, registry: &Registry) -> u8 {
        // Walk towards the start of the chain, no further than can matter.
        let mut chain: Vec<(u8, bool)> = Vec::new();
        let mut next = Some(id.clone());
        while let Some(current) = next.take() {
            let Some(entry) = self.entries.get(&current) else {
                break;
            };
            // The kind is the one recorded when the entry was written, so
            // that an agent removed since then still counts.
            let (author, auth, claim) = (
                entry.envelope.author.clone(),
                entry.envelope.auth.clone(),
                entry.envelope.hops,
            );
            let agent = self
                .acl
                .state_at(&auth)
                .members
                .get(&author)
                .is_some_and(|member| member.kind == Some(ParticipantKind::Agent));
            chain.push((claim, agent));
            if !agent || chain.len() > usize::from(self.max_hops) + 1 {
                break;
            }
            next = self
                .body_for(reader, &current, registry)
                .and_then(|body| body.refers_to().cloned());
        }
        chain.iter().rev().fold(0u8, |answered, (claim, agent)| {
            let implied = if *agent {
                answered.saturating_add(1)
            } else {
                0
            };
            implied.max(*claim)
        })
    }

    pub fn entry(&self, id: &MsgId) -> Option<&Entry> {
        self.entries.get(id)
    }

    pub fn len(&self) -> usize {
        self.order.len()
    }

    pub fn fork(&self, author: &PublicKey) -> Option<&Fork> {
        self.forks.get(author)
    }

    pub fn forks(&self) -> impl Iterator<Item = (&PublicKey, &Fork)> {
        self.forks.iter()
    }

    /// Entry an author already wrote under a retry key.
    pub fn by_idem(&self, author: &PublicKey, key: &IdemKey) -> Option<&MsgId> {
        self.idem.get(&(author.clone(), *key))
    }

    /// Last held log position of `author`.
    pub fn last_seq(&self, author: &PublicKey) -> Option<(u64, &MsgId)> {
        self.slots
            .range((author.clone(), 0)..=(author.clone(), u64::MAX))
            .next_back()
            .map(|((_, seq), id)| (*seq, id))
    }

    /// The KEM key recorded for a current member of this group channel,
    /// if the member has confirmed it: it wrote the entry that admitted it,
    /// as a creator does, or a valid entry under that admission.
    pub fn confirmed_kem(&mut self, who: &PublicKey) -> Option<airc_crypto::KemPublicKey> {
        if self.direct.is_some() {
            return None;
        }
        let member = self.acl.current().members.get(who)?.clone();
        let confirms = |held: &Member| {
            held.admitted_by == member.admitted_by && held.kem_key == member.kem_key
        };
        if self
            .entries
            .get(&member.admitted_by)
            .is_some_and(|entry| entry.envelope.author == *who)
        {
            return Some(member.kem_key);
        }
        let own: Vec<MsgId> = self
            .slots
            .range((who.clone(), 0)..=(who.clone(), u64::MAX))
            .rev()
            .map(|(_, id)| id.clone())
            .collect();
        for id in own {
            if !self.is_valid(&id) {
                continue;
            }
            let auth = self.entries[&id].envelope.auth.clone();
            if self
                .acl
                .state_at(&auth)
                .members
                .get(who)
                .is_some_and(confirms)
            {
                return Some(member.kem_key);
            }
        }
        None
    }

    pub fn acl_heads(&self) -> Vec<MsgId> {
        self.acl.heads()
    }

    /// Up to [`limits::MAX_PARENTS`] tips, ascending, excluding `skip`.
    pub fn parents(&self, skip: &[MsgId]) -> Vec<MsgId> {
        self.tips
            .iter()
            .filter(|id| !skip.contains(id))
            .take(limits::MAX_PARENTS)
            .cloned()
            .collect()
    }

    /// Current members of a group channel.
    pub fn members(&mut self) -> BTreeMap<PublicKey, Member> {
        self.acl.current().members.clone()
    }

    /// Offers an envelope, retries held ones, and updates what each local
    /// identity can read.
    pub fn ingest(
        &mut self,
        verified: Verified,
        signed: Signed<Envelope>,
        registry: &Registry,
        locals: &Locals,
        imported: bool,
    ) -> Ingested {
        let mut result = Ingested {
            outcome: Outcome::Duplicate,
            accepted: Vec::new(),
            forked: Vec::new(),
        };
        result.outcome = self.offer(
            &verified,
            &signed,
            registry,
            locals,
            imported,
            &mut result.forked,
        );
        match result.outcome {
            Outcome::Accepted => {
                self.refresh(locals, &verified.id, registry);
                result.accepted.push(verified.id);
            }
            Outcome::Pending => {
                if self.pending.len() == MAX_PENDING {
                    self.pending.remove(0);
                }
                self.pending.push((verified, signed, imported));
            }
            _ => {}
        }
        // Each accepted entry can release held ones.
        let mut progress = result.outcome == Outcome::Accepted;
        while progress && !self.pending.is_empty() {
            progress = false;
            for (verified, signed, imported) in std::mem::take(&mut self.pending) {
                match self.offer(
                    &verified,
                    &signed,
                    registry,
                    locals,
                    imported,
                    &mut result.forked,
                ) {
                    Outcome::Accepted => {
                        progress = true;
                        self.refresh(locals, &verified.id, registry);
                        result.accepted.push(verified.id);
                    }
                    Outcome::Pending => self.pending.push((verified, signed, imported)),
                    _ => {}
                }
            }
        }
        result
    }

    #[allow(clippy::too_many_arguments)]
    fn offer(
        &mut self,
        verified: &Verified,
        signed: &Signed<Envelope>,
        registry: &Registry,
        locals: &Locals,
        imported: bool,
        forked: &mut Vec<PublicKey>,
    ) -> Outcome {
        let (id, envelope) = (&verified.id, &verified.envelope);
        if imported && !self.retains_at(envelope, self.retention.epoch_ms) {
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

        // Only ACL operations travel in the clear.
        let op = match &envelope.body {
            Body::Acl(op) => Some(op),
            Body::KeyRequest { .. } if self.direct.is_none() => None,
            Body::Sealed(sealed) => {
                if !self.epochs.contains_key(&sealed.epoch) {
                    return if self.entries.contains_key(&sealed.epoch) {
                        Outcome::Rejected(Reject::BadEpoch)
                    } else {
                        Outcome::Pending
                    };
                }
                None
            }
            _ => return Outcome::Rejected(Reject::Plaintext),
        };

        let mut acl_entry = None;
        if self.direct.is_none() {
            if !matches!(op, Some(AclOp::Create(..))) {
                if !self.acl.has_genesis() {
                    return Outcome::Pending;
                }
                for reference in &envelope.auth {
                    if !self.acl.contains(reference) {
                        return if self.entries.contains_key(reference) {
                            Outcome::Rejected(Reject::BadAuth)
                        } else {
                            Outcome::Pending
                        };
                    }
                }
            }
            if let Some(op) = op {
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
        if let Some(entry) = acl_entry {
            self.acl.insert(id.clone(), entry);
            self.subchannel_cache.clear();
        }
        if let Some(keys) = op.and_then(AclOp::keys) {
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
            },
        );
        self.unsaved.insert(id.clone());
        if op.is_some() && self.retention.since_ms.is_some() {
            self.refresh_retention();
        }
        Outcome::Accepted
    }

    fn links_held(&self, id: &MsgId, envelope: &Envelope) -> bool {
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
    /// Only the presence of a wrap can be checked here. Whether it decrypts
    /// is known to its recipient alone.
    fn check_keys(
        &mut self,
        envelope: &Envelope,
        op: &AclOp,
        replacement: Option<&PublicKey>,
    ) -> Result<(), Reject> {
        let Some(keys) = op.keys() else {
            return Ok(());
        };
        let got: BTreeSet<&PublicKey> = keys.recipients().collect();
        if let Some((a, b)) = &self.direct {
            return if got == BTreeSet::from([a, b]) {
                Ok(())
            } else {
                Err(Reject::Keys)
            };
        }
        let state = self.acl.state_at(&envelope.auth);
        if let Some(replacement) = replacement {
            if state.members.contains_key(replacement) {
                return Err(Reject::Keys);
            }
            if !keys.fresh {
                return Ok(());
            }
            let mut expected: BTreeSet<_> = state
                .members
                .keys()
                .filter(|identity| *identity != &envelope.author)
                .collect();
            expected.insert(replacement);
            return if keys.recipients().eq(expected) {
                Ok(())
            } else {
                Err(Reject::Keys)
            };
        }
        let mut expected: BTreeSet<&PublicKey> = state.members.keys().collect();
        let exact = match op {
            // Checked without state: the creator and every observer.
            AclOp::Create(..) | AclOp::Leave | AclOp::Mailbox { .. } => return Ok(()),
            AclOp::Grant(grant) if expected.contains(&grant.subject) => {
                // An existing member receives earlier keys only.
                expected = BTreeSet::from([&grant.subject]);
                false
            }
            AclOp::Grant(grant) => {
                expected.insert(&grant.subject);
                true
            }
            AclOp::Revoke { subject, .. } => {
                if !state.members.get(subject).is_some_and(|m| m.permanent) {
                    expected.remove(subject);
                    // Its sub-identities are removed with it.
                    expected.retain(|identity| {
                        state.members[*identity].issuer.as_ref() != Some(subject)
                    });
                }
                true
            }
            AclOp::Rekey(keys) => keys.fresh,
            AclOp::Rotate { .. } => unreachable!("rotation checked separately"),
        };
        let ok = if exact {
            keys.fresh && got == expected
        } else {
            !keys.fresh && got.is_subset(&expected)
        };
        if ok { Ok(()) } else { Err(Reject::Keys) }
    }

    /// Records the epoch a key update creates and unwraps what it delivers
    /// to local identities.
    fn absorb(
        &mut self,
        id: &MsgId,
        envelope: &Envelope,
        keys: &KeyUpdate,
        locals: &Locals,
        registry: &Registry,
    ) {
        if keys.fresh {
            self.epochs
                .insert(id.clone(), keys.recipients().cloned().collect());
        }
        let slot = Slot {
            channel: &self.id,
            author: &envelope.author,
            seq: envelope.seq,
        };
        for wrap in &keys.wraps {
            let Some(secret) = locals.get(&wrap.recipient) else {
                continue;
            };
            let Ok(bundle) = wrap.open(slot, secret, registry) else {
                self.failed.push((wrap.recipient.clone(), id.clone()));
                continue;
            };
            let ring = self.keyring.entry(wrap.recipient.clone()).or_default();
            let fresh = bundle.fresh.filter(|_| keys.fresh).map(|k| (id.clone(), k));
            for (epoch, delivered) in fresh.into_iter().chain(bundle.earlier) {
                if !self.epochs.contains_key(&epoch) {
                    continue;
                }
                match ring.get_mut(&epoch) {
                    None => {
                        ring.insert(epoch, delivered);
                    }
                    // Keys already held are never replaced, only completed.
                    Some(held) => {
                        if held.content.is_none() && held.control == delivered.control {
                            held.content = delivered.content;
                        }
                    }
                }
            }
        }
    }

    /// Extends reader views at the same per-entry boundary used by journal replay.
    fn refresh(&mut self, locals: &Locals, accepted: &MsgId, registry: &Registry) {
        for local in locals.keys() {
            let candidates = if self.dirty.remove(local) {
                self.order.clone()
            } else {
                vec![accepted.clone()]
            };
            for id in candidates {
                if self.views.get(local).is_some_and(|v| v.seen.contains(&id)) {
                    continue;
                }
                if let Some(body) = self.body_for(local, &id, registry) {
                    let view = self.views.entry(local.clone()).or_default();
                    view.seen.insert(id.clone());
                    match body {
                        Body::BlobChunk(_) => continue,
                        Body::Contract(_) => view.contracts.push(id.clone()),
                        Body::Quorum(_) => view.quorum.push(id.clone()),
                        Body::Subchannel(_) => {
                            view.announcements.push(id.clone());
                            self.subchannel_cache.remove(local);
                        }
                        _ => {}
                    }
                    if let Some(sub) = &self.entries[&id].envelope.sub {
                        view.tagged.entry(sub.clone()).or_default().push(id);
                    } else {
                        view.order.push(id);
                    }
                }
            }
        }
    }

    /// Body of an entry as readable by local identity `reader`: an ACL
    /// operation if the reader takes part in the channel, a sealed body if
    /// the reader holds its key and it decrypts to a valid body.
    fn body_for(&mut self, reader: &PublicKey, id: &MsgId, registry: &Registry) -> Option<Body> {
        let entry = self.entries.get(id)?;
        entry.signed.as_ref()?;
        let envelope = &entry.envelope;
        let Body::Sealed(sealed) = &envelope.body else {
            let takes_part = match &self.direct {
                Some((a, b)) => reader == a || reader == b,
                None => {
                    let current = self.acl.current();
                    current.members.contains_key(reader) || current.cutoffs.contains_key(reader)
                }
            };
            return takes_part.then(|| self.entries[id].envelope.body.clone());
        };
        let keys = self.keyring.get(reader)?.get(&sealed.epoch)?;
        keys.key(sealed.chain)?;
        if let Some(body) = self.opened.get(id) {
            return Some(body.clone());
        }
        let slot = Slot {
            channel: &self.id,
            author: &envelope.author,
            seq: envelope.seq,
        };
        let body = sealed.open(slot, keys, registry).ok()?;
        if !self.valid_decrypted(envelope, &body, registry) {
            return None;
        }
        if !matches!(body, Body::BlobChunk(_)) {
            self.opened.insert(id.clone(), body.clone());
        }
        Some(body)
    }

    fn valid_decrypted(&self, envelope: &Envelope, body: &Body, registry: &Registry) -> bool {
        if envelope.opened(body).is_err() {
            return false;
        }
        match body {
            Body::Card(card) => verify_chain(
                &card.chain,
                &envelope.author,
                Some(&self.id),
                envelope.timestamp_ms,
                registry,
            )
            .is_ok_and(|owner| owner.kind.is_none_or(|kind| kind == card.kind)),
            Body::SubMention { source, .. } => envelope.prev.as_ref() == Some(source),
            _ => true,
        }
    }

    fn visible_hops(
        &mut self,
        reader: &Reader<'_>,
        envelope: &Envelope,
        body: &Body,
        kind: Option<ParticipantKind>,
        registry: &Registry,
    ) -> Option<u8> {
        let hops = match body {
            Body::Subchannel(_) => {
                if self
                    .acl
                    .state_at(&envelope.auth)
                    .members
                    .get(&envelope.author)
                    .is_none_or(|member| member.role != Role::Admin)
                {
                    return None;
                }
                envelope
                    .hops
                    .max(u8::from(kind == Some(ParticipantKind::Agent)))
            }
            Body::SubMention { sub, source, .. } => {
                let Body::Sealed(sealed) = &envelope.body else {
                    return None;
                };
                let has_content = self
                    .keyring
                    .get(reader.identity)
                    .and_then(|keys| keys.get(&sealed.epoch))
                    .is_some_and(|keys| keys.content.is_some());
                if !has_content
                    || !envelope.addresses(body, reader.identity, reader.owner)
                    || self
                        .entries
                        .get(source)
                        .is_some_and(|entry| entry.envelope.sub.as_ref() != Some(sub))
                    || self
                        .acl
                        .state_at(&envelope.auth)
                        .members
                        .get(&envelope.author)
                        .is_none_or(|member| member.role < Role::Writer)
                {
                    return None;
                }
                envelope
                    .hops
                    .max(self.hops(reader.identity, source, registry))
            }
            _ if kind == Some(ParticipantKind::Agent) => {
                let answered = body
                    .refers_to()
                    .map_or(0, |id| self.hops(reader.identity, id, registry));
                envelope.hops.max(answered.saturating_add(1))
            }
            _ => envelope.hops,
        };
        (!reader.agent || hops <= self.max_hops).then_some(hops)
    }

    /// Administratively announced sub-channels visible to this reader.
    pub fn subchannels(
        &mut self,
        reader: &PublicKey,
        registry: &Registry,
    ) -> &BTreeMap<MsgId, Subchannel> {
        if !self.subchannel_cache.contains_key(reader) {
            let resolved = self.resolve_subchannels(reader, registry);
            self.subchannel_cache.insert(reader.clone(), resolved);
        }
        &self.subchannel_cache[reader]
    }

    fn resolve_subchannels(
        &mut self,
        reader: &PublicKey,
        registry: &Registry,
    ) -> BTreeMap<MsgId, Subchannel> {
        let ids = self
            .views
            .get(reader)
            .map(|view| view.announcements.clone())
            .unwrap_or_default();
        let ops: Vec<(MsgId, SubOp)> = ids
            .into_iter()
            .filter_map(|id| {
                if !self.is_valid(&id) || self.author_role(&id)? != Role::Admin {
                    return None;
                }
                match self.body_for(reader, &id, registry)? {
                    Body::Subchannel(op) => Some((id, op)),
                    _ => None,
                }
            })
            .collect();
        subchannel::resolve(&ops)
    }

    fn author_role(&mut self, id: &MsgId) -> Option<Role> {
        let envelope = &self.entries.get(id)?.envelope;
        if self.direct.is_some() {
            return Some(Role::Writer);
        }
        self.acl
            .state_at(&envelope.auth)
            .members
            .get(&envelope.author)
            .map(|member| member.role)
    }

    /// The contract entry `id` as `reader` reads it, if it is valid.
    fn contract_move(
        &mut self,
        reader: &PublicKey,
        id: &MsgId,
        registry: &Registry,
    ) -> Option<Move> {
        if !self.is_valid(id) {
            return None;
        }
        let Body::Contract(op) = self.body_for(reader, id, registry)? else {
            return None;
        };
        let role = self.author_role(id)?;
        let envelope = &self.entries.get(id)?.envelope;
        if matches!(op, ContractOp::Request { .. }) && role < Role::Writer {
            return None;
        }
        Some(Move {
            id: id.clone(),
            author: envelope.author.clone(),
            seq: envelope.seq,
            timestamp_ms: envelope.timestamp_ms,
            admin: role == Role::Admin,
            op,
        })
    }

    /// An authenticated position for a held dependency.
    pub fn entry_ref(&self, id: &MsgId) -> Option<EntryRef> {
        let entry = self.entries.get(id)?;
        Some(EntryRef {
            id: id.clone(),
            author: entry.envelope.author.clone(),
            seq: entry.envelope.seq,
        })
    }

    /// Whether the dependency is available or can be ruled out by a fork.
    fn dependency_known(&self, reader: &PublicKey, entry: &EntryRef) -> Known {
        if self
            .forks
            .get(&entry.author)
            .is_some_and(|fork| entry.seq >= fork.seq)
        {
            Known::Settled
        } else {
            self.known(reader, &entry.id)
        }
    }

    /// Whether `reader` holds entry `id` and, if it is sealed, its key.
    fn known(&self, reader: &PublicKey, id: &MsgId) -> Known {
        let readable = self
            .entries
            .get(id)
            .is_some_and(|entry| match &entry.envelope.body {
                Body::Sealed(sealed) => self
                    .keyring
                    .get(reader)
                    .and_then(|ring| ring.get(&sealed.epoch))
                    .is_some_and(|keys| keys.key(sealed.chain).is_some()),
                _ => true,
            });
        if readable { Known::Settled } else { Known::Not }
    }

    /// The readable prefix of the arbiter's encrypted control log, and
    /// whether it reaches the latest known entry before any fork.
    fn arbiter_log(
        &mut self,
        reader: &PublicKey,
        arbiter: &PublicKey,
        registry: &Registry,
    ) -> ArbiterLog {
        let fork = self.forks.get(arbiter).map(|fork| fork.seq);
        let mut control_ids = Vec::new();
        let mut previous = None;
        let mut complete = true;
        for (_, id) in self
            .slots
            .range((arbiter.clone(), 0)..=(arbiter.clone(), u64::MAX))
            .take_while(|((_, seq), _)| fork.is_none_or(|fork| *seq < fork))
        {
            let envelope = &self.entries[id].envelope;
            if envelope.control_prev.as_ref() != previous {
                complete = false;
                break;
            }
            if envelope.is_sealed_control() {
                control_ids.push(id.clone());
                previous = Some(id);
            }
        }
        let mut moves = Vec::new();
        for id in &control_ids {
            if self.known(reader, id) == Known::Not {
                return (moves, false);
            }
            moves.extend(self.contract_move(reader, id, registry));
        }
        (moves, complete)
    }

    /// Readable contract entries and their local order of receipt.
    pub fn contract_positions(&self, reader: &PublicKey) -> BTreeMap<MsgId, usize> {
        self.views
            .get(reader)
            .into_iter()
            .flat_map(|view| view.contracts.iter())
            .enumerate()
            .map(|(position, id)| (id.clone(), position))
            .collect()
    }

    /// Derived state of every contract `reader` can read, by declaration ID.
    pub fn contracts(&mut self, reader: &PublicKey, registry: &Registry) -> Vec<Contract> {
        let ids = self
            .views
            .get(reader)
            .map(|view| view.contracts.clone())
            .unwrap_or_default();
        let moves: Vec<Move> = ids
            .iter()
            .filter_map(|id| self.contract_move(reader, id, registry))
            .collect();
        let current = self.members();
        let mut logs: BTreeMap<PublicKey, ArbiterLog> = BTreeMap::new();
        let mut out = Vec::new();
        for declared in &moves {
            let ContractOp::Declare(declaration) = &declared.op else {
                continue;
            };
            // The arbiter is a member under the membership the
            // declaration cites.
            let auth = self.entries[&declared.id].envelope.auth.clone();
            let named = match &self.direct {
                Some((a, b)) => declaration.arbiter == *a || declaration.arbiter == *b,
                None => self.members_at(&auth).contains_key(&declaration.arbiter),
            };
            if !named {
                continue;
            }
            let arbiter = &declaration.arbiter;
            if !logs.contains_key(arbiter) {
                let log = self.arbiter_log(reader, arbiter, registry);
                logs.insert(arbiter.clone(), log);
            }
            let present = match &self.direct {
                Some(_) => true,
                None => current.contains_key(arbiter),
            };
            let Some((owner, kind)) = self.principal(&declared.id) else {
                continue;
            };
            out.push(resolve(
                declared,
                Principal {
                    owner,
                    kind,
                    sub: None,
                },
                declaration,
                &moves,
                &logs[arbiter],
                &|entry| self.dependency_known(reader, entry),
                present,
            ));
        }
        out.sort_unstable_by(|left, right| left.id.cmp(&right.id));
        out
    }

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
        let needed = match &envelope.body {
            Body::Acl(AclOp::Create(..)) => return Ok(()),
            // Any member admits and removes its own sub-identities. The
            // remaining conditions are judged by membership resolution.
            Body::Acl(AclOp::Grant(_)) if sub_issuer == Some(&envelope.author) => Role::Reader,
            Body::Acl(AclOp::Revoke { subject, .. })
                if state.members.get(subject).is_some_and(|m| {
                    m.issuer.is_some()
                        && (m.issuer.as_ref() == Some(&envelope.author)
                            || m.owner == envelope.author)
                }) =>
            {
                Role::Reader
            }
            Body::Acl(
                AclOp::Grant(_) | AclOp::Revoke { .. } | AclOp::Rekey(_) | AclOp::Mailbox { .. },
            ) => Role::Admin,
            body if body.is_control() => Role::Reader,
            _ => Role::Writer,
        };
        match state.members.get(&envelope.author) {
            None => Err(Reject::NotMember),
            Some(member) if member.role < needed => Err(Reject::Role),
            Some(_) => Ok(()),
        }
    }

    /// Whether a held entry currently counts. Validity can be withdrawn by a
    /// later revoke or fork proof.
    pub fn is_valid(&mut self, id: &MsgId) -> bool {
        let Some(entry) = self.entries.get(id) else {
            return false;
        };
        let envelope = entry.envelope.clone();
        self.valid_envelope(id, &envelope)
    }

    fn valid_envelope(&mut self, id: &MsgId, envelope: &Envelope) -> bool {
        if self
            .forks
            .get(&envelope.author)
            .is_some_and(|f| envelope.seq >= f.seq)
        {
            return false;
        }
        if let Some((a, b)) = &self.direct {
            return envelope.author == *a || envelope.author == *b;
        }
        let current = self.acl.current();
        if is_acl(envelope) {
            return current.valid.contains(id);
        }
        // The membership the entry relies on must itself still stand.
        let cited = self.acl.state_at(&envelope.auth);
        let Some(member) = cited.members.get(&envelope.author) else {
            return false;
        };
        let needed = if envelope.body.is_control() {
            Role::Reader
        } else {
            Role::Writer
        };
        if member.role < needed
            || !current.valid.contains(&member.admitted_by)
            || !current.valid.contains(&member.role_by)
        {
            return false;
        }
        !is_cut(current.cutoffs.get(&envelope.author), envelope.seq, |r| {
            self.acl.covers(&envelope.auth, r)
        })
    }

    /// Validates and reads an explicitly requested entry without inserting it.
    pub fn history(
        &mut self,
        reader: Reader<'_>,
        fetched: Verified,
        registry: &Registry,
    ) -> Option<crate::Item> {
        let Verified { id, envelope } = fetched;
        if envelope.auth.iter().any(|id| !self.acl.contains(id)) {
            return None;
        }
        if self
            .slots
            .get(&(envelope.author.clone(), envelope.seq))
            .is_some_and(|held| held != &id)
            || !self.links_held(&id, &envelope)
            || !self.valid_envelope(&id, &envelope)
        {
            return None;
        }
        let body = match &envelope.body {
            Body::Sealed(sealed) => {
                let keys = self.keyring.get(reader.identity)?.get(&sealed.epoch)?;
                let slot = Slot {
                    channel: &self.id,
                    author: &envelope.author,
                    seq: envelope.seq,
                };
                sealed.open(slot, keys, registry).ok()?
            }
            _ => self.body_for(reader.identity, &id, registry)?,
        };
        if !self.valid_decrypted(&envelope, &body, registry) {
            return None;
        }
        let (owner, kind) = self.principal_for(envelope.clone(), &id);
        let hops = self.visible_hops(&reader, &envelope, &body, kind, registry)?;
        Some(crate::Item {
            position: 0,
            id,
            addressed: envelope.addresses(&body, reader.identity, reader.owner),
            envelope,
            body,
            owner,
            kind,
            hops,
        })
    }

    /// IDs of every valid entry.
    pub fn valid_ids(&mut self) -> BTreeSet<MsgId> {
        let ids: Vec<MsgId> = self.order.clone();
        ids.into_iter().filter(|id| self.is_valid(id)).collect()
    }

    /// Whether this transport endpoint is authorized to store the channel.
    pub fn allows_mailbox(&mut self, transport: TransportKind, endpoint: &[u8]) -> bool {
        self.mailbox_access(transport, endpoint) == MailboxAccess::Active
    }

    /// Former mailbox endpoints can still obtain the ACL, including revocations.
    pub fn mailbox_access(&mut self, transport: TransportKind, endpoint: &[u8]) -> MailboxAccess {
        let state = self.acl.current();
        if state
            .mailboxes
            .get(&transport)
            .is_some_and(|allowed| allowed.contains(endpoint))
        {
            MailboxAccess::Active
        } else if state
            .known_mailboxes
            .get(&transport)
            .is_some_and(|known| known.contains(endpoint))
        {
            MailboxAccess::Revoked
        } else {
            MailboxAccess::None
        }
    }

    /// Whether any of `identities` is a member.
    pub fn shared_with(&mut self, identities: &BTreeSet<PublicKey>) -> bool {
        match &self.direct {
            Some((a, b)) => identities.contains(a) || identities.contains(b),
            None => {
                let current = self.acl.current();
                identities.iter().any(|i| current.members.contains_key(i))
            }
        }
    }

    /// Whether the replica has no genesis yet.
    pub fn awaiting_genesis(&self) -> bool {
        self.direct.is_none() && !self.acl.has_genesis()
    }

    /// Whether `identity` is sent the entry: whether it holds, or is being
    /// given, the key that opens it.
    ///
    /// This avoids transferring ciphertext a peer cannot open. It is not
    /// access control; the keys are.
    pub fn sent_to(&mut self, identity: &PublicKey, id: &MsgId) -> bool {
        if let Some((a, b)) = &self.direct {
            return identity == a || identity == b;
        }
        let current = self.acl.current();
        let Some(entry) = self.entries.get(id) else {
            return false;
        };
        let Some(member) = current.members.get(identity) else {
            // A removed identity still receives ACL operations, so that it
            // learns of its removal.
            return is_acl(&entry.envelope) && current.cutoffs.contains_key(identity);
        };
        match &entry.envelope.body {
            Body::Sealed(sealed) if sealed.chain == Chain::Content => {
                member.history == HistoryAccess::Full
                    || self
                        .epochs
                        .get(&sealed.epoch)
                        .is_some_and(|recipients| member.reads_epoch(identity, recipients))
            }
            _ => true,
        }
    }

    /// Membership as of the ACL operations `auth`.
    pub fn members_at(&mut self, auth: &[MsgId]) -> BTreeMap<PublicKey, Member> {
        self.acl.state_at(auth).members.clone()
    }

    pub(crate) fn can_rotate_at(
        &mut self,
        auth: &[MsgId],
        former: &PublicKey,
        successor: &PublicKey,
        principal: &Principal,
    ) -> bool {
        self.acl
            .state_at(auth)
            .can_rotate_to(former, successor, &principal.owner, principal.kind)
    }

    pub(crate) fn rotation_key_is_fresh(&mut self, auth: &[MsgId], key: &PublicKey) -> bool {
        let state = self.acl.state_at(auth);
        !state.members.contains_key(key) && !state.cutoffs.contains_key(key)
    }

    /// Epochs a member may seal under: wrapped to exactly the current
    /// members, and created after every change of membership.
    ///
    /// The second condition matters because earlier keys are handed to new
    /// members with full history. An epoch older than some admission or
    /// removal may be held by an identity that has since been removed, even
    /// where its recipients equal today's members.
    fn usable_epochs(&mut self) -> Vec<MsgId> {
        match &self.direct {
            Some((a, b)) => {
                let pair = BTreeSet::from([a.clone(), b.clone()]);
                self.epochs
                    .iter()
                    .filter(|(_, recipients)| **recipients == pair)
                    .map(|(id, _)| id.clone())
                    .collect()
            }
            None => {
                let current = self.acl.current();
                self.epochs
                    .iter()
                    .filter(|(id, recipients)| {
                        current.valid.contains(*id)
                            && recipients.iter().eq(current.members.keys())
                            && current
                                .changes
                                .iter()
                                .all(|change| self.acl.covers(std::slice::from_ref(*id), change))
                    })
                    .map(|(id, _)| id.clone())
                    .collect()
            }
        }
    }

    /// Whether some epoch matches the current membership.
    pub fn has_usable_epoch(&mut self) -> bool {
        !self.usable_epochs().is_empty()
    }

    /// A usable epoch whose `chain` key local identity `me` holds.
    pub fn epoch_for(&mut self, me: &PublicKey, chain: Chain) -> Option<(MsgId, EpochKeys)> {
        let ring = self.keyring.get(me)?.clone();
        self.usable_epochs().into_iter().rev().find_map(|id| {
            let keys = ring.get(&id)?;
            keys.key(chain)?;
            Some((id, keys.clone()))
        })
    }

    /// Every epoch key local identity `me` holds.
    pub fn held_keys(&self, me: &PublicKey) -> Vec<(MsgId, EpochKeys)> {
        self.keyring
            .get(me)
            .map(|ring| {
                ring.iter()
                    .map(|(id, keys)| (id.clone(), keys.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Unwraps keys addressed to local identities using the ACL records in a checkpoint.
    pub fn restore_keys(&mut self, locals: &Locals, registry: &Registry) {
        let deliveries: Vec<_> = self
            .order
            .iter()
            .filter_map(|id| {
                let entry = self.entries.get(id)?;
                match &entry.envelope.body {
                    Body::Acl(op) if op.keys().is_some() => {
                        Some((id.clone(), entry.envelope.clone()))
                    }
                    _ => None,
                }
            })
            .collect();
        for (id, envelope) in deliveries {
            if let Body::Acl(op) = &envelope.body
                && let Some(keys) = op.keys()
            {
                self.absorb(&id, &envelope, keys, locals, registry);
            }
        }
    }

    /// Log positions held, excluding positions at or after a fork.
    pub fn summary(&self) -> Summary {
        let mut have: Vec<AuthorLog> = Vec::new();
        for ((author, seq), id) in &self.slots {
            if self.entries[id].signed.is_none()
                || self.forks.get(author).is_some_and(|f| *seq >= f.seq)
            {
                continue;
            }
            match have.last_mut() {
                Some(log) if log.author == *author => {
                    match log.ranges.last_mut() {
                        Some((_, end)) if *end + 1 == *seq => *end = *seq,
                        _ => log.ranges.push((*seq, *seq)),
                    }
                    log.head = id.clone();
                }
                _ => have.push(AuthorLog {
                    author: author.clone(),
                    ranges: vec![(*seq, *seq)],
                    head: id.clone(),
                }),
            }
        }
        Summary {
            channel: self.id.clone(),
            have,
            forks: self
                .forks
                .iter()
                .map(|(author, fork)| (author.clone(), fork.seq))
                .collect(),
            retain_since_ms: self.retention.since_ms,
            retain_from_ms: self.retention.epoch_ms,
            subscribed: BTreeSet::new(),
            window: LogWindow::default(),
            main: true,
        }
    }

    /// Partitions the known log into bounded sets of truthful held ranges.
    pub fn summary_windows(&self, page_ranges: usize) -> Vec<Summary> {
        let mut whole = self.summary();
        let advertised_forks = std::mem::take(&mut whole.forks)
            .into_iter()
            .take(64)
            .collect();
        let mut windows = Vec::new();
        let mut have = Vec::new();
        let mut start = None;
        let mut last = None;
        let mut room = page_ranges;
        for author in whole.have {
            let mut ranges = author.ranges.as_slice();
            while !ranges.is_empty() {
                if room == 0 {
                    windows.push(Summary {
                        window: LogWindow {
                            after: start,
                            through: last.clone(),
                        },
                        have: std::mem::take(&mut have),
                        ..self.empty_summary()
                    });
                    start = last;
                    room = page_ranges;
                }
                let split = room.min(ranges.len());
                let (page, remaining) = ranges.split_at(split);
                let end = page.last().expect("nonempty page").1;
                let head = self.slots[&(author.author.clone(), end)].clone();
                have.push(AuthorLog {
                    author: author.author.clone(),
                    ranges: page.to_vec(),
                    head,
                });
                last = Some((author.author.clone(), end));
                room -= split;
                ranges = remaining;
            }
        }
        windows.push(Summary {
            window: LogWindow {
                after: start,
                through: None,
            },
            have,
            ..self.empty_summary()
        });
        for page in &mut windows {
            page.retain_since_ms = self.retention.since_ms;
            page.retain_from_ms = self.retention.epoch_ms;
        }
        windows[0].forks = advertised_forks;
        windows
    }

    /// Summary of a peer that holds nothing.
    pub fn empty_summary(&self) -> Summary {
        Summary {
            channel: self.id.clone(),
            have: Vec::new(),
            forks: BTreeMap::new(),
            retain_since_ms: None,
            retain_from_ms: None,
            subscribed: BTreeSet::new(),
            window: LogWindow::default(),
            main: true,
        }
    }

    pub fn is_direct(&self) -> bool {
        self.direct.is_some()
    }

    /// The other member of a direct channel that `me` is a member of.
    pub fn direct_peer(&self, me: &PublicKey) -> Option<&PublicKey> {
        match &self.direct {
            Some((a, b)) if a == me => Some(b),
            Some((a, b)) if b == me => Some(a),
            _ => None,
        }
    }

    /// Whether the identity belongs to this channel.
    pub fn has_member(&mut self, identity: &PublicKey) -> bool {
        match &self.direct {
            Some((a, b)) => identity == a || identity == b,
            None => self.members().contains_key(identity),
        }
    }

    /// Whether the identity may post content to this channel.
    pub fn may_write(&mut self, identity: &PublicKey) -> bool {
        if self.is_direct() {
            return self.has_member(identity);
        }
        self.members()
            .get(identity)
            .is_some_and(|m| m.role >= Role::Writer)
    }

    /// Held entries that `theirs` lacks and that one of `readers` may be
    /// given, in arrival order.
    ///
    /// Where the peer's head for an author differs from the entry held at
    /// that position, the author's whole held log is included, so that the
    /// peer finds the lowest position at which the logs diverge.
    pub fn missing_for(
        &mut self,
        theirs: &Summary,
        readers: &BTreeSet<PublicKey>,
        mailbox: MailboxAccess,
    ) -> Vec<Signed<Envelope>> {
        let floor = self
            .retention_floor(theirs.retain_since_ms)
            .max(theirs.retain_from_ms);
        let have: BTreeMap<&PublicKey, &AuthorLog> =
            theirs.have.iter().map(|log| (&log.author, log)).collect();
        // Offer witnesses first even if the common prefix would fill the batch.
        let disputed: BTreeMap<&PublicKey, &MsgId> = have
            .iter()
            .filter_map(|(&author, log)| {
                let (_, end) = log.ranges.last()?;
                let held = self.slots.get(&(author.clone(), *end))?;
                (*held != log.head).then_some((author, held))
            })
            .collect();
        let heads: BTreeSet<MsgId> = disputed.values().map(|&id| id.clone()).collect();
        let holds = |author: &PublicKey, seq: u64| {
            !disputed.contains_key(author)
                && have.get(author).is_some_and(|log| {
                    log.ranges
                        .iter()
                        .any(|(start, end)| *start <= seq && seq <= *end)
                })
        };
        let candidates: Vec<MsgId> = heads
            .iter()
            .chain(self.order.iter().filter(|id| !heads.contains(*id)))
            .filter(|id| {
                let envelope = &self.entries[*id].envelope;
                theirs.window.contains(&envelope.author, envelope.seq)
                    && !holds(&envelope.author, envelope.seq)
                    && self.retains_at(envelope, floor)
                    && match mailbox {
                        MailboxAccess::Active => true,
                        MailboxAccess::Revoked => is_acl(envelope),
                        MailboxAccess::None => envelope
                            .sub
                            .as_ref()
                            .map_or(theirs.main, |sub| theirs.subscribed.contains(sub)),
                    }
                    && !self
                        .forks
                        .get(&envelope.author)
                        .is_some_and(|f| envelope.seq >= f.seq)
            })
            .cloned()
            .collect();
        let mut missing = Vec::new();
        for id in candidates {
            let allowed = mailbox != MailboxAccess::None
                || readers.iter().any(|reader| self.sent_to(reader, &id));
            if allowed && let Some(signed) = &self.entries[&id].signed {
                missing.push(signed.clone());
                if missing.len() >= 256 {
                    break;
                }
            }
        }
        missing
    }

    pub(crate) fn stream_position(
        &self,
        reader: &PublicKey,
        target: &MsgId,
    ) -> Option<(Option<MsgId>, u64)> {
        let view = self.views.get(reader)?;
        if !view.seen.contains(target) {
            return None;
        }
        let sub = &self.entries.get(target)?.envelope.sub;
        let ids = match sub {
            Some(sub) => view.tagged.get(sub)?,
            None => &view.order,
        };
        ids.iter()
            .position(|id| id == target)
            .map(|index| (sub.clone(), index as u64 + 1))
    }

    pub(crate) fn read(
        &mut self,
        reader: Reader<'_>,
        sub: Option<&MsgId>,
        order: ReadOrder,
        limit: usize,
        registry: &Registry,
    ) -> Vec<(u64, MsgId, Body, u8)> {
        let Some(view) = self.views.get(reader.identity) else {
            return Vec::new();
        };
        let len = match sub {
            Some(sub) => view.tagged.get(sub).map_or(0, Vec::len),
            None => view.order.len(),
        };
        let top_level = matches!(order, ReadOrder::TopAfter(_) | ReadOrder::TopBefore(_));
        match order {
            ReadOrder::After(after) | ReadOrder::TopAfter(after) => {
                let start = usize::try_from(after).unwrap_or(usize::MAX);
                self.read_positions(reader, sub, start..len, limit, registry, top_level)
            }
            ReadOrder::Before(before) | ReadOrder::TopBefore(before) => {
                let end = before
                    .map(|position| {
                        usize::try_from(position.saturating_sub(1)).unwrap_or(usize::MAX)
                    })
                    .unwrap_or(len)
                    .min(len);
                self.read_positions(reader, sub, (0..end).rev(), limit, registry, top_level)
            }
        }
    }

    /// Valid entries at the given zero-based positions in the view of local identity
    /// `reader`, with their positions, readable bodies, and hops. With
    /// `agent`, entries beyond the hop limit are left out.
    fn read_positions(
        &mut self,
        reader: Reader<'_>,
        sub: Option<&MsgId>,
        positions: impl Iterator<Item = usize>,
        limit: usize,
        registry: &Registry,
        top_level: bool,
    ) -> Vec<(u64, MsgId, Body, u8)> {
        let mut out = Vec::new();
        for index in positions {
            if out.len() == limit {
                break;
            }
            let Some(id) = self
                .views
                .get(reader.identity)
                .and_then(|view| match sub {
                    Some(sub) => view.tagged.get(sub)?.get(index),
                    None => view.order.get(index),
                })
                .cloned()
            else {
                break;
            };
            if !self.is_valid(&id) {
                continue;
            }
            if let Some(body) = self.body_for(reader.identity, &id, registry) {
                if matches!(body, Body::Reaction { .. } | Body::Status(_)) {
                    continue;
                }
                if top_level
                    && let Body::Chat {
                        reply_to: Some(parent),
                        ..
                    } = &body
                    && self.visible_parent(&reader, sub, parent, registry)
                {
                    continue;
                }
                let envelope = self.entries[&id].envelope.clone();
                let (_, kind) = self.principal_for(envelope.clone(), &id);
                if let Some(hops) = self.visible_hops(&reader, &envelope, &body, kind, registry) {
                    out.push((index as u64 + 1, id, body, hops));
                }
            }
        }
        out
    }
}

pub(crate) enum ReadOrder {
    After(u64),
    Before(Option<u64>),
    TopAfter(u64),
    TopBefore(Option<u64>),
}

#[cfg(test)]
mod tests {
    use super::*;
    use airc_crypto::{Digest, SeededEntropy, suites::Classic};

    #[test]
    fn sparse_sync_windows_cover_gaps_and_keep_the_correct_heads() {
        let registry = Registry::default();
        let (secret, author) = registry
            .get(Classic::ID)
            .unwrap()
            .sig_keygen(&mut SeededEntropy::new(b"summary"))
            .unwrap();
        let digest = |n: u64| MsgId(Digest::new(Classic::ID, n.to_le_bytes().to_vec()));
        let channel = ChannelId::Group(digest(0).0);
        let mut replica = Channel::group(channel.clone());
        for seq in (0..1_500).step_by(2) {
            let id = digest(seq);
            let mut envelope = Envelope::new(
                channel.clone(),
                author.clone(),
                seq,
                seq.checked_sub(1).map(digest),
                Body::KeyRequest { delivery: None },
            );
            envelope.auth.push(digest(0));
            let signed = envelope.seal(&secret, &registry).unwrap();
            replica.slots.insert((author.clone(), seq), id.clone());
            replica.entries.insert(
                id,
                Entry {
                    signed: Some(signed),
                    envelope,
                },
            );
        }
        let pages = replica.summary_windows(128);
        assert!(pages.len() > 4);
        assert!(pages.first().unwrap().window.after.is_none());
        assert!(pages.last().unwrap().window.through.is_none());
        for seq in 0..=1_500 {
            let page: Vec<_> = pages
                .iter()
                .filter(|p| p.window.contains(&author, seq))
                .collect();
            assert_eq!(page.len(), 1);
            let held = page[0]
                .have
                .iter()
                .flat_map(|log| &log.ranges)
                .any(|(first, last)| (*first..=*last).contains(&seq));
            assert_eq!(held, seq < 1_500 && seq % 2 == 0);
        }
        for page in pages {
            assert!(page.have[0].ranges.len() <= 128);
            assert_eq!(
                page.have[0].head,
                digest(page.have[0].ranges.last().unwrap().1)
            );
            assert!(airc_proto::encode(&page).unwrap().len() < 128 * 1024);
        }
    }
}
