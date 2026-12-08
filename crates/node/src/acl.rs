//! Membership resolution.
//!
//! ACL operations form a graph through their `auth` references. Membership
//! is a deterministic function of a set of operations, so peers holding the
//! same set agree. See `docs/protocol.md`, "Membership".

use std::cell::Cell;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap, HashSet};
use std::sync::Arc;

use hashlink::LruCache;
use roaring::RoaringBitmap;

use airc_crypto::{KemPublicKey, PublicKey};
use airc_proto::{HistoryAccess, MsgId, ParticipantKind, Role, TransportKind};

/// A member of a group channel.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Member {
    /// Permission level.
    pub role: Role,
    /// Access to history that precedes the admitting grant.
    pub history: HistoryAccess,
    /// Key that channel keys are wrapped to for the member.
    pub kem_key: KemPublicKey,
    /// Root key accountable for the member.
    pub owner: PublicKey,
    /// Whether the member is the creator or an observer named in the
    /// genesis. A permanent member cannot be removed and cannot leave.
    pub permanent: bool,
    /// Kind asserted by the member's delegation, if it has one.
    pub kind: Option<ParticipantKind>,
    /// For a sub-identity, the member that issued its sub-delegation. The
    /// removal of the issuer removes this member.
    pub issuer: Option<PublicKey>,
    /// For a sub-identity, the latest end of the sub-delegations it was
    /// admitted and renewed under, Unix milliseconds. The membership ends
    /// when a removal is written, not at this time.
    pub expires_ms: Option<u64>,
    /// Operation that admitted the member.
    pub(crate) admitted_by: MsgId,
    /// Operation that last changed the member's role.
    pub(crate) role_by: MsgId,
    /// Earlier keys of this same seat, for history delivery.
    prior_identities: BTreeSet<PublicKey>,
}

impl Member {
    /// A member admitted by operation `by` with its own keys and no
    /// earlier identities.
    fn admitted(by: &MsgId, kem_key: &KemPublicKey, owner: PublicKey, role: Role) -> Self {
        Self {
            role,
            history: HistoryAccess::Full,
            kem_key: kem_key.clone(),
            owner,
            permanent: false,
            kind: None,
            issuer: None,
            expires_ms: None,
            admitted_by: by.clone(),
            role_by: by.clone(),
            prior_identities: BTreeSet::new(),
        }
    }

    /// Whether this member is a sub-identity that `issuer` delegated.
    pub fn issued_by(&self, issuer: &PublicKey) -> bool {
        self.issuer.as_ref() == Some(issuer)
    }

    pub(crate) fn reads_epoch(
        &self,
        identity: &PublicKey,
        recipients: &BTreeSet<PublicKey>,
    ) -> bool {
        self.history == HistoryAccess::Full
            || recipients.contains(identity)
            || !self.prior_identities.is_disjoint(recipients)
    }
}

/// An ACL operation with everything resolution needs.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) enum Op {
    Create {
        owner: PublicKey,
        kind: Option<ParticipantKind>,
        creator_kem: KemPublicKey,
        observers: Vec<(PublicKey, KemPublicKey)>,
        max_subs: u8,
    },
    Grant {
        subject: PublicKey,
        owner: PublicKey,
        kind: Option<ParticipantKind>,
        role: Role,
        history: HistoryAccess,
        kem_key: KemPublicKey,
        /// Issuer and end of the sub-delegation the subject's chain ends in.
        sub: Option<(PublicKey, u64)>,
    },
    Revoke {
        subject: PublicKey,
        through: Option<u64>,
        /// Cutoffs of the subject's sub-identities.
        dependents: Vec<(PublicKey, Option<u64>)>,
    },
    Leave,
    Rekey,
    Rotate {
        successor: PublicKey,
        kem_key: KemPublicKey,
        owner: PublicKey,
        kind: Option<ParticipantKind>,
        fresh: bool,
    },
    Mailbox {
        transport: TransportKind,
        endpoint: Vec<u8>,
        enabled: bool,
    },
    Demote {
        subject: PublicKey,
        admission: MsgId,
        role: Role,
        through: Option<u64>,
        dependents: Vec<(PublicKey, Option<u64>)>,
    },
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct AclEntry {
    pub author: PublicKey,
    pub seq: u64,
    pub auth: Vec<MsgId>,
    pub op: Op,
}

/// Operation and the last log position it leaves valid under old authority.
pub(crate) type Cutoff = (MsgId, Option<u64>);

#[derive(Debug, PartialEq, Eq)]
struct RoleCutoff {
    id: MsgId,
    through: Option<u64>,
    role: Role,
}

/// Membership derived from a set of ACL operations.
#[derive(Default, Debug, PartialEq, Eq)]
pub(crate) struct Resolution {
    pub creator: Option<PublicKey>,
    /// Sub-identities one issuer may have as members at a time.
    pub max_subs: u8,
    pub members: BTreeMap<PublicKey, Member>,
    pub mailboxes: BTreeMap<TransportKind, BTreeSet<Vec<u8>>>,
    pub known_mailboxes: BTreeMap<TransportKind, BTreeSet<Vec<u8>>>,
    /// Effective removals, per subject.
    pub cutoffs: BTreeMap<PublicKey, Vec<Cutoff>>,
    /// Effective demotions, per subject or helper whose role was lowered.
    role_cutoffs: BTreeMap<PublicKey, Vec<RoleCutoff>>,
    /// Operations that took effect.
    pub valid: BTreeSet<MsgId>,
    /// Effective operations that added or removed a member.
    pub changes: BTreeSet<MsgId>,
    /// Latest removal of each removed identity and the role it held then.
    former: BTreeMap<PublicKey, (MsgId, Role)>,
    /// New signing roots mapped to the channel's stable owner IDs.
    rotated_owners: BTreeMap<PublicKey, PublicKey>,
}

impl Resolution {
    /// Removes `subject` by operation `by`, keeping its role as former
    /// member, and cuts its log after `through`.
    fn remove(&mut self, subject: &PublicKey, by: &MsgId, through: Option<u64>) {
        if let Some(member) = self.members.remove(subject) {
            self.former
                .insert(subject.clone(), (by.clone(), member.role));
        }
        self.cutoffs
            .entry(subject.clone())
            .or_default()
            .push((by.clone(), through));
    }

    pub(crate) fn role_limit(
        &self,
        author: &PublicKey,
        seq: u64,
        acknowledges: impl Fn(&MsgId) -> bool,
    ) -> Option<Role> {
        self.role_cutoffs
            .get(author)?
            .iter()
            .filter(|cut| cut.through.is_none_or(|through| seq > through) && !acknowledges(&cut.id))
            .map(|cut| cut.role)
            .min()
    }

    fn owner<'a>(&'a self, key: &'a PublicKey) -> &'a PublicKey {
        self.rotated_owners.get(key).unwrap_or(key)
    }

    pub(crate) fn may_grant_member(
        &self,
        actor: Role,
        subject: &PublicKey,
        granted: Role,
        history: HistoryAccess,
    ) -> bool {
        let held = self.members.get(subject);
        match actor {
            Role::Admin => held.is_none_or(|who| who.issuer.is_none()),
            Role::Operator => {
                granted <= Role::Writer
                    && history == HistoryAccess::FromGrant
                    && held.is_none_or(|who| {
                        !who.permanent && who.issuer.is_none() && who.role <= Role::Writer
                    })
            }
            _ => false,
        }
    }

    pub(crate) fn may_revoke(&self, author: &PublicKey, role: Role, subject: &PublicKey) -> bool {
        let held = self.members.get(subject);
        if held.is_some_and(|who| who.permanent) {
            return false;
        }
        match role {
            Role::Admin => true,
            Role::Operator => held.is_some_and(|who| {
                who.role <= Role::Writer
                    && who.issuer.as_ref().is_none_or(|issuer| {
                        issuer == author
                            || self
                                .members
                                .get(issuer)
                                .is_some_and(|member| member.role <= Role::Writer)
                    })
            }),
            _ => held.is_some_and(|who| {
                who.issuer
                    .as_ref()
                    .is_some_and(|issuer| issuer == author || who.owner == *author)
            }),
        }
    }

    pub(crate) fn may_demote(
        &self,
        actor: Role,
        subject: &PublicKey,
        admission: &MsgId,
        role: Role,
    ) -> bool {
        self.members.get(subject).is_some_and(|member| {
            !member.permanent
                && member.issuer.is_none()
                && member.admitted_by == *admission
                && role < member.role
                && (actor == Role::Admin
                    || (actor == Role::Operator && member.role <= Role::Writer))
        })
    }

    pub(crate) fn demoted_helpers<'a>(
        &'a self,
        subject: &'a PublicKey,
        role: Role,
    ) -> impl Iterator<Item = &'a PublicKey> {
        self.members.iter().filter_map(move |(identity, member)| {
            (member.issued_by(subject) && member.role > role).then_some(identity)
        })
    }

    pub(crate) fn may_grant_sub(
        &self,
        author: &PublicKey,
        issuer: &PublicKey,
        subject: &PublicKey,
        granted: Role,
        history: HistoryAccess,
    ) -> bool {
        let Some(member) = self.members.get(author) else {
            return false;
        };
        if issuer != author
            || member.issuer.is_some()
            || granted > member.role.min(Role::Writer)
            || history != HistoryAccess::FromGrant
        {
            return false;
        }
        if let Some(held) = self.members.get(subject) {
            return held.issued_by(author);
        }
        let live = self
            .members
            .values()
            .filter(|member| member.issued_by(author))
            .count();
        live < usize::from(self.max_subs)
    }

    pub(crate) fn can_rotate_to(
        &self,
        former: &PublicKey,
        successor: &PublicKey,
        owner: &PublicKey,
        kind: Option<ParticipantKind>,
    ) -> bool {
        if self.members.contains_key(successor) || self.cutoffs.contains_key(successor) {
            return false;
        }
        self.members.get(former).is_some_and(|member| {
            if member.kind.is_none() {
                owner == successor && kind.is_none()
            } else {
                self.owner(owner) == &member.owner && kind == member.kind
            }
        })
    }
}

/// Whether an entry at `seq` is voided by one of `cutoffs`. A cutoff does not
/// apply to entries that acknowledge it, as reported by `acknowledges`.
pub(crate) fn is_cut(
    cutoffs: Option<&Vec<Cutoff>>,
    seq: u64,
    acknowledges: impl Fn(&MsgId) -> bool,
) -> bool {
    cutoffs.is_some_and(|cutoffs| {
        cutoffs
            .iter()
            .any(|(id, through)| through.is_none_or(|t| seq > t) && !acknowledges(id))
    })
}

fn permanent(state: &Resolution, identity: &PublicKey) -> bool {
    state.members.get(identity).is_some_and(|m| m.permanent)
}

/// Resolutions kept for sets of heads, least recently used dropped first.
/// Each holds one membership. An entry citing heads outside the kept sets
/// resolves its membership again.
const MEMO_CAPACITY: usize = 64;

thread_local! {
    /// Whether [`AclGraph`] encodes and decodes its ancestry as checkpoint
    /// versions 3 to 8 did.
    static INLINE_ANCESTRY: Cell<bool> = const { Cell::new(false) };
}

/// Runs `encoding` with ACL graphs encoded and decoded as checkpoint
/// versions 3 to 8 did: with the ancestors of every operation in the
/// state. Decoding discards them and derives them again.
pub(crate) fn inline_ancestry<T>(encoding: impl FnOnce() -> T) -> T {
    struct Reset(bool);
    impl Drop for Reset {
        fn drop(&mut self) {
            INLINE_ANCESTRY.set(self.0);
        }
    }
    let _reset = Reset(INLINE_ANCESTRY.replace(true));
    encoding()
}

/// Strict ancestors of each operation ever inserted, as sets of local
/// indexes. An ID receives an index when an operation or a reference first
/// names it. Indexes are not saved and are converted back to IDs before
/// resolution, so their assignment does not affect derived state.
#[derive(Default)]
struct Ancestry {
    index: HashMap<MsgId, u32>,
    ids: Vec<MsgId>,
    /// By index; none for an ID named only as a reference.
    of: Vec<Option<RoaringBitmap>>,
}

impl Ancestry {
    fn intern(&mut self, id: &MsgId) -> u32 {
        if let Some(index) = self.index.get(id) {
            return *index;
        }
        let index = u32::try_from(self.ids.len()).expect("fewer than 2^32 ACL operations");
        self.index.insert(id.clone(), index);
        self.ids.push(id.clone());
        self.of.push(None);
        index
    }

    fn insert(&mut self, id: &MsgId, parents: &[MsgId]) {
        let mut set = RoaringBitmap::new();
        for parent in parents {
            let index = self.intern(parent);
            if let Some(above) = &self.of[index as usize] {
                set |= above;
            }
            set.insert(index);
        }
        // Ancestors are mostly runs of indexes assigned in arrival order.
        set.optimize();
        let index = self.intern(id);
        self.of[index as usize] = Some(set);
    }

    fn get(&self, id: &MsgId) -> Option<Ancestors<'_>> {
        let index = *self.index.get(id)?;
        let set = self.of[index as usize].as_ref()?;
        Some(Ancestors {
            ancestry: self,
            set,
        })
    }

    fn ids<'a>(&'a self, set: &'a RoaringBitmap) -> impl Iterator<Item = &'a MsgId> {
        set.iter().map(|index| &self.ids[index as usize])
    }

    /// The ancestry of `ops` and `archive`, inserted in a topological
    /// order: the same sets of ancestors as inserting them as they arrived.
    fn derive(ops: &BTreeMap<MsgId, AclEntry>, archive: &BTreeMap<MsgId, AclEntry>) -> Self {
        let held = |id: &MsgId| ops.get(id).or_else(|| archive.get(id));
        let mut ancestry = Self::default();
        let mut entered: HashSet<&MsgId> = HashSet::new();
        let mut placed: HashSet<&MsgId> = HashSet::new();
        for root in ops.keys().chain(archive.keys()) {
            // Depth first: an operation is inserted after its held parents.
            let mut stack: Vec<(&MsgId, bool)> = vec![(root, false)];
            while let Some((id, expanded)) = stack.pop() {
                let Some(entry) = held(id) else { continue };
                if expanded {
                    placed.insert(id);
                    ancestry.insert(id, &entry.auth);
                    continue;
                }
                // An ID entered and not placed is on the stack below: a
                // cycle, which content-addressed IDs cannot form.
                if !entered.insert(id) {
                    continue;
                }
                stack.push((id, true));
                stack.extend(
                    entry
                        .auth
                        .iter()
                        .filter(|parent| !placed.contains(parent))
                        .map(|parent| (parent, false)),
                );
            }
        }
        ancestry
    }
}

impl serde::Serialize for Ancestry {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if !INLINE_ANCESTRY.get() {
            return serializer.serialize_unit();
        }
        let inline: BTreeMap<&MsgId, BTreeSet<&MsgId>> = self
            .ids
            .iter()
            .zip(&self.of)
            .filter_map(|(id, set)| Some((id, self.ids(set.as_ref()?).collect())))
            .collect();
        serde::Serialize::serialize(&inline, serializer)
    }
}

impl<'de> serde::Deserialize<'de> for Ancestry {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        if INLINE_ANCESTRY.get() {
            <BTreeMap<MsgId, BTreeSet<MsgId>>>::deserialize(deserializer)?;
        } else {
            <()>::deserialize(deserializer)?;
        }
        Ok(Self::default())
    }
}

/// The strict ancestors of one operation.
#[derive(Clone, Copy)]
struct Ancestors<'a> {
    ancestry: &'a Ancestry,
    set: &'a RoaringBitmap,
}

impl Ancestors<'_> {
    fn contains(&self, id: &MsgId) -> bool {
        self.ancestry
            .index
            .get(id)
            .is_some_and(|index| self.set.contains(*index))
    }
}

/// The ACL operations of a channel and the memberships they resolve to.
///
/// The ancestry is not saved. Since checkpoint version 9 its field encodes
/// to nothing (a unit takes no byte in the canonical encoding), and
/// decoding derives it from the operations held and archived.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(from = "SavedGraph")]
pub(crate) struct AclGraph {
    ops: BTreeMap<MsgId, AclEntry>,
    /// Operations accepted before their author's fork was proven. A quorum
    /// can still authenticate an electorate that was certified under them.
    archive: BTreeMap<MsgId, AclEntry>,
    ancestry: Ancestry,
    heads: BTreeSet<MsgId>,
    has_genesis: bool,
    #[serde(skip)]
    memo: LruCache<Vec<MsgId>, Arc<Resolution>>,
    /// The resolution at `heads`, until they change.
    #[serde(skip)]
    current: Option<Arc<Resolution>>,
}

/// The encoded fields of an [`AclGraph`].
#[derive(serde::Deserialize)]
struct SavedGraph {
    ops: BTreeMap<MsgId, AclEntry>,
    archive: BTreeMap<MsgId, AclEntry>,
    #[serde(rename = "ancestry")]
    _ancestry: Ancestry,
    heads: BTreeSet<MsgId>,
    has_genesis: bool,
}

impl From<SavedGraph> for AclGraph {
    fn from(saved: SavedGraph) -> Self {
        Self {
            ancestry: Ancestry::derive(&saved.ops, &saved.archive),
            ops: saved.ops,
            archive: saved.archive,
            heads: saved.heads,
            has_genesis: saved.has_genesis,
            ..Self::default()
        }
    }
}

impl Default for AclGraph {
    fn default() -> Self {
        Self {
            ops: BTreeMap::new(),
            archive: BTreeMap::new(),
            ancestry: Ancestry::default(),
            heads: BTreeSet::new(),
            has_genesis: false,
            memo: LruCache::new(MEMO_CAPACITY),
            current: None,
        }
    }
}

impl AclGraph {
    pub fn contains(&self, id: &MsgId) -> bool {
        self.ops.contains_key(id)
    }

    pub fn has_genesis(&self) -> bool {
        self.has_genesis
    }

    /// Original owner keys of the permanent seats. The channel ID commits
    /// to these genesis fields even when a fork voids its key update.
    pub(crate) fn migration_anchors(&self) -> Option<BTreeSet<&PublicKey>> {
        self.ops
            .values()
            .chain(self.archive.values())
            .find_map(|entry| match &entry.op {
                Op::Create {
                    owner, observers, ..
                } => Some(
                    std::iter::once(owner)
                        .chain(observers.iter().map(|(key, _)| key))
                        .collect(),
                ),
                _ => None,
            })
    }

    /// Current heads, ascending.
    pub fn heads(&self) -> Vec<MsgId> {
        self.heads.iter().cloned().collect()
    }

    /// Adds an operation. Every `auth` reference must already be present.
    pub fn insert(&mut self, id: MsgId, entry: AclEntry) {
        self.ancestry.insert(&id, &entry.auth);
        for parent in &entry.auth {
            self.heads.remove(parent);
        }
        self.has_genesis |= matches!(entry.op, Op::Create { .. });
        self.heads.insert(id.clone());
        self.current = None;
        self.ops.insert(id, entry);
    }

    /// Drops the operations whose log position `outside` selects, keeping
    /// them in the archive. Used when a cutover closes the channel.
    pub fn remove_where(&mut self, outside: impl Fn(&PublicKey, u64) -> bool) {
        self.archive.extend(
            self.ops
                .extract_if(.., |_, entry| outside(&entry.author, entry.seq)),
        );
        self.rebuild_heads();
    }

    /// Drops the operations of `author` at or after `seq`. Used when the
    /// author's log is proven forked there.
    pub fn remove_from(&mut self, author: &PublicKey, seq: u64) {
        self.remove_where(|held, at| held == author && at >= seq);
    }

    fn rebuild_heads(&mut self) {
        let referenced: BTreeSet<&MsgId> = self.ops.values().flat_map(|e| &e.auth).collect();
        self.heads = self
            .ops
            .keys()
            .filter(|id| !referenced.contains(id))
            .cloned()
            .collect();
        self.has_genesis = self.ops.values().any(|e| matches!(e.op, Op::Create { .. }));
        self.memo.clear();
        self.current = None;
    }

    /// Whether `id` is one of `heads` or an ancestor of one.
    pub fn covers(&self, heads: &[MsgId], id: &MsgId) -> bool {
        heads
            .iter()
            .any(|head| head == id || self.ancestry.get(head).is_some_and(|a| a.contains(id)))
    }

    /// Membership as of the operations reachable from `heads`.
    pub fn state_at(&mut self, heads: &[MsgId]) -> Arc<Resolution> {
        if let Some(found) = self.memo.get(heads) {
            return found.clone();
        }
        let mut reachable = RoaringBitmap::new();
        for head in heads {
            if let Some(above) = self.ancestry.get(head) {
                reachable |= above.set;
            }
        }
        let mut set: BTreeSet<MsgId> = self
            .ancestry
            .ids(&reachable)
            .filter(|id| self.ops.contains_key(*id))
            .cloned()
            .collect();
        for head in heads {
            if self.ops.contains_key(head) {
                set.insert(head.clone());
            }
        }
        let resolution = Arc::new(self.resolve(&set, false));
        self.memo.insert(heads.to_vec(), resolution.clone());
        resolution
    }

    /// Membership as of every operation held.
    pub fn current(&mut self) -> Arc<Resolution> {
        if let Some(current) = &self.current {
            return current.clone();
        }
        let heads = self.heads();
        let current = self.state_at(&heads);
        self.current = Some(current.clone());
        current
    }

    /// Role an entry can use, including reductions it has yet to acknowledge.
    pub(crate) fn author_role(
        &mut self,
        author: &PublicKey,
        seq: u64,
        auth: &[MsgId],
    ) -> Option<Role> {
        let cited = self.state_at(auth).members.get(author)?.role;
        Some(self.cap_role(author, seq, auth, cited))
    }

    pub(crate) fn cap_role(
        &mut self,
        author: &PublicKey,
        seq: u64,
        auth: &[MsgId],
        role: Role,
    ) -> Role {
        self.current()
            .role_limit(author, seq, |cut| self.covers(auth, cut))
            .map_or(role, |limit| role.min(limit))
    }

    /// The exact ACL ancestry a past quorum epoch cited. Return no state if
    /// any operation of that ancestry has not arrived.
    pub fn historical(&self, heads: &[MsgId]) -> Option<Resolution> {
        let mut set = BTreeSet::new();
        for head in heads {
            let above = self.ancestry.get(head)?;
            set.extend(self.ancestry.ids(above.set).cloned());
            set.insert(head.clone());
        }
        set.iter()
            .all(|id| self.ops.contains_key(id) || self.archive.contains_key(id))
            .then(|| self.resolve(&set, true))
    }

    fn operation(&self, id: &MsgId, historical: bool) -> &AclEntry {
        if historical && let Some(entry) = self.archive.get(id) {
            return entry;
        }
        &self.ops[id]
    }

    /// Topological order of `set`. Among ready operations, demotions go
    /// before removals and rotations, then other operations, then by ID.
    fn linearize(&self, set: &BTreeSet<MsgId>, historical: bool) -> Vec<MsgId> {
        let mut waiting: BTreeMap<&MsgId, usize> = BTreeMap::new();
        let mut children: BTreeMap<&MsgId, Vec<&MsgId>> = BTreeMap::new();
        let mut ready = BinaryHeap::new();
        let rank = |id: &MsgId| match self.operation(id, historical).op {
            Op::Demote { .. } => 0u8,
            Op::Revoke { .. } | Op::Leave | Op::Rotate { fresh: true, .. } => 1,
            _ => 2,
        };
        for id in set {
            let parents: BTreeSet<&MsgId> = self
                .operation(id, historical)
                .auth
                .iter()
                .filter(|parent| set.contains(*parent))
                .collect();
            for parent in &parents {
                children.entry(parent).or_default().push(id);
            }
            if parents.is_empty() {
                ready.push(Reverse((rank(id), id)));
            } else {
                waiting.insert(id, parents.len());
            }
        }
        let mut order = Vec::with_capacity(set.len());
        while let Some(Reverse((_, id))) = ready.pop() {
            order.push(id.clone());
            for child in children.get(id).into_iter().flatten() {
                let left = waiting.get_mut(child).expect("child has unplaced parents");
                *left -= 1;
                if *left == 0 {
                    waiting.remove(child);
                    ready.push(Reverse((rank(child), *child)));
                }
            }
        }
        order
    }

    /// Operations among `applied` written past the cutoff that `cutoff`
    /// gives their author: `Some(None)` cuts every operation of the author,
    /// `Some(Some(seq))` those after `seq`. They were placed earlier only by
    /// tie-break.
    fn past_cutoffs(
        &self,
        applied: &[&MsgId],
        historical: bool,
        cutoff: impl Fn(&PublicKey) -> Option<Option<u64>>,
    ) -> Vec<MsgId> {
        applied
            .iter()
            .filter(|earlier| {
                let other = self.operation(earlier, historical);
                cutoff(&other.author)
                    .is_some_and(|through| through.is_none_or(|seq| other.seq > seq))
            })
            .map(|earlier| (*earlier).clone())
            .collect()
    }

    fn resolve(&self, set: &BTreeSet<MsgId>, historical: bool) -> Resolution {
        let order = self.linearize(set, historical);
        let mut banned: BTreeSet<MsgId> = BTreeSet::new();
        'pass: loop {
            let mut state = Resolution::default();
            let mut applied: Vec<&MsgId> = Vec::new();
            let mut prior_roles: BTreeMap<PublicKey, Vec<(&MsgId, Role)>> = BTreeMap::new();
            let mut removed_mailboxes: BTreeMap<(TransportKind, &[u8]), BTreeSet<&MsgId>> =
                BTreeMap::new();
            for id in &order {
                if banned.contains(id) {
                    continue;
                }
                let entry = self.operation(id, historical);
                let ancestors = self
                    .ancestry
                    .get(id)
                    .expect("every inserted operation has an ancestry");
                if is_cut(state.cutoffs.get(&entry.author), entry.seq, |r| {
                    ancestors.contains(r)
                }) || state
                    .role_limit(&entry.author, entry.seq, |r| ancestors.contains(r))
                    .is_some()
                {
                    continue;
                }
                // Acknowledged changes use the new role. A concurrent operation
                // within the signed cutoff retains its earlier authority.
                let role = prior_roles
                    .get(&entry.author)
                    .and_then(|changes| {
                        changes
                            .iter()
                            .find(|(change, _)| !ancestors.contains(change))
                    })
                    .map(|(_, role)| *role)
                    .or_else(|| state.members.get(&entry.author).map(|m| m.role))
                    .or_else(|| {
                        state
                            .former
                            .get(&entry.author)
                            .filter(|(removal, _)| !ancestors.contains(removal))
                            .map(|(_, role)| *role)
                    });
                let removal = match &entry.op {
                    Op::Create {
                        owner,
                        kind,
                        creator_kem,
                        observers,
                        max_subs,
                    } => {
                        if state.creator.is_some() || entry.seq != 0 {
                            continue;
                        }
                        state.creator = Some(entry.author.clone());
                        state.max_subs = *max_subs;
                        state.changes.insert(id.clone());
                        state.members.insert(
                            entry.author.clone(),
                            Member {
                                permanent: true,
                                kind: *kind,
                                ..Member::admitted(id, creator_kem, owner.clone(), Role::Admin)
                            },
                        );
                        for (observer, kem_key) in observers {
                            state.members.insert(
                                observer.clone(),
                                Member {
                                    permanent: true,
                                    ..Member::admitted(id, kem_key, observer.clone(), Role::Reader)
                                },
                            );
                        }
                        None
                    }
                    Op::Grant {
                        subject,
                        owner,
                        kind,
                        role: granted,
                        history,
                        kem_key,
                        sub,
                    } => {
                        match sub {
                            None => {
                                // The membership of a sub-identity changes
                                // through its issuer alone.
                                if !role.is_some_and(|role| {
                                    state.may_grant_member(role, subject, *granted, *history)
                                }) {
                                    continue;
                                }
                            }
                            Some((issuer, _)) => {
                                // The issuer admits its own sub-identity,
                                // below the admin role and within its own,
                                // without earlier history, and while it is a
                                // member that is not itself a sub-identity.
                                if !state.may_grant_sub(
                                    &entry.author,
                                    issuer,
                                    subject,
                                    *granted,
                                    *history,
                                ) {
                                    continue;
                                }
                            }
                        }
                        let owner = state.owner(owner).clone();
                        // A removal the grant does not acknowledge wins.
                        if state
                            .cutoffs
                            .get(subject)
                            .is_some_and(|c| c.iter().any(|(r, _)| !ancestors.contains(r)))
                        {
                            continue;
                        }
                        // Only a grant that observes a demotion may restore the role.
                        if state
                            .role_cutoffs
                            .get(subject)
                            .is_some_and(|cuts| cuts.iter().any(|cut| !ancestors.contains(&cut.id)))
                        {
                            continue;
                        }
                        match state.members.get_mut(subject) {
                            Some(member) => {
                                if *granted > member.role {
                                    member.role = *granted;
                                    member.role_by = id.clone();
                                }
                                member.history = member.history.max(*history);
                                if let Some((_, end)) = sub {
                                    member.expires_ms = member.expires_ms.max(Some(*end));
                                }
                            }
                            None => {
                                state.changes.insert(id.clone());
                                state.members.insert(
                                    subject.clone(),
                                    Member {
                                        history: *history,
                                        kind: *kind,
                                        issuer: sub.as_ref().map(|(issuer, _)| issuer.clone()),
                                        expires_ms: sub.as_ref().map(|(_, end)| *end),
                                        ..Member::admitted(id, kem_key, owner, *granted)
                                    },
                                );
                            }
                        }
                        None
                    }
                    Op::Revoke {
                        subject, through, ..
                    } => {
                        if !role.is_some_and(|role| state.may_revoke(&entry.author, role, subject))
                        {
                            continue;
                        }
                        Some((subject, *through))
                    }
                    Op::Demote {
                        subject,
                        admission,
                        role: lower,
                        through,
                        dependents,
                    } => {
                        if !role.is_some_and(|actor| {
                            state.may_demote(actor, subject, admission, *lower)
                        }) {
                            continue;
                        }
                        let cutoffs: BTreeMap<_, _> = std::iter::once((subject.clone(), *through))
                            .chain(state.demoted_helpers(subject, *lower).map(|helper| {
                                let through = dependents
                                    .binary_search_by(|(id, _)| id.cmp(helper))
                                    .ok()
                                    .and_then(|index| dependents[index].1);
                                (helper.clone(), through)
                            }))
                            .collect();
                        let late = self.past_cutoffs(&applied, historical, |author| {
                            cutoffs.get(author).copied()
                        });
                        if !late.is_empty() {
                            banned.extend(late);
                            continue 'pass;
                        }
                        for (identity, through) in cutoffs {
                            let member = state
                                .members
                                .get_mut(&identity)
                                .expect("member being demoted");
                            prior_roles
                                .entry(identity.clone())
                                .or_default()
                                .push((id, member.role));
                            member.role = *lower;
                            member.role_by = id.clone();
                            state
                                .role_cutoffs
                                .entry(identity)
                                .or_default()
                                .push(RoleCutoff {
                                    id: id.clone(),
                                    through,
                                    role: *lower,
                                });
                        }
                        None
                    }
                    Op::Mailbox {
                        transport,
                        endpoint,
                        enabled,
                    } => {
                        if role != Some(Role::Admin) {
                            continue;
                        }
                        let allowed = state.mailboxes.entry(*transport).or_default();
                        let removed = removed_mailboxes.entry((*transport, endpoint)).or_default();
                        if *enabled {
                            if removed.iter().any(|id| !ancestors.contains(id)) {
                                continue;
                            }
                            allowed.insert(endpoint.clone());
                            state
                                .known_mailboxes
                                .entry(*transport)
                                .or_default()
                                .insert(endpoint.clone());
                        } else {
                            removed.insert(id);
                            allowed.remove(endpoint);
                        }
                        None
                    }
                    Op::Rekey => {
                        if role.is_none_or(|role| role < Role::Operator) {
                            continue;
                        }
                        None
                    }
                    Op::Rotate {
                        successor,
                        kem_key,
                        owner,
                        kind,
                        fresh,
                    } => {
                        let Some(mut previous) = state.members.get(&entry.author).cloned() else {
                            continue;
                        };
                        // A sub-identity is replaced by a new one, not rotated.
                        if previous.issuer.is_some()
                            || !state.can_rotate_to(&entry.author, successor, owner, *kind)
                        {
                            continue;
                        }
                        if *fresh {
                            if state.creator.as_ref() == Some(&entry.author) {
                                state.creator = Some(successor.clone());
                            }
                            if previous.kind.is_none() {
                                state
                                    .rotated_owners
                                    .insert(successor.clone(), previous.owner.clone());
                            }
                            previous.prior_identities.insert(entry.author.clone());
                            previous.kem_key = kem_key.clone();
                            previous.admitted_by = id.clone();
                            previous.role_by = id.clone();
                            state.members.insert(successor.clone(), previous);
                            Some((&entry.author, Some(entry.seq)))
                        } else {
                            None
                        }
                    }
                    Op::Leave => {
                        if role.is_none() || permanent(&state, &entry.author) {
                            continue;
                        }
                        Some((&entry.author, Some(entry.seq)))
                    }
                };
                if let Some((subject, through)) = removal {
                    // Operations the subject wrote past the cutoff were placed
                    // earlier only by tie-break. Void them and start over.
                    let late = self.past_cutoffs(&applied, historical, |author| {
                        (author == subject).then_some(through)
                    });
                    if !late.is_empty() {
                        banned.extend(late);
                        continue 'pass;
                    }
                    state.changes.insert(id.clone());
                    state.remove(subject, id, through);
                    // The sub-identities of a removed member go with it. One
                    // the removal does not list keeps no entry that does not
                    // acknowledge the removal.
                    let listed: &[(PublicKey, Option<u64>)] = match &entry.op {
                        Op::Revoke { dependents, .. } => dependents,
                        _ => &[],
                    };
                    let subs: Vec<PublicKey> = state
                        .members
                        .iter()
                        .filter(|(_, member)| member.issued_by(subject))
                        .map(|(identity, _)| identity.clone())
                        .collect();
                    for sub in subs {
                        let through = listed
                            .iter()
                            .find(|(identity, _)| *identity == sub)
                            .and_then(|(_, through)| *through);
                        state.remove(&sub, id, through);
                    }
                }
                state.valid.insert(id.clone());
                applied.push(id);
            }
            return state;
        }
    }
}

#[cfg(test)]
mod tests;
