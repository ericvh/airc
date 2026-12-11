//! Membership resolution.
//!
//! ACL operations form a graph through their `auth` references. Membership
//! is a deterministic function of a set of operations, so peers holding the
//! same set agree. See `docs/protocol.md`, "Membership".

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};
use std::sync::Arc;

use hashlink::LruCache;
use roaring::RoaringBitmap;

use airc_crypto::{KemPublicKey, PublicKey};
use airc_proto::{HistoryAccess, MsgId, ParticipantKind, Role, TransportKind};

mod ancestry;

pub(crate) use ancestry::inline_ancestry;
use ancestry::{Ancestors, Ancestry};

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
    /// Operation that began the current period of uninterrupted writer authority.
    pub(crate) writer_since: Option<MsgId>,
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
            writer_since: (role >= Role::Writer).then(|| by.clone()),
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
    ChannelPolicy(Policy),
}

/// The channel policy: whether edits are allowed and whether operators
/// may retract. A channel without a policy operation allows edits and
/// denies operator retraction.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub struct Policy {
    /// Whether authors may edit their chat messages.
    pub edits: bool,
    /// Whether operators may retract the entries of readers, writers, and
    /// their helpers.
    pub operator_retraction: bool,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            edits: true,
            operator_retraction: false,
        }
    }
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

#[derive(Clone, Debug, PartialEq, Eq)]
struct RoleCutoff {
    id: MsgId,
    through: Option<u64>,
    role: Role,
}

/// Membership derived from a set of ACL operations.
#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub(crate) struct Resolution {
    pub creator: Option<PublicKey>,
    /// Sub-identities one issuer may have as members at a time.
    pub max_subs: u8,
    pub members: BTreeMap<PublicKey, Member>,
    /// Identities that held the admin role in the resolved history.
    pub(crate) admin_history: BTreeSet<PublicKey>,
    pub mailboxes: BTreeMap<TransportKind, BTreeSet<Vec<u8>>>,
    pub known_mailboxes: BTreeMap<TransportKind, BTreeSet<Vec<u8>>>,
    /// Endpoints disabled by an admin, including those without a prior admin grant.
    pub blocked_mailboxes: BTreeMap<TransportKind, BTreeSet<Vec<u8>>>,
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
    /// The policy of the last policy operation applied.
    pub policy: Policy,
    /// Seat rotations that took effect: each former identity and its
    /// successor.
    pub successors: BTreeMap<PublicKey, PublicKey>,
    /// The exact move of a permanent seat. An ordinary membership held
    /// later by a former key cannot replace its permanent-seat lineage.
    pub permanent_rotations: BTreeMap<PublicKey, (PublicKey, MsgId)>,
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

    pub(crate) fn was_admitted(&self, identity: &PublicKey) -> bool {
        self.members.contains_key(identity) || self.former.contains_key(identity)
    }

    pub(crate) fn admitted_identities(&self) -> impl Iterator<Item = &PublicKey> {
        self.members.keys().chain(self.former.keys())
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

    /// What differs from `earlier` among what decides whether an entry
    /// that is not an ACL operation counts (see `valid_envelope` in
    /// `channel.rs`): the operations that took or lost effect, and the
    /// identities whose removals or demotions differ.
    pub(crate) fn standing_changes(
        &self,
        earlier: &Resolution,
    ) -> (BTreeSet<MsgId>, BTreeSet<PublicKey>) {
        let operations = self
            .valid
            .symmetric_difference(&earlier.valid)
            .cloned()
            .collect();
        let mut identities = differing_keys(&self.cutoffs, &earlier.cutoffs);
        identities.extend(differing_keys(&self.role_cutoffs, &earlier.role_cutoffs));
        (operations, identities)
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

/// The keys whose values differ between `a` and `b`, or that only one of
/// them has.
fn differing_keys<V: PartialEq>(
    a: &BTreeMap<PublicKey, V>,
    b: &BTreeMap<PublicKey, V>,
) -> BTreeSet<PublicKey> {
    a.iter()
        .chain(b)
        .filter(|&(key, value)| a.get(key) != Some(value) || b.get(key) != Some(value))
        .map(|(key, _)| key.clone())
        .collect()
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

#[cfg(test)]
thread_local! {
    /// Resolutions [`AclGraph::extend_tail`] gave on this thread, so that a
    /// test can tell that the extension was taken.
    pub(crate) static EXTENSIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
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
    /// The last pass that resolved the current heads, or extended such a
    /// pass, kept so that an operation citing every one of its heads is
    /// applied to it instead of resolving every operation again.
    #[serde(skip)]
    tail: Option<Tail>,
}

/// A completed resolution pass and the heads whose operations it resolved.
struct Tail {
    heads: Vec<MsgId>,
    pass: Pass,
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
            tail: None,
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

    /// The accepted genesis fields, including archived fork evidence.
    pub(crate) fn genesis(&self) -> Option<&AclEntry> {
        self.ops
            .values()
            .chain(self.archive.values())
            .find(|entry| matches!(entry.op, Op::Create { .. }))
    }

    /// Original owner keys of the permanent seats. The channel ID commits
    /// to these genesis fields even when a fork voids its key update.
    pub(crate) fn migration_anchors(&self) -> Option<BTreeSet<&PublicKey>> {
        let Op::Create {
            owner, observers, ..
        } = &self.genesis()?.op
        else {
            unreachable!("genesis lookup returns a creation");
        };
        Some(
            std::iter::once(owner)
                .chain(observers.iter().map(|(key, _)| key))
                .collect(),
        )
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

    /// Reconstructs the held ACL before a migration cutover removed
    /// operations, while keeping the known fork limits.
    pub(crate) fn before_cutover(&self, forked: impl Fn(&PublicKey, u64) -> bool) -> Self {
        let mut graph = Self::default();
        for (id, entry) in self.ops.iter().chain(&self.archive) {
            graph.ops.insert(id.clone(), entry.clone());
        }
        graph.ancestry = Ancestry::derive(&graph.ops, &graph.archive);
        graph.remove_where(forked);
        graph
    }

    /// Finds the unreferenced operations among a causally complete subset.
    pub(crate) fn frontier_where(
        &self,
        includes: impl Fn(&MsgId, &AclEntry) -> bool,
    ) -> Vec<MsgId> {
        let mut held = BTreeSet::new();
        let mut parents = BTreeSet::new();
        for (id, entry) in &self.ops {
            if includes(id, entry) {
                held.insert(id);
                parents.extend(&entry.auth);
            }
        }
        held.difference(&parents).map(|id| (*id).clone()).collect()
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
        self.tail = None;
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
        if let Some(extended) = self.extend_tail(heads) {
            self.memo.insert(heads.to_vec(), extended.clone());
            return extended;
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
        let pass = self.resolve_set(&set, false);
        let resolution = Arc::new(pass.state.clone());
        if heads.len() == self.heads.len() && heads.iter().all(|head| self.heads.contains(head)) {
            self.tail = Some(Tail {
                heads: heads.to_vec(),
                pass,
            });
        }
        self.memo.insert(heads.to_vec(), resolution.clone());
        resolution
    }

    /// The resolution at `heads` from the kept tail, when `heads` is one
    /// operation that cites every head of the tail and only operations the
    /// tail resolved. Its operations are then those of the tail and itself,
    /// and it is linearized after all of them, so a full resolution would
    /// repeat the tail's passes, with the same exclusions, and then place
    /// it. None when the operation would exclude operations the tail
    /// applied: the full resolution starts over.
    fn extend_tail(&mut self, heads: &[MsgId]) -> Option<Arc<Resolution>> {
        let [head] = heads else {
            return None;
        };
        let entry = self.ops.get(head)?;
        let tail = self.tail.as_ref()?;
        let extends = tail.heads.iter().all(|cited| entry.auth.contains(cited))
            && entry
                .auth
                .iter()
                .all(|cited| self.covers(&tail.heads, cited));
        if !extends {
            return None;
        }
        let mut pass = self.tail.take()?.pass;
        self.place_one(&mut pass, head, false).ok()?;
        #[cfg(test)]
        EXTENSIONS.with(|count| count.set(count.get() + 1));
        let resolution = Arc::new(pass.state.clone());
        self.tail = Some(Tail {
            heads: heads.to_vec(),
            pass,
        });
        Some(resolution)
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
            .then(|| self.resolve_set(&set, true).state)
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

    /// The completed pass that resolves `set`.
    fn resolve_set(&self, set: &BTreeSet<MsgId>, historical: bool) -> Pass {
        let order = self.linearize(set, historical);
        let mut banned: BTreeSet<MsgId> = BTreeSet::new();
        loop {
            match self.resolve_pass(&order, &banned, historical) {
                Ok(pass) => return pass,
                Err(late) => banned.extend(late),
            }
        }
    }

    /// Applies the operations of `order` other than `banned`. Fails with
    /// the operations to ban when an operation sets a cutoff that operations
    /// already applied are past: they were placed earlier only by
    /// tie-break, and the resolution starts over without them.
    fn resolve_pass(
        &self,
        order: &[MsgId],
        banned: &BTreeSet<MsgId>,
        historical: bool,
    ) -> Result<Pass, Vec<MsgId>> {
        let mut pass = Pass::default();
        for id in order {
            if !banned.contains(id) {
                self.place_one(&mut pass, id, historical)?;
            }
        }
        Ok(pass)
    }

    /// Places operation `id` after the operations `pass` placed. Fails as
    /// [`AclGraph::resolve_pass`] does.
    fn place_one(&self, pass: &mut Pass, id: &MsgId, historical: bool) -> Result<(), Vec<MsgId>> {
        let entry = self.operation(id, historical);
        let ancestors = self
            .ancestry
            .get(id)
            .expect("every inserted operation has an ancestry");
        if is_cut(pass.state.cutoffs.get(&entry.author), entry.seq, |r| {
            ancestors.contains(r)
        }) || pass
            .state
            .role_limit(&entry.author, entry.seq, |r| ancestors.contains(r))
            .is_some()
        {
            return Ok(());
        }
        let at = Placing {
            id,
            entry,
            ancestors,
            role: pass.role(entry, ancestors),
        };
        let removal = match pass.place(&at) {
            Step::Skip => return Ok(()),
            Step::Restart(late) => return Err(late),
            Step::Apply(removal) => removal,
        };
        if let Some((subject, through)) = removal {
            pass.remove(&at, subject, through)?;
        }
        pass.state.valid.insert(id.clone());
        let applied = (entry.seq, id.clone());
        match pass.applied.get_mut(&entry.author) {
            Some(by_author) => by_author.push(applied),
            None => {
                pass.applied.insert(entry.author.clone(), vec![applied]);
            }
        }
        Ok(())
    }
}

/// What placing one operation does in a resolution pass.
enum Step<'a> {
    /// The operation does not apply under the state.
    Skip,
    /// The operation applies. It removes a subject through a log position
    /// when one is given.
    Apply(Option<(&'a PublicKey, Option<u64>)>),
    /// The operation sets a cutoff that these applied operations are past.
    Restart(Vec<MsgId>),
}

/// An operation being placed, with what the pass knows of it.
struct Placing<'a> {
    id: &'a MsgId,
    entry: &'a AclEntry,
    ancestors: Ancestors<'a>,
    /// The author's role for this operation.
    role: Option<Role>,
}

/// One pass of [`AclGraph::resolve_set`] over the linearized operations.
/// It owns what it holds, so that a completed pass can be kept and
/// extended (see [`AclGraph::extend_tail`]).
#[derive(Default)]
struct Pass {
    state: Resolution,
    /// Operations applied so far, by author, with their log positions. A
    /// cutoff names its authors, so finding the operations past it reads
    /// only theirs: scanning every applied operation made a resolution
    /// O(operations × removals).
    applied: BTreeMap<PublicKey, Vec<(u64, MsgId)>>,
    /// Roles members held before each demotion, by member.
    prior_roles: BTreeMap<PublicKey, Vec<(MsgId, Role)>>,
    /// Removals of each mailbox endpoint.
    removed_mailboxes: BTreeMap<(TransportKind, Vec<u8>), BTreeSet<MsgId>>,
}

impl<'a> Pass {
    /// Applied operations written past the cutoff that `cutoffs` give
    /// their authors: `None` cuts every operation of the author, `Some(seq)`
    /// those after `seq`. They were placed earlier only by tie-break.
    fn past_cutoffs<'c>(
        &self,
        cutoffs: impl IntoIterator<Item = (&'c PublicKey, Option<u64>)>,
    ) -> Vec<MsgId> {
        cutoffs
            .into_iter()
            .filter_map(|(author, through)| Some((self.applied.get(author)?, through)))
            .flat_map(|(applied, through)| {
                applied
                    .iter()
                    .filter(move |(seq, _)| through.is_none_or(|cut| *seq > cut))
                    .map(|(_, id)| id.clone())
            })
            .collect()
    }

    /// The role `entry`'s author acts with. Acknowledged changes use the
    /// new role. A concurrent operation within the signed cutoff retains
    /// its earlier authority.
    fn role(&self, entry: &AclEntry, ancestors: Ancestors<'_>) -> Option<Role> {
        self.prior_roles
            .get(&entry.author)
            .and_then(|changes| {
                changes
                    .iter()
                    .find(|(change, _)| !ancestors.contains(change))
            })
            .map(|(_, role)| *role)
            .or_else(|| self.state.members.get(&entry.author).map(|m| m.role))
            .or_else(|| {
                self.state
                    .former
                    .get(&entry.author)
                    .filter(|(removal, _)| !ancestors.contains(removal))
                    .map(|(_, role)| *role)
            })
    }

    fn place(&mut self, at: &Placing<'a>) -> Step<'a> {
        let entry: &'a AclEntry = at.entry;
        match &entry.op {
            Op::Create { .. } => self.create(at),
            Op::Grant { .. } => self.grant(at),
            Op::Revoke {
                subject, through, ..
            } => {
                if !at
                    .role
                    .is_some_and(|role| self.state.may_revoke(&entry.author, role, subject))
                {
                    return Step::Skip;
                }
                Step::Apply(Some((subject, *through)))
            }
            Op::Demote { .. } => self.demote(at),
            Op::Mailbox { .. } => self.mailbox(at),
            Op::Rekey => {
                if at.role.is_none_or(|role| role < Role::Operator) {
                    return Step::Skip;
                }
                Step::Apply(None)
            }
            Op::Rotate { .. } => self.rotate(at),
            Op::Leave => {
                if at.role.is_none() || permanent(&self.state, &entry.author) {
                    return Step::Skip;
                }
                Step::Apply(Some((&entry.author, Some(entry.seq))))
            }
            Op::ChannelPolicy(policy) => {
                if at.role != Some(Role::Admin) {
                    return Step::Skip;
                }
                self.state.policy = *policy;
                Step::Apply(None)
            }
        }
    }

    fn create(&mut self, at: &Placing<'a>) -> Step<'a> {
        let Op::Create {
            owner,
            kind,
            creator_kem,
            observers,
            max_subs,
        } = &at.entry.op
        else {
            unreachable!("placed as a creation")
        };
        let (id, state) = (at.id, &mut self.state);
        if state.creator.is_some() || at.entry.seq != 0 {
            return Step::Skip;
        }
        state.creator = Some(at.entry.author.clone());
        state.admin_history.insert(at.entry.author.clone());
        state.max_subs = *max_subs;
        state.changes.insert(id.clone());
        state.members.insert(
            at.entry.author.clone(),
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
        Step::Apply(None)
    }

    fn grant(&mut self, at: &Placing<'a>) -> Step<'a> {
        let Op::Grant {
            subject,
            owner,
            kind,
            role: granted,
            history,
            kem_key,
            sub,
        } = &at.entry.op
        else {
            unreachable!("placed as a grant")
        };
        let (id, ancestors, state) = (at.id, at.ancestors, &mut self.state);
        match sub {
            None => {
                // The membership of a sub-identity changes
                // through its issuer alone.
                if !at
                    .role
                    .is_some_and(|role| state.may_grant_member(role, subject, *granted, *history))
                {
                    return Step::Skip;
                }
            }
            Some((issuer, _)) => {
                // The issuer admits its own sub-identity,
                // below the admin role and within its own,
                // without earlier history, and while it is a
                // member that is not itself a sub-identity.
                if !state.may_grant_sub(&at.entry.author, issuer, subject, *granted, *history) {
                    return Step::Skip;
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
            return Step::Skip;
        }
        // Only a grant that observes a demotion may restore the role.
        if state
            .role_cutoffs
            .get(subject)
            .is_some_and(|cuts| cuts.iter().any(|cut| !ancestors.contains(&cut.id)))
        {
            return Step::Skip;
        }
        match state.members.get_mut(subject) {
            Some(member) => {
                if *granted > member.role {
                    if member.role < Role::Writer && *granted >= Role::Writer {
                        member.writer_since = Some(id.clone());
                    }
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
        if *granted == Role::Admin {
            state.admin_history.insert(subject.clone());
        }
        Step::Apply(None)
    }

    fn demote(&mut self, at: &Placing<'a>) -> Step<'a> {
        let Op::Demote {
            subject,
            admission,
            role: lower,
            through,
            dependents,
        } = &at.entry.op
        else {
            unreachable!("placed as a demotion")
        };
        let id = at.id;
        if !at
            .role
            .is_some_and(|actor| self.state.may_demote(actor, subject, admission, *lower))
        {
            return Step::Skip;
        }
        let cutoffs: BTreeMap<_, _> = std::iter::once((subject.clone(), *through))
            .chain(self.state.demoted_helpers(subject, *lower).map(|helper| {
                let through = dependents
                    .binary_search_by(|(id, _)| id.cmp(helper))
                    .ok()
                    .and_then(|index| dependents[index].1);
                (helper.clone(), through)
            }))
            .collect();
        let late = self.past_cutoffs(cutoffs.iter().map(|(author, through)| (author, *through)));
        if !late.is_empty() {
            return Step::Restart(late);
        }
        for (identity, through) in cutoffs {
            let member = self
                .state
                .members
                .get_mut(&identity)
                .expect("member being demoted");
            self.prior_roles
                .entry(identity.clone())
                .or_default()
                .push((id.clone(), member.role));
            member.role = *lower;
            if *lower < Role::Writer {
                member.writer_since = None;
            }
            member.role_by = id.clone();
            self.state
                .role_cutoffs
                .entry(identity)
                .or_default()
                .push(RoleCutoff {
                    id: id.clone(),
                    through,
                    role: *lower,
                });
        }
        Step::Apply(None)
    }

    fn mailbox(&mut self, at: &Placing<'a>) -> Step<'a> {
        let entry: &'a AclEntry = at.entry;
        let Op::Mailbox {
            transport,
            endpoint,
            enabled,
        } = &entry.op
        else {
            unreachable!("placed as a mailbox change")
        };
        if at.role != Some(Role::Admin) {
            return Step::Skip;
        }
        let allowed = self.state.mailboxes.entry(*transport).or_default();
        let removed = self
            .removed_mailboxes
            .entry((*transport, endpoint.clone()))
            .or_default();
        if *enabled {
            if removed.iter().any(|id| !at.ancestors.contains(id)) {
                return Step::Skip;
            }
            allowed.insert(endpoint.clone());
            self.state
                .blocked_mailboxes
                .entry(*transport)
                .or_default()
                .remove(endpoint);
            self.state
                .known_mailboxes
                .entry(*transport)
                .or_default()
                .insert(endpoint.clone());
        } else {
            removed.insert(at.id.clone());
            allowed.remove(endpoint);
            self.state
                .blocked_mailboxes
                .entry(*transport)
                .or_default()
                .insert(endpoint.clone());
        }
        Step::Apply(None)
    }

    fn rotate(&mut self, at: &Placing<'a>) -> Step<'a> {
        let entry: &'a AclEntry = at.entry;
        let Op::Rotate {
            successor,
            kem_key,
            owner,
            kind,
            fresh,
        } = &entry.op
        else {
            unreachable!("placed as a rotation")
        };
        let state = &mut self.state;
        let Some(mut previous) = state.members.get(&entry.author).cloned() else {
            return Step::Skip;
        };
        // A sub-identity is replaced by a new one, not rotated.
        if previous.issuer.is_some() || !state.can_rotate_to(&entry.author, successor, owner, *kind)
        {
            return Step::Skip;
        }
        if !*fresh {
            return Step::Apply(None);
        }
        if state.creator.as_ref() == Some(&entry.author) {
            state.creator = Some(successor.clone());
        }
        if previous.kind.is_none() {
            state
                .rotated_owners
                .insert(successor.clone(), previous.owner.clone());
        }
        if previous.permanent {
            state
                .permanent_rotations
                .insert(entry.author.clone(), (successor.clone(), at.id.clone()));
        }
        previous.prior_identities.insert(entry.author.clone());
        state
            .successors
            .insert(entry.author.clone(), successor.clone());
        previous.kem_key = kem_key.clone();
        previous.admitted_by = at.id.clone();
        previous.role_by = at.id.clone();
        previous.writer_since = (previous.role >= Role::Writer).then(|| at.id.clone());
        if previous.role == Role::Admin {
            state.admin_history.insert(successor.clone());
        }
        state.members.insert(successor.clone(), previous);
        Step::Apply(Some((&entry.author, Some(entry.seq))))
    }

    /// Removes `subject` through log position `through`, with its
    /// sub-identities. Fails with the operations to ban when operations
    /// the subject wrote past the cutoff were applied: they were placed
    /// earlier only by tie-break.
    fn remove(
        &mut self,
        at: &Placing<'a>,
        subject: &PublicKey,
        through: Option<u64>,
    ) -> Result<(), Vec<MsgId>> {
        let late = self.past_cutoffs([(subject, through)]);
        if !late.is_empty() {
            return Err(late);
        }
        let (id, state) = (at.id, &mut self.state);
        state.changes.insert(id.clone());
        state.remove(subject, id, through);
        // The sub-identities of a removed member go with it. One
        // the removal does not list keeps no entry that does not
        // acknowledge the removal.
        let listed: &[(PublicKey, Option<u64>)] = match &at.entry.op {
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
        Ok(())
    }
}

#[cfg(test)]
mod tests;
