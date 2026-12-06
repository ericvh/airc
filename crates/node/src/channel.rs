//! Replica of one channel.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use airc_crypto::{PublicKey, Registry};
use airc_proto::{
    AclOp, AuthorLog, Body, ChannelId, Envelope, HistoryAccess, IdemKey, MsgId, Role, Signed,
    Summary, Verified, limits, verify_chain,
};

use crate::acl::{AclEntry, AclGraph, Member, Op, is_cut};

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
    pub signed: Signed<Envelope>,
    pub envelope: Envelope,
}

pub(crate) struct Fork {
    pub seq: u64,
    pub first: Signed<Envelope>,
    pub second: Signed<Envelope>,
}

pub(crate) struct Channel {
    id: ChannelId,
    /// Members of a direct channel.
    direct: Option<(PublicKey, PublicKey)>,
    entries: BTreeMap<MsgId, Entry>,
    /// Arrival order. A read position is an index into this list plus one.
    order: Vec<MsgId>,
    slots: BTreeMap<(PublicKey, u64), MsgId>,
    forks: BTreeMap<PublicKey, Fork>,
    acl: AclGraph,
    pending: Vec<(Verified, Signed<Envelope>)>,
    /// Entries no held entry refers to.
    tips: BTreeSet<MsgId>,
    idem: BTreeMap<(PublicKey, IdemKey), MsgId>,
    /// Causal past of grants, for history filtering. Cleared on insert.
    past: BTreeMap<MsgId, Arc<BTreeSet<MsgId>>>,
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
            order: Vec::new(),
            slots: BTreeMap::new(),
            forks: BTreeMap::new(),
            acl: AclGraph::default(),
            pending: Vec::new(),
            tips: BTreeSet::new(),
            idem: BTreeMap::new(),
            past: BTreeMap::new(),
        }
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

    /// Offers an envelope and then retries held ones.
    pub fn ingest(
        &mut self,
        verified: Verified,
        signed: Signed<Envelope>,
        registry: &Registry,
    ) -> Ingested {
        let mut result = Ingested {
            outcome: Outcome::Duplicate,
            accepted: Vec::new(),
            forked: Vec::new(),
        };
        result.outcome = self.offer(&verified, &signed, registry, &mut result.forked);
        match result.outcome {
            Outcome::Accepted => result.accepted.push(verified.id.clone()),
            Outcome::Pending => {
                if self.pending.len() == MAX_PENDING {
                    self.pending.remove(0);
                }
                self.pending.push((verified, signed));
            }
            _ => {}
        }
        // Each accepted ACL entry can release held ones.
        let mut progress = result.outcome == Outcome::Accepted;
        while progress && !self.pending.is_empty() {
            progress = false;
            for (verified, signed) in std::mem::take(&mut self.pending) {
                match self.offer(&verified, &signed, registry, &mut result.forked) {
                    Outcome::Accepted => {
                        progress = true;
                        result.accepted.push(verified.id);
                    }
                    Outcome::Pending => self.pending.push((verified, signed)),
                    _ => {}
                }
            }
        }
        result
    }

    fn offer(
        &mut self,
        verified: &Verified,
        signed: &Signed<Envelope>,
        registry: &Registry,
        forked: &mut Vec<PublicKey>,
    ) -> Outcome {
        let (id, envelope) = (&verified.id, &verified.envelope);
        if self.entries.contains_key(id) {
            return Outcome::Duplicate;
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
            let first = self.entries[held].signed.clone();
            if self.record_fork(author.clone(), envelope.seq, first, signed.clone()) {
                forked.push(author.clone());
            }
            return Outcome::Fork;
        }
        if let Some(before) = envelope.seq.checked_sub(1) {
            let held = self.slots.get(&(author.clone(), before));
            if held.is_some_and(|held| Some(held) != envelope.prev.as_ref()) {
                return Outcome::Rejected(Reject::BrokenChain);
            }
        }
        if let Some(after) = self.slots.get(&(author.clone(), envelope.seq + 1)) {
            if self.entries[after].envelope.prev.as_ref() != Some(id) {
                return Outcome::Rejected(Reject::BrokenChain);
            }
        }

        let mut acl_entry = None;
        if self.direct.is_none() {
            let is_create = matches!(envelope.body, Body::Acl(AclOp::Create(_)));
            if !is_create {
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
            if let Body::Card(card) = &envelope.body {
                let principal = verify_chain(
                    &card.chain,
                    author,
                    Some(&self.id),
                    envelope.timestamp_ms,
                    registry,
                );
                match principal {
                    Ok(p) if p.kind.is_none_or(|kind| kind == card.kind) => {}
                    _ => return Outcome::Rejected(Reject::Chain),
                }
            }
            if let Body::Acl(op) = &envelope.body {
                let op = match op {
                    AclOp::Create(genesis) => Op::Create {
                        observers: genesis
                            .observers
                            .iter()
                            .map(|o| o.identity.clone())
                            .collect(),
                    },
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
                        Op::Grant {
                            subject: grant.subject.clone(),
                            owner: principal.owner,
                            kind: principal.kind,
                            role: grant.role,
                            history: grant.history,
                        }
                    }
                    AclOp::Revoke {
                        subject,
                        through_seq,
                    } => Op::Revoke {
                        subject: subject.clone(),
                        through: *through_seq,
                    },
                    AclOp::Leave => Op::Leave,
                };
                acl_entry = Some(AclEntry {
                    author: author.clone(),
                    seq: envelope.seq,
                    auth: envelope.auth.clone(),
                    op,
                });
            }
        }
        if let Err(reject) = self.authorized(envelope) {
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
        }
        self.past.clear();
        self.entries.insert(
            id.clone(),
            Entry {
                signed: signed.clone(),
                envelope: envelope.clone(),
            },
        );
        Outcome::Accepted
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
        self.forks.insert(author, Fork { seq, first, second });
        true
    }

    /// Checks the author's standing under the ACL state the entry cites.
    fn authorized(&mut self, envelope: &Envelope) -> Result<(), Reject> {
        if let Some((a, b)) = &self.direct {
            return if envelope.author == *a || envelope.author == *b {
                Ok(())
            } else {
                Err(Reject::NotMember)
            };
        }
        let needed = match &envelope.body {
            Body::Acl(AclOp::Create(_)) => return Ok(()),
            Body::Acl(AclOp::Grant(_) | AclOp::Revoke { .. }) => Role::Admin,
            Body::Acl(AclOp::Leave) | Body::Card(_) => Role::Reader,
            _ => Role::Writer,
        };
        let state = self.acl.state_at(&envelope.auth);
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
        if self
            .forks
            .get(&envelope.author)
            .is_some_and(|f| envelope.seq >= f.seq)
        {
            return false;
        }
        if self.direct.is_some() {
            return true;
        }
        let current = self.acl.current();
        if is_acl(&envelope) {
            return current.valid.contains(id);
        }
        // The membership the entry relies on must itself still stand.
        let cited = self.acl.state_at(&envelope.auth);
        let Some(member) = cited.members.get(&envelope.author) else {
            return false;
        };
        let needed = if matches!(envelope.body, Body::Card(_)) {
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

    /// IDs of every valid entry.
    pub fn valid_ids(&mut self) -> BTreeSet<MsgId> {
        let ids: Vec<MsgId> = self.order.clone();
        ids.into_iter().filter(|id| self.is_valid(id)).collect()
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

    /// Whether `identity` is sent the entry.
    ///
    /// This schedules transfer to match the keys an identity will hold. It is
    /// not access control: bodies are plaintext until channel encryption
    /// exists.
    ///
    /// Members always receive control entries. Removed identities receive ACL
    /// operations only. Other entries are
    /// withheld from a `FromGrant` member when they lie in the causal past of
    /// its admitting grant.
    pub fn readable_by(&mut self, identity: &PublicKey, id: &MsgId) -> bool {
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
        if entry.envelope.body.is_control() {
            return true;
        }
        match (&member.history, &member.boundary) {
            (HistoryAccess::FromGrant, Some(grant)) => !self.past_of(&grant.clone()).contains(id),
            _ => true,
        }
    }

    /// Held entries reachable from `root` through any reference.
    fn past_of(&mut self, root: &MsgId) -> Arc<BTreeSet<MsgId>> {
        if let Some(found) = self.past.get(root) {
            return found.clone();
        }
        let mut seen = BTreeSet::new();
        let mut stack = vec![root.clone()];
        while let Some(id) = stack.pop() {
            let Some(entry) = self.entries.get(&id) else {
                continue;
            };
            let envelope = &entry.envelope;
            for reference in envelope
                .prev
                .iter()
                .chain(&envelope.parents)
                .chain(&envelope.auth)
            {
                if seen.insert(reference.clone()) {
                    stack.push(reference.clone());
                }
            }
        }
        let past = Arc::new(seen);
        self.past.insert(root.clone(), past.clone());
        past
    }

    /// Log positions held, excluding positions at or after a fork.
    pub fn summary(&self) -> Summary {
        let mut have: Vec<AuthorLog> = Vec::new();
        for ((author, seq), id) in &self.slots {
            if self.forks.get(author).is_some_and(|f| *seq >= f.seq) {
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
        }
    }

    /// Summary of a peer that holds nothing.
    pub fn empty_summary(&self) -> Summary {
        Summary {
            channel: self.id.clone(),
            have: Vec::new(),
        }
    }

    pub fn is_direct(&self) -> bool {
        self.direct.is_some()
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
    ) -> Vec<Signed<Envelope>> {
        let have: BTreeMap<&PublicKey, &AuthorLog> =
            theirs.have.iter().map(|log| (&log.author, log)).collect();
        let disputed: BTreeSet<&PublicKey> = have
            .iter()
            .filter(|(author, log)| {
                log.ranges.last().is_some_and(|(_, end)| {
                    self.slots
                        .get(&((**author).clone(), *end))
                        .is_some_and(|held| *held != log.head)
                })
            })
            .map(|(author, _)| *author)
            .collect();
        let holds = |author: &PublicKey, seq: u64| {
            !disputed.contains(author)
                && have.get(author).is_some_and(|log| {
                    log.ranges
                        .iter()
                        .any(|(start, end)| *start <= seq && seq <= *end)
                })
        };
        let candidates: Vec<MsgId> = self
            .order
            .iter()
            .filter(|id| {
                let envelope = &self.entries[*id].envelope;
                !holds(&envelope.author, envelope.seq)
                    && !self
                        .forks
                        .get(&envelope.author)
                        .is_some_and(|f| envelope.seq >= f.seq)
            })
            .cloned()
            .collect();
        let mut missing = Vec::new();
        for id in candidates {
            if readers.iter().any(|reader| self.readable_by(reader, &id)) {
                missing.push(self.entries[&id].signed.clone());
            }
        }
        missing
    }

    /// Valid entries after read position `after` that `reader` may see, with
    /// their positions.
    pub fn read(&mut self, reader: &PublicKey, after: u64, limit: usize) -> Vec<(u64, MsgId)> {
        let mut out = Vec::new();
        let start = usize::try_from(after).unwrap_or(usize::MAX);
        for index in start..self.order.len() {
            if out.len() == limit {
                break;
            }
            let id = self.order[index].clone();
            if self.is_valid(&id) && self.readable_by(reader, &id) {
                out.push((index as u64 + 1, id));
            }
        }
        out
    }
}
