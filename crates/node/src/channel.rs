//! Replica of one channel.

use std::collections::{BTreeMap, BTreeSet};

use airc_crypto::{KemSecretKey, PublicKey, Registry};
use airc_proto::{
    Body, ChannelId, Envelope, EpochKeys, HistoryAccess, IdemKey, MsgId, ParticipantKind,
    Principal, Role, Signed, SubOp, limits,
};

mod activity_feed;
mod addressing;
mod admission;
mod attachments;
mod checkpoint;
mod contracts;
mod epochs;
mod migration;
mod quorum;
mod replication;
mod retention;
mod social;
mod views;

pub(crate) use admission::{EntrySource, Incoming, Outcome};
pub(crate) use checkpoint::{decode_row, row_key, version_3};
pub(crate) use migration::SourceSeat;
pub(crate) use replication::MailboxAccess;
pub use retention::Retention;
pub(crate) use views::{ReadOrder, Reader};

use crate::acl::{AclGraph, Member, is_cut};
use crate::subchannel::{self, Subchannel};

/// KEM secret keys of the identities held by this node.
pub(crate) type Locals = BTreeMap<PublicKey, KemSecretKey>;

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

pub(crate) struct Entry {
    pub signed: Option<Signed<Envelope>>,
    pub envelope: Envelope,
    pub arrived_ms: Option<u64>,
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
    #[serde(skip)]
    addressed: addressing::Index,
    #[serde(skip)]
    feed: Option<BTreeMap<MsgId, u64>>,
    order: Vec<MsgId>,
    seen: BTreeSet<MsgId>,
    /// The contract entries among them.
    contracts: Vec<MsgId>,
    quorum: Vec<MsgId>,
    announcements: Vec<MsgId>,
    tagged: BTreeMap<MsgId, Vec<MsgId>>,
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
    pending: Vec<Incoming>,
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
    #[serde(skip)]
    stream_invalidated: bool,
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
    /// The last position of each author's log inside an applied cutover's
    /// boundary. An entry outside it is held and not valid. Set from the
    /// node's applied cutovers, which the checkpoint keeps.
    #[serde(skip)]
    boundary: Option<BTreeMap<PublicKey, u64>>,
    /// The summary of held logs, rebuilt after any change of the held
    /// slots, their signatures, or forks. Every sync with every peer starts
    /// from it.
    #[serde(skip)]
    summary: std::cell::OnceCell<airc_proto::Summary>,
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
            stream_invalidated: false,
            requests: BTreeMap::new(),
            failed: Vec::new(),
            watches: BTreeMap::new(),
            boundary: None,
            summary: std::cell::OnceCell::new(),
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
        if let Some(party) = self.direct_party(author) {
            return party;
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
    /// as a creator does, or a valid version 17 or later entry under that admission.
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
            .filter(|&(_, id)| {
                self.entries[id].envelope.version >= airc_proto::KEM_CONFIRMATION_VERSION
            })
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
    /// Whether an applied cutover's boundary leaves out this log position.
    pub(crate) fn outside_boundary(&self, author: &PublicKey, seq: u64) -> bool {
        self.boundary
            .as_ref()
            .is_some_and(|heads| heads.get(author).is_none_or(|last| seq > *last))
    }

    /// Whether an applied cutover closed the channel to new entries.
    pub(crate) fn is_closed(&self) -> bool {
        self.boundary.is_some()
    }

    /// Closes the channel at a certified boundary: the last position of
    /// each author's log that stays valid. ACL operations outside it no
    /// longer count, as those after a fork position do.
    pub(crate) fn close(&mut self, heads: BTreeMap<PublicKey, u64>) {
        if self.boundary.as_ref() == Some(&heads) {
            return;
        }
        self.acl
            .remove_where(|author, seq| heads.get(author).is_none_or(|last| seq > *last));
        self.boundary = Some(heads);
        self.subchannel_cache.clear();
        self.invalidate_addressing();
        self.dirty.extend(self.views.keys().cloned());
    }

    /// Whether `author`, holding `role`, may remove `subject` under the
    /// current membership.
    pub(crate) fn may_revoke(
        &mut self,
        author: &PublicKey,
        role: Role,
        subject: &PublicKey,
    ) -> bool {
        self.acl.current().may_revoke(author, role, subject)
    }

    pub fn members(&mut self) -> BTreeMap<PublicKey, Member> {
        self.acl.current().members.clone()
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
                if !self.is_valid(&id) || self.author_role(&id)? < Role::Operator {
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
            .author_role(&envelope.author, envelope.seq, &envelope.auth)
    }

    /// Whether a held entry currently counts. Validity can be withdrawn by a
    /// later revoke, demotion, or fork proof.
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
            || self.outside_boundary(&envelope.author, envelope.seq)
        {
            return false;
        }
        if let Some(party) = self.direct_party(&envelope.author) {
            return party;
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
        let acknowledges = |r: &MsgId| self.acl.covers(&envelope.auth, r);
        !is_cut(
            current.cutoffs.get(&envelope.author),
            envelope.seq,
            acknowledges,
        ) && current
            .role_limit(&envelope.author, envelope.seq, acknowledges)
            .is_none_or(|limit| limit >= needed)
    }

    /// IDs of every valid entry.
    pub fn valid_ids(&mut self) -> BTreeSet<MsgId> {
        (0..self.order.len())
            .filter_map(|index| {
                let id = self.order[index].clone();
                self.is_valid(&id).then_some(id)
            })
            .collect()
    }

    /// Whether the replica has no genesis yet.
    pub fn awaiting_genesis(&self) -> bool {
        self.direct.is_none() && !self.acl.has_genesis()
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

    pub fn is_direct(&self) -> bool {
        self.direct.is_some()
    }

    /// Whether `identity` is a party of a direct channel; None for a group.
    pub(crate) fn direct_party(&self, identity: &PublicKey) -> Option<bool> {
        self.direct
            .as_ref()
            .map(|(a, b)| identity == a || identity == b)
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
        match self.direct_party(identity) {
            Some(party) => party,
            None => self.acl.current().members.contains_key(identity),
        }
    }

    pub(crate) fn helper_admission(
        &mut self,
        identity: &PublicKey,
        issuer: &PublicKey,
    ) -> Option<(MsgId, u64)> {
        self.acl
            .current()
            .members
            .get(identity)
            .filter(|member| member.issued_by(issuer))
            .and_then(|member| Some((member.admitted_by.clone(), member.expires_ms?)))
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
}
