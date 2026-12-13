//! Replica of one channel.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use airc_crypto::{KemSecretKey, PublicKey, Registry};
use airc_proto::{
    AclOp, Body, ChannelId, Envelope, EpochKeys, IdemKey, MsgId, ParticipantKind, Principal, Role,
    Signed, SubOp, limits,
};

mod activity_feed;
mod addressing;
mod admission;
pub(crate) mod archive;
mod attachments;
mod checkpoint;
mod contracts;
mod epochs;
mod guide;
pub(crate) mod mailbox;
mod migration;
mod quorum;
mod replication;
mod retention;
mod revisions;
mod social;
mod views;

pub(crate) use admission::{EntrySource, Incoming, Outcome};
pub use attachments::Attachment;
#[cfg(any(test, feature = "test-utils"))]
pub(crate) use checkpoint::version_3_reading;
pub(crate) use checkpoint::{
    author_row_of, decode_row, held_in_row, inline_key_indexes, order_ids, row_is_placed, row_key,
    run_row_of, version_3, view_ids,
};
pub use guide::{ChannelGuide, GuideRevision};
pub(crate) use migration::{MigrationStage, SourceSeat};
pub(crate) use replication::MailboxAccess;
pub use replication::{MAX_SYNC_RESPONSE, Pacing};
pub use retention::Retention;
pub use revisions::{Edited, Retraction, RetractionKind, Revision, RevisionText};
pub use social::CardChange;
pub(crate) use views::{Positioned, ReadOrder, Reader};

use crate::acl::{AclGraph, Member, is_cut};
use crate::subchannel::{self, Subchannel};

/// A map keyed by entry ID, looked up several times for each entry read.
/// Its iteration order is arbitrary: a caller that picks one of several
/// entries orders them itself.
pub(crate) type IdMap<V> = HashMap<MsgId, V, hashlink::DefaultHashBuilder>;

/// Decrypted bodies in the order they were opened, the oldest dropped
/// first beyond [`MAX_OPENED`].
pub(crate) type OpenedBodies = hashlink::LinkedHashMap<MsgId, Body, hashlink::DefaultHashBuilder>;

/// Most decrypted bodies a replica keeps: five pages of
/// `airc_api::api::MAX_PAGE`, about 250 KB. A body dropped is decrypted
/// again when it is next read, which costs microseconds; a hybrid body
/// kept costs about 500 bytes (ADR 0089).
pub(crate) const MAX_OPENED: usize = 512;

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
    /// The envelope is outside the selected archive branch.
    #[error("entry is outside the archived history")]
    OutsideArchive,
    /// The body is not encrypted. Only ACL operations travel in the clear.
    #[error("body is not sealed")]
    Plaintext,
}

pub(crate) struct Entry {
    /// Index in the channel's arrival order, rebuilt from that order on restore.
    pub(crate) arrival: usize,
    /// Where the signed envelope is; [`Channel::signed`] reads it.
    pub(crate) held: Held,
    /// Shared with the items reads return. The ciphertext of a detachable
    /// content body is left out once the entry is stored: see `shed`.
    pub envelope: Arc<Envelope>,
    pub arrived_ms: Option<u64>,
    /// The length of the content ciphertext left out of `envelope`, which
    /// the signed envelope holds, in memory or in the entry's row
    /// ([`Channel::full_envelope`] reads it back; ADR 0089).
    pub(crate) shed: Option<u32>,
}

/// Where an entry's signed envelope is held.
pub(crate) enum Held {
    /// Pruned: the entry is held without its signature.
    Unsigned,
    /// In memory: not yet saved, or the node reads no saved rows.
    Memory(Signed<Envelope>),
    /// Only in the entry's checkpoint row, read through
    /// [`SavedRows`](crate::SavedRows) when it is needed (ADR 0089).
    Saved,
}

impl Entry {
    /// Whether the entry is held with its signature, in memory or saved.
    pub fn is_signed(&self) -> bool {
        !matches!(self.held, Held::Unsigned)
    }

    /// Whether the entry is held with its signature and its body: not
    /// pruned, retracted, or received as a header alone.
    pub fn holds_body(&self) -> bool {
        self.is_signed() && self.has_body()
    }

    /// Whether the entry's body is held: in the decoded envelope, or left
    /// out of it and held by the signed envelope.
    pub fn has_body(&self) -> bool {
        self.shed.is_some() || self.envelope.has_body()
    }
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
    sub_addressed: addressing::SubIndexes,
    #[serde(skip)]
    feed: Option<BTreeMap<MsgId, u64>>,
    /// The main stream, as arrival indices of the replica's entries.
    #[serde(with = "checkpoint::positions")]
    order: Vec<u32>,
    /// The arrival indices of every entry the view holds, in a stream or
    /// not.
    #[serde(with = "checkpoint::seen")]
    seen: roaring::RoaringBitmap,
    /// The contract entries among them.
    contracts: Vec<MsgId>,
    quorum: Vec<MsgId>,
    announcements: Vec<MsgId>,
    /// Each sub-channel stream, as arrival indices.
    #[serde(with = "checkpoint::tagged_positions")]
    tagged: BTreeMap<MsgId, Vec<u32>>,
    /// Whether the entry at each position of the main stream counts as
    /// unread for this reader, as far as known: kept so that counting does
    /// not open every unread body again (ADR 0089).
    #[serde(skip)]
    counted: views::Counted,
    /// The same for each sub-channel stream.
    #[serde(skip)]
    tagged_counted: BTreeMap<MsgId, views::Counted>,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct Channel {
    id: ChannelId,
    /// Members of a direct channel.
    direct: Option<(PublicKey, PublicKey)>,
    /// Saved as one checkpoint row each, not with the replica state: the
    /// field encodes to nothing. See [`checkpoint::entries`].
    #[serde(with = "checkpoint::entries")]
    entries: IdMap<Entry>,
    /// Entries added or changed since the last checkpoint was written.
    #[serde(skip)]
    unsaved: BTreeSet<MsgId>,
    /// Arrival order. Views name entries by their index in it.
    #[serde(with = "checkpoint::arrival_order")]
    order: Vec<MsgId>,
    /// Held entries by author and log position, as arrival indices: read
    /// through [`Channel::slots`].
    #[serde(with = "checkpoint::key_index")]
    slot_index: BTreeMap<(PublicKey, u64), u32>,
    forks: BTreeMap<PublicKey, Fork>,
    acl: AclGraph,
    #[serde(skip)]
    pub(crate) mailbox_registrations: mailbox::Registrations,
    #[serde(skip)]
    mailbox_statistics: mailbox::Statistics,
    #[serde(skip)]
    pending: Vec<Incoming>,
    /// Entries no held entry refers to. Since checkpoint version 19 built
    /// again from the entries at restore: see [`checkpoint::tips`].
    #[serde(with = "checkpoint::tips")]
    tips: BTreeSet<MsgId>,
    /// Entries held entries refer to that this replica does not hold: one
    /// that arrives later is no tip.
    #[serde(skip)]
    awaited: std::collections::HashSet<MsgId>,
    /// Each author's latest entry under a retry key, as an arrival index.
    #[serde(with = "checkpoint::key_index")]
    idem_index: BTreeMap<(PublicKey, IdemKey), u32>,
    /// Recipients of each key epoch, by the operation that created it.
    epochs: BTreeMap<MsgId, BTreeSet<PublicKey>>,
    /// Epoch keys held by each local identity.
    #[serde(skip)]
    keyring: BTreeMap<PublicKey, BTreeMap<MsgId, EpochKeys>>,
    /// Decrypted bodies, at most [`MAX_OPENED`].
    #[serde(skip)]
    opened: OpenedBodies,
    views: BTreeMap<PublicKey, View>,
    /// Resolved sub-channel metadata, invalidated when controls change.
    #[serde(skip)]
    subchannel_cache: BTreeMap<PublicKey, crate::subchannel::Resolved>,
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
    /// Checked history of the selected archive receipt.
    #[serde(skip)]
    archive: Option<archive::AppliedArchive>,
    /// A verified competing proof whose structural history is incomplete.
    #[serde(skip)]
    pending_archive: Option<Arc<airc_proto::lifecycle::ArchiveBoundary>>,
    /// Retractions held, references among opened bodies, and bodies
    /// withheld under retractions. Rebuilt from the entries; not saved.
    #[serde(skip)]
    revisions: revisions::State,
    /// The summary of held logs, rebuilt after any change of the held
    /// slots, their signatures, or forks. Every sync with every peer starts
    /// from it.
    #[serde(skip)]
    summary: std::cell::OnceCell<airc_proto::Summary>,
    /// Reads the signed envelopes of saved entries back from their rows.
    #[serde(skip)]
    saved_rows: Option<Arc<dyn crate::SavedRows>>,
    /// The key of each author of a held entry, by its name in a sync 11
    /// summary.
    #[serde(skip)]
    author_names: HashMap<airc_crypto::KeyFingerprint, PublicKey>,
    /// Authors whose keys this process knows the store to hold in rows.
    #[serde(skip)]
    saved_authors: std::collections::HashSet<airc_crypto::KeyFingerprint>,
    /// Runs whose signatures this process knows the store to hold in rows
    /// (ADR 0090).
    #[serde(skip)]
    saved_runs: std::collections::HashSet<airc_crypto::KeyFingerprint>,
}

/// Held entries by author and log position: the index's arrival indices
/// resolved against the replica's arrival order, which only grows
/// (ADR 0089).
#[derive(Clone, Copy)]
pub(crate) struct Slots<'a> {
    index: &'a BTreeMap<(PublicKey, u64), u32>,
    order: &'a [MsgId],
}

impl<'a> Slots<'a> {
    fn id(self, arrival: u32) -> &'a MsgId {
        &self.order[arrival as usize]
    }

    pub(crate) fn get(self, key: &(PublicKey, u64)) -> Option<&'a MsgId> {
        self.index.get(key).map(|arrival| self.id(*arrival))
    }

    pub(crate) fn contains_key(self, key: &(PublicKey, u64)) -> bool {
        self.index.contains_key(key)
    }

    pub(crate) fn range<R: std::ops::RangeBounds<(PublicKey, u64)>>(
        self,
        range: R,
    ) -> impl DoubleEndedIterator<Item = (&'a (PublicKey, u64), &'a MsgId)> {
        self.index
            .range(range)
            .map(move |(key, arrival)| (key, self.id(*arrival)))
    }

    pub(crate) fn iter(self) -> impl DoubleEndedIterator<Item = (&'a (PublicKey, u64), &'a MsgId)> {
        self.index
            .iter()
            .map(move |(key, arrival)| (key, self.id(*arrival)))
    }
}

impl<'a> std::ops::Index<&(PublicKey, u64)> for Slots<'a> {
    type Output = MsgId;

    fn index(&self, key: &(PublicKey, u64)) -> &MsgId {
        self.id(self.index[key])
    }
}

/// The arrival index of the entry at `arrival` in a replica's order.
fn arrival_index(arrival: usize) -> u32 {
    // Each held entry keeps hundreds of bytes in memory: a replica cannot
    // hold 2^32 of them.
    u32::try_from(arrival).expect("a replica holds fewer than 2^32 entries")
}

fn is_acl(envelope: &Envelope) -> bool {
    matches!(envelope.body, Body::Acl(_))
}

/// Owner and asserted kind of the author of entry `id` with `envelope`,
/// under the membership the entry cites. See [`Channel::principal`].
fn principal_in(
    acl: &mut AclGraph,
    direct: &Option<(PublicKey, PublicKey)>,
    envelope: &Envelope,
    id: &MsgId,
) -> (PublicKey, Option<ParticipantKind>) {
    let author = &envelope.author;
    if direct.is_some() {
        return (author.clone(), None);
    }
    // The genesis cites no membership: look up its author in the state it creates.
    let heads = if envelope.auth.is_empty() {
        std::slice::from_ref(id)
    } else {
        &envelope.auth
    };
    match acl.state_at(heads).members.get(author) {
        Some(member) => (member.owner.clone(), member.kind),
        None => (author.clone(), None),
    }
}

/// Whether `author`'s position `seq` lies past the cutover `boundary`.
fn outside(boundary: &Option<BTreeMap<PublicKey, u64>>, author: &PublicKey, seq: u64) -> bool {
    boundary
        .as_ref()
        .is_some_and(|heads| heads.get(author).is_none_or(|last| seq > *last))
}

/// Whether entry `id` with `envelope` counts under the channel's forks,
/// cutover boundary, direct parties, and ACL graph. See
/// [`Channel::is_valid`].
fn valid_envelope(
    acl: &mut AclGraph,
    forks: &BTreeMap<PublicKey, Fork>,
    boundary: &Option<BTreeMap<PublicKey, u64>>,
    direct: &Option<(PublicKey, PublicKey)>,
    id: &MsgId,
    envelope: &Envelope,
) -> bool {
    if forks
        .get(&envelope.author)
        .is_some_and(|f| envelope.seq >= f.seq)
        || outside(boundary, &envelope.author, envelope.seq)
    {
        return false;
    }
    if let Some((a, b)) = direct {
        return envelope.author == *a || envelope.author == *b;
    }
    let current = acl.current();
    if is_acl(envelope) {
        return current.valid.contains(id);
    }
    // The membership the entry relies on must itself still stand.
    let cited = acl.state_at(&envelope.auth);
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
    let acknowledges = |r: &MsgId| acl.covers(&envelope.auth, r);
    !is_cut(
        current.cutoffs.get(&envelope.author),
        envelope.seq,
        acknowledges,
    ) && current
        .role_limit(&envelope.author, envelope.seq, acknowledges)
        .is_none_or(|limit| limit >= needed)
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
            entries: IdMap::default(),
            unsaved: BTreeSet::new(),
            order: Vec::new(),
            slot_index: BTreeMap::new(),
            forks: BTreeMap::new(),
            acl: AclGraph::default(),
            mailbox_registrations: mailbox::Registrations::default(),
            mailbox_statistics: mailbox::Statistics::default(),
            pending: Vec::new(),
            tips: BTreeSet::new(),
            awaited: std::collections::HashSet::new(),
            idem_index: BTreeMap::new(),
            epochs: BTreeMap::new(),
            keyring: BTreeMap::new(),
            opened: OpenedBodies::default(),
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
            archive: None,
            pending_archive: None,
            revisions: revisions::State::default(),
            summary: std::cell::OnceCell::new(),
            saved_rows: None,
            author_names: HashMap::new(),
            saved_authors: std::collections::HashSet::new(),
            saved_runs: std::collections::HashSet::new(),
        }
    }

    /// Owner and asserted kind of the author of held entry `id`, under the
    /// membership the entry cites. An author without a recorded
    /// delegation, and any author in a direct channel, is its own owner.
    pub fn principal(&mut self, id: &MsgId) -> Option<(PublicKey, Option<ParticipantKind>)> {
        let envelope = &self.entries.get(id)?.envelope;
        Some(principal_in(&mut self.acl, &self.direct, envelope, id))
    }

    /// Issuer of a channel helper under the membership cited by its entry.
    pub(crate) fn entry_issuer(&mut self, envelope: &Envelope) -> Option<PublicKey> {
        self.acl
            .state_at(&envelope.auth)
            .members
            .get(&envelope.author)?
            .issuer
            .clone()
    }

    /// The item of entry `id` with `envelope` and its decrypted `body`, at
    /// position 0, with the envelope's hops and no revision: the caller
    /// replaces what its read knows better. `addressed` is whether the
    /// entry addresses the reader. `principal` is the author's owner and
    /// kind if the caller looked them up. The envelope need not be held.
    pub(crate) fn item(
        &mut self,
        id: MsgId,
        envelope: Arc<Envelope>,
        body: Body,
        addressed: bool,
        principal: Option<(PublicKey, Option<ParticipantKind>)>,
    ) -> crate::Item {
        let (owner, kind) = principal.unwrap_or_else(|| self.principal_for(&envelope, &id));
        crate::Item {
            position: 0,
            arrived_ms: self.entries.get(&id).and_then(|entry| entry.arrived_ms),
            hops: envelope.hops,
            id,
            envelope,
            body,
            owner,
            kind,
            addressed,
            revision: crate::Revision::default(),
        }
    }

    fn principal_for(
        &mut self,
        envelope: &Envelope,
        id: &MsgId,
    ) -> (PublicKey, Option<ParticipantKind>) {
        principal_in(&mut self.acl, &self.direct, envelope, id)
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
                .slots()
                .range((author.clone(), 0)..=(author.clone(), u64::MAX))
                .next()
                .is_some()
    }

    /// Whether `identity` was a member and has been removed.
    pub fn removed(&mut self, identity: &PublicKey) -> bool {
        let current = self.acl.current();
        !current.members.contains_key(identity) && current.cutoffs.contains_key(identity)
    }

    /// Current and former verified holders may learn a lifecycle decision.
    /// This does not grant history access.
    pub(crate) fn lifecycle_member<'a>(
        &mut self,
        identities: impl IntoIterator<Item = &'a PublicKey>,
    ) -> bool {
        let current = self.acl.current();
        identities
            .into_iter()
            .any(|identity| current.was_admitted(identity))
    }

    pub(crate) fn lifecycle_routing(&mut self) -> Arc<crate::acl::Resolution> {
        self.acl.current()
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

    /// The key of the author of a held entry that a sync 11 summary names
    /// `name`.
    pub(crate) fn author_key(&self, name: &airc_crypto::KeyFingerprint) -> Option<PublicKey> {
        self.author_names.get(name).cloned()
    }

    /// Records the name of `author`, an author of a held entry.
    fn name_author(&mut self, author: &PublicKey) {
        let name = airc_proto::author_name(author);
        self.author_names
            .entry(name)
            .or_insert_with(|| author.clone());
    }

    /// Leaves the content ciphertext of stored entry `id` out of its decoded
    /// envelope: its signed envelope holds it, in memory or in its row. A
    /// detachable content body alone: what the views decrypt once and keep
    /// within [`MAX_OPENED`] (ADR 0089).
    pub(crate) fn shed_body(&mut self, id: &MsgId) {
        let Some(entry) = self.entries.get_mut(id) else {
            return;
        };
        if entry.shed.is_some() || !entry.is_signed() {
            return;
        }
        let Body::Detachable(body) = &entry.envelope.body else {
            return;
        };
        if body.sealed.chain != airc_proto::Chain::Content || body.sealed.ciphertext.is_empty() {
            return;
        }
        let Ok(length) = u32::try_from(body.sealed.ciphertext.len()) else {
            return;
        };
        if let Body::Detachable(body) = &mut Arc::make_mut(&mut entry.envelope).body {
            body.sealed.ciphertext = Vec::new();
        }
        entry.shed = Some(length);
    }

    /// The envelope of entry `id` with its body: decoded again from the
    /// signed envelope when the decoded one left its ciphertext out.
    pub(crate) fn full_envelope(&self, id: &MsgId) -> Option<std::borrow::Cow<'_, Envelope>> {
        let entry = self.entries.get(id)?;
        if entry.shed.is_none() {
            return Some(std::borrow::Cow::Borrowed(&entry.envelope));
        }
        let signed = self.signed(id)?;
        airc_proto::decode_strict::<Envelope>(signed.payload())
            .ok()
            .map(std::borrow::Cow::Owned)
    }

    /// The signed envelope of entry `id`, from memory or read back from its
    /// checkpoint row. `None` when it is pruned, or its row cannot be read.
    /// [`Channel::signed`], telling an entry whose row could not be read,
    /// an error, from one held without its signed envelope, `None`.
    pub(crate) fn signed_or_unreadable(
        &self,
        id: &MsgId,
    ) -> Result<Option<Signed<Envelope>>, crate::RowUnreadable> {
        let Some(entry) = self.entries.get(id) else {
            return Ok(None);
        };
        if !matches!(entry.held, Held::Saved) {
            return Ok(self.signed(id));
        }
        let Some(rows) = self.saved_rows.as_ref() else {
            return Err(crate::RowUnreadable);
        };
        let key = row_key(id).map_err(|_| crate::RowUnreadable)?;
        let value = rows.read(&key)?.ok_or(crate::RowUnreadable)?;
        checkpoint::signed_in_row(&value, &entry.envelope.author, rows.as_ref())
            .map(Some)
            .ok_or(crate::RowUnreadable)
    }

    pub(crate) fn signed(&self, id: &MsgId) -> Option<Signed<Envelope>> {
        match &self.entries.get(id)?.held {
            Held::Unsigned => None,
            Held::Memory(signed) => Some(signed.clone()),
            Held::Saved => {
                let entry = self.entries.get(id)?;
                let rows = self.saved_rows.as_ref()?;
                let value = rows.row(&row_key(id).ok()?)?;
                checkpoint::signed_in_row(&value, &entry.envelope.author, rows.as_ref())
            }
        }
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
        self.idem_index
            .get(&(author.clone(), *key))
            .map(|arrival| &self.order[*arrival as usize])
    }

    /// Held entries by author and log position.
    pub(crate) fn slots(&self) -> Slots<'_> {
        Slots {
            index: &self.slot_index,
            order: &self.order,
        }
    }

    /// Last held log position of `author`.
    pub fn last_seq(&self, author: &PublicKey) -> Option<(u64, &MsgId)> {
        self.slots()
            .range((author.clone(), 0)..=(author.clone(), u64::MAX))
            .next_back()
            .map(|((_, seq), id)| (*seq, id))
    }

    pub fn acl_heads(&self) -> Vec<MsgId> {
        self.acl.heads()
    }

    /// The entries no held entry refers to.
    #[cfg(any(test, feature = "test-utils"))]
    pub(crate) fn tips(&self) -> impl Iterator<Item = &MsgId> {
        self.tips.iter()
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
        outside(&self.boundary, author, seq)
    }

    /// Drops opened and transient history, keeping signed evidence until purge.
    pub(crate) fn discard_opened_history(&mut self) {
        self.keyring.clear();
        self.opened = OpenedBodies::default();
        self.pending.clear();
        self.views.clear();
        self.subchannel_cache.clear();
        self.watches.clear();
        self.dirty.clear();
        self.failed.clear();
        self.revisions = revisions::State::default();
        self.summary.take();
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
        if self.is_archived() {
            self.summary_changed();
        }
        self.refresh_archive_access();
        self.revisions.mark_recheck();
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

    /// The member map's own copy of `key`, whose bytes its other uses
    /// share, when `key` is a current member.
    pub(crate) fn member_key(&mut self, key: &PublicKey) -> Option<PublicKey> {
        self.acl
            .current()
            .members
            .get_key_value(key)
            .map(|(held, _)| held.clone())
    }

    /// The current membership of `key`, without copying the others.
    pub(crate) fn member(&mut self, key: &PublicKey) -> Option<Member> {
        self.acl.current().members.get(key).cloned()
    }

    /// The subject's admission in a group whose creator seat the caller holds.
    pub(crate) fn creator_membership(
        &mut self,
        creator: &PublicKey,
        subject: &PublicKey,
    ) -> Option<(MsgId, bool)> {
        let resolution = self.acl.current();
        if resolution.creator.as_ref() != Some(creator) {
            return None;
        }
        let member = resolution.members.get(subject)?;
        Some((member.admitted_by.clone(), member.permanent))
    }

    /// Administratively announced sub-channels visible to this reader.
    pub fn subchannels(
        &mut self,
        reader: &PublicKey,
        registry: &Registry,
    ) -> &BTreeMap<MsgId, Subchannel> {
        &self.resolved_streams(reader, registry).subs
    }

    /// Fields of the channel itself as one local identity resolves them.
    pub fn channel_settings(
        &mut self,
        reader: &PublicKey,
        registry: &Registry,
    ) -> &crate::subchannel::ChannelSettings {
        &self.resolved_streams(reader, registry).channel
    }

    fn resolved_streams(
        &mut self,
        reader: &PublicKey,
        registry: &Registry,
    ) -> &crate::subchannel::Resolved {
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
    ) -> crate::subchannel::Resolved {
        let ids = self
            .views
            .get(reader)
            .map_or_default(|view| view.announcements.clone());
        let ops: Vec<(MsgId, SubOp)> = ids
            .into_iter()
            .filter_map(|id| {
                let role = self.author_role(&id)?;
                if !self.is_valid(&id) || role < Role::Operator {
                    return None;
                }
                match self.body_for(reader, &id, registry)? {
                    // Forge settings count from administrators only.
                    Body::Subchannel(op) if !op.admin_only() || role == Role::Admin => {
                        Some((id, op))
                    }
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
        self.archive_allows(id) && self.valid_before_archive(id)
    }

    fn valid_before_archive(&mut self, id: &MsgId) -> bool {
        // Borrows the held envelope while the ACL graph updates its caches:
        // cloning it, ciphertext included, cost more than the check.
        let Self {
            entries,
            acl,
            forks,
            boundary,
            direct,
            ..
        } = self;
        let Some(entry) = entries.get(id) else {
            return false;
        };
        valid_envelope(acl, forks, boundary, direct, id, &entry.envelope)
    }

    fn valid_envelope(&mut self, id: &MsgId, envelope: &Envelope) -> bool {
        self.archive_allows(id)
            && valid_envelope(
                &mut self.acl,
                &self.forks,
                &self.boundary,
                &self.direct,
                id,
                envelope,
            )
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

    /// Genesis that anchors lifecycle authority even when its key update was voided.
    pub(crate) fn lifecycle_genesis(&self) -> Option<&crate::acl::AclEntry> {
        self.acl.genesis()
    }

    /// Detached public genesis, independent of its epoch wraps.
    pub(crate) fn lifecycle_genesis_evidence(&self) -> Option<&airc_proto::Genesis> {
        let genesis = self.lifecycle_genesis()?;
        let id = self.slots().get(&(genesis.author.clone(), genesis.seq))?;
        let Body::Acl(AclOp::Create(genesis, _)) = &self.entry(id)?.envelope.body else {
            return None;
        };
        Some(genesis)
    }

    /// Exact permanent-seat rotations accepted by the local ACL resolver.
    pub(crate) fn permanent_rotations(&mut self) -> BTreeMap<PublicKey, (PublicKey, MsgId)> {
        self.acl.current().permanent_rotations.clone()
    }

    /// Fork evidence for a terminal permanent seat can hide a conflicting
    /// fresh rotation. A fork that contains only content leaves its seat.
    pub(crate) fn has_disputed_seat_rotation(&self, seat: &PublicKey, registry: &Registry) -> bool {
        let Some(fork) = self.fork(seat) else {
            return false;
        };
        let fresh_rotation = |body: &Body| matches!(body, Body::Acl(airc_proto::AclOp::Rotate { keys, .. }) if keys.fresh);
        [&fork.first, &fork.second].iter().any(|signed| {
            Envelope::open(signed, registry)
                .is_ok_and(|verified| fresh_rotation(&verified.envelope.body))
        }) || self
            .slots()
            .range((seat.clone(), fork.seq)..=(seat.clone(), u64::MAX))
            .any(|(_, id)| fresh_rotation(&self.entries[id].envelope.body))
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
