//! Membership resolution.
//!
//! ACL operations form a graph through their `auth` references. Membership
//! is a deterministic function of a set of operations, so peers holding the
//! same set agree. See `docs/protocol.md`, "Membership".

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};
use std::sync::Arc;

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
    /// Operation that admitted the member.
    pub(crate) admitted_by: MsgId,
    /// Operation that last raised the member's role.
    pub(crate) role_by: MsgId,
    /// Earlier keys of this same seat, for history delivery.
    prior_identities: BTreeSet<PublicKey>,
}

impl Member {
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
    },
    Grant {
        subject: PublicKey,
        owner: PublicKey,
        kind: Option<ParticipantKind>,
        role: Role,
        history: HistoryAccess,
        kem_key: KemPublicKey,
    },
    Revoke {
        subject: PublicKey,
        through: Option<u64>,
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
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct AclEntry {
    pub author: PublicKey,
    pub seq: u64,
    pub auth: Vec<MsgId>,
    pub op: Op,
}

/// Removal of a subject: the operation and the last log position it leaves
/// valid.
pub(crate) type Cutoff = (MsgId, Option<u64>);

/// Membership derived from a set of ACL operations.
#[derive(Default, Debug, PartialEq, Eq)]
pub(crate) struct Resolution {
    pub creator: Option<PublicKey>,
    pub members: BTreeMap<PublicKey, Member>,
    pub mailboxes: BTreeMap<TransportKind, BTreeSet<Vec<u8>>>,
    pub known_mailboxes: BTreeMap<TransportKind, BTreeSet<Vec<u8>>>,
    /// Effective removals, per subject.
    pub cutoffs: BTreeMap<PublicKey, Vec<Cutoff>>,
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
    fn owner<'a>(&'a self, key: &'a PublicKey) -> &'a PublicKey {
        self.rotated_owners.get(key).unwrap_or(key)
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

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct AclGraph {
    ops: BTreeMap<MsgId, AclEntry>,
    /// Operations accepted before their author's fork was proven. A quorum
    /// can still authenticate an electorate that was certified under them.
    archive: BTreeMap<MsgId, AclEntry>,
    /// Strict ancestors of each operation ever inserted.
    ancestors: BTreeMap<MsgId, BTreeSet<MsgId>>,
    heads: BTreeSet<MsgId>,
    has_genesis: bool,
    #[serde(skip)]
    memo: BTreeMap<Vec<MsgId>, Arc<Resolution>>,
}

impl AclGraph {
    pub fn contains(&self, id: &MsgId) -> bool {
        self.ops.contains_key(id)
    }

    pub fn has_genesis(&self) -> bool {
        self.has_genesis
    }

    /// Current heads, ascending.
    pub fn heads(&self) -> Vec<MsgId> {
        self.heads.iter().cloned().collect()
    }

    /// Adds an operation. Every `auth` reference must already be present.
    pub fn insert(&mut self, id: MsgId, entry: AclEntry) {
        let mut ancestors = BTreeSet::new();
        for parent in &entry.auth {
            if let Some(above) = self.ancestors.get(parent) {
                ancestors.extend(above.iter().cloned());
            }
            ancestors.insert(parent.clone());
            self.heads.remove(parent);
        }
        self.has_genesis |= matches!(entry.op, Op::Create { .. });
        self.ancestors.insert(id.clone(), ancestors);
        self.heads.insert(id.clone());
        self.ops.insert(id, entry);
    }

    /// Drops the operations of `author` at or after `seq`. Used when the
    /// author's log is proven forked there.
    pub fn remove_from(&mut self, author: &PublicKey, seq: u64) {
        self.archive.extend(
            self.ops
                .extract_if(.., |_, entry| entry.author == *author && entry.seq >= seq),
        );
        let referenced: BTreeSet<&MsgId> = self.ops.values().flat_map(|e| &e.auth).collect();
        self.heads = self
            .ops
            .keys()
            .filter(|id| !referenced.contains(id))
            .cloned()
            .collect();
        self.has_genesis = self.ops.values().any(|e| matches!(e.op, Op::Create { .. }));
        self.memo.clear();
    }

    /// Whether `id` is one of `heads` or an ancestor of one.
    pub fn covers(&self, heads: &[MsgId], id: &MsgId) -> bool {
        heads
            .iter()
            .any(|head| head == id || self.ancestors.get(head).is_some_and(|a| a.contains(id)))
    }

    /// Membership as of the operations reachable from `heads`.
    pub fn state_at(&mut self, heads: &[MsgId]) -> Arc<Resolution> {
        if let Some(found) = self.memo.get(heads) {
            return found.clone();
        }
        let mut set = BTreeSet::new();
        for head in heads {
            if let Some(above) = self.ancestors.get(head) {
                set.extend(above.iter().filter(|id| self.ops.contains_key(id)).cloned());
            }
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
        let heads = self.heads();
        self.state_at(&heads)
    }

    /// The exact ACL ancestry a past quorum epoch cited. Return no state if
    /// any operation of that ancestry has not arrived.
    pub fn historical(&self, heads: &[MsgId]) -> Option<Resolution> {
        let mut set = BTreeSet::new();
        for head in heads {
            set.extend(self.ancestors.get(head)?.iter().cloned());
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

    /// Topological order of `set`. Among operations whose predecessors are
    /// all placed, removals go first, then the lower ID.
    fn linearize(&self, set: &BTreeSet<MsgId>, historical: bool) -> Vec<MsgId> {
        let mut waiting: BTreeMap<&MsgId, usize> = BTreeMap::new();
        let mut children: BTreeMap<&MsgId, Vec<&MsgId>> = BTreeMap::new();
        let mut ready = BinaryHeap::new();
        let rank = |id: &MsgId| match self.operation(id, historical).op {
            Op::Revoke { .. } | Op::Leave | Op::Rotate { fresh: true, .. } => 0u8,
            _ => 1,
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

    fn resolve(&self, set: &BTreeSet<MsgId>, historical: bool) -> Resolution {
        let order = self.linearize(set, historical);
        let mut banned: BTreeSet<MsgId> = BTreeSet::new();
        'pass: loop {
            let mut state = Resolution::default();
            let mut applied: Vec<&MsgId> = Vec::new();
            let mut removed_mailboxes: BTreeMap<(TransportKind, &[u8]), BTreeSet<&MsgId>> =
                BTreeMap::new();
            for id in &order {
                if banned.contains(id) {
                    continue;
                }
                let entry = self.operation(id, historical);
                let ancestors = &self.ancestors[id];
                if is_cut(state.cutoffs.get(&entry.author), entry.seq, |r| {
                    ancestors.contains(r)
                }) {
                    continue;
                }
                // An operation at or before the cutoff of a removal it does not
                // acknowledge keeps the role its author held until then.
                let role = state
                    .members
                    .get(&entry.author)
                    .map(|m| m.role)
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
                    } => {
                        if state.creator.is_some() || entry.seq != 0 {
                            continue;
                        }
                        state.creator = Some(entry.author.clone());
                        state.changes.insert(id.clone());
                        state.members.insert(
                            entry.author.clone(),
                            Member {
                                role: Role::Admin,
                                history: HistoryAccess::Full,
                                kem_key: creator_kem.clone(),
                                owner: owner.clone(),
                                permanent: true,
                                kind: *kind,
                                admitted_by: id.clone(),
                                role_by: id.clone(),
                                prior_identities: BTreeSet::new(),
                            },
                        );
                        for (observer, kem_key) in observers {
                            state.members.insert(
                                observer.clone(),
                                Member {
                                    role: Role::Reader,
                                    history: HistoryAccess::Full,
                                    kem_key: kem_key.clone(),
                                    owner: observer.clone(),
                                    permanent: true,
                                    kind: None,
                                    admitted_by: id.clone(),
                                    role_by: id.clone(),
                                    prior_identities: BTreeSet::new(),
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
                    } => {
                        if role != Some(Role::Admin) {
                            continue;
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
                        match state.members.get_mut(subject) {
                            Some(member) => {
                                if *granted > member.role {
                                    member.role = *granted;
                                    member.role_by = id.clone();
                                }
                                member.history = member.history.max(*history);
                            }
                            None => {
                                state.changes.insert(id.clone());
                                state.members.insert(
                                    subject.clone(),
                                    Member {
                                        role: *granted,
                                        history: *history,
                                        kem_key: kem_key.clone(),
                                        owner,
                                        permanent: false,
                                        kind: *kind,
                                        admitted_by: id.clone(),
                                        role_by: id.clone(),
                                        prior_identities: BTreeSet::new(),
                                    },
                                );
                            }
                        }
                        None
                    }
                    Op::Revoke { subject, through } => {
                        if role != Some(Role::Admin) || permanent(&state, subject) {
                            continue;
                        }
                        Some((subject, *through))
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
                        if role != Some(Role::Admin) {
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
                        if !state.can_rotate_to(&entry.author, successor, owner, *kind) {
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
                    let late: Vec<MsgId> = applied
                        .iter()
                        .filter(|earlier| {
                            let other = self.operation(earlier, historical);
                            other.author == *subject && through.is_none_or(|t| other.seq > t)
                        })
                        .map(|earlier| (*earlier).clone())
                        .collect();
                    if !late.is_empty() {
                        banned.extend(late);
                        continue 'pass;
                    }
                    state.changes.insert(id.clone());
                    if let Some(member) = state.members.remove(subject) {
                        state
                            .former
                            .insert(subject.clone(), (id.clone(), member.role));
                    }
                    state
                        .cutoffs
                        .entry(subject.clone())
                        .or_default()
                        .push((id.clone(), through));
                }
                state.valid.insert(id.clone());
                applied.push(id);
            }
            return state;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use airc_crypto::{Digest, SuiteId};

    fn key(n: u8) -> PublicKey {
        PublicKey::new(SuiteId(1), vec![n])
    }

    fn kem(n: u8) -> KemPublicKey {
        KemPublicKey::new(SuiteId(1), vec![n])
    }

    fn id(n: u8) -> MsgId {
        MsgId(Digest::new(SuiteId(1), vec![n]))
    }

    fn grant(subject: u8, role: Role) -> Op {
        Op::Grant {
            subject: key(subject),
            owner: key(subject),
            kind: None,
            role,
            history: HistoryAccess::Full,
            kem_key: kem(subject),
        }
    }

    fn create() -> Op {
        Op::Create {
            owner: key(A),
            kind: None,
            creator_kem: kem(A),
            observers: Vec::new(),
        }
    }

    /// Genesis naming key 7 as observer.
    fn watched() -> Op {
        Op::Create {
            owner: key(A),
            kind: None,
            creator_kem: kem(A),
            observers: vec![(key(7), kem(7))],
        }
    }

    fn graph(ops: &[(u8, u8, u64, &[u8], Op)]) -> AclGraph {
        let mut graph = AclGraph::default();
        for (n, author, seq, auth, op) in ops {
            graph.insert(
                id(*n),
                AclEntry {
                    author: key(*author),
                    seq: *seq,
                    auth: auth.iter().map(|a| id(*a)).collect(),
                    op: op.clone(),
                },
            );
        }
        graph
    }

    const A: u8 = 1;
    const B: u8 = 2;
    const C: u8 = 3;

    #[test]
    fn revoke_beats_a_concurrent_grant_by_the_revoked_admin() {
        // B's grant of C has the lower ID and so sorts before the revoke's
        // predecessor; it is voided when the revoke takes effect.
        let mut g = graph(&[
            (10, A, 0, &[], create()),
            (11, A, 1, &[10], grant(B, Role::Admin)),
            (12, B, 0, &[11], grant(C, Role::Writer)),
            (13, A, 2, &[11], grant(9, Role::Reader)),
            (
                14,
                A,
                3,
                &[13],
                Op::Revoke {
                    subject: key(B),
                    through: None,
                },
            ),
        ]);
        let state = g.current();
        assert!(!state.members.contains_key(&key(B)));
        assert!(!state.members.contains_key(&key(C)));
        assert!(state.members.contains_key(&key(9)));
        assert!(!state.valid.contains(&id(12)));
    }

    #[test]
    fn operations_up_to_the_cutoff_survive_a_revoke() {
        let mut g = graph(&[
            (10, A, 0, &[], create()),
            (11, A, 1, &[10], grant(B, Role::Admin)),
            (12, B, 0, &[11], grant(C, Role::Writer)),
            (
                14,
                A,
                2,
                &[11],
                Op::Revoke {
                    subject: key(B),
                    through: Some(0),
                },
            ),
        ]);
        let state = g.current();
        assert!(!state.members.contains_key(&key(B)));
        assert!(state.members.contains_key(&key(C)));
    }

    #[test]
    fn mutual_revocation_has_one_winner_and_the_creator_is_immune() {
        let mut g = graph(&[
            (10, A, 0, &[], create()),
            (11, A, 1, &[10], grant(B, Role::Admin)),
            (12, A, 2, &[11], grant(C, Role::Admin)),
            (
                20,
                B,
                0,
                &[12],
                Op::Revoke {
                    subject: key(C),
                    through: None,
                },
            ),
            (
                21,
                C,
                0,
                &[12],
                Op::Revoke {
                    subject: key(B),
                    through: None,
                },
            ),
            (
                22,
                B,
                1,
                &[20],
                Op::Revoke {
                    subject: key(A),
                    through: None,
                },
            ),
        ]);
        let state = g.current();
        assert!(state.members.contains_key(&key(A)));
        assert!(state.members.contains_key(&key(B)));
        assert!(!state.members.contains_key(&key(C)));
    }

    #[test]
    fn regrant_after_revoke_restores_membership() {
        let mut g = graph(&[
            (10, A, 0, &[], create()),
            (11, A, 1, &[10], grant(B, Role::Writer)),
            (
                12,
                A,
                2,
                &[11],
                Op::Revoke {
                    subject: key(B),
                    through: None,
                },
            ),
            (13, A, 3, &[12], grant(B, Role::Reader)),
        ]);
        assert_eq!(g.current().members[&key(B)].role, Role::Reader);
        assert!(!g.state_at(&[id(12)]).members.contains_key(&key(B)));
        assert_eq!(g.state_at(&[id(11)]).members[&key(B)].role, Role::Writer);
    }

    #[test]
    fn observers_are_permanent_readers_whose_role_can_be_raised() {
        let mut g = graph(&[
            (10, A, 0, &[], watched()),
            (
                11,
                A,
                1,
                &[10],
                Op::Revoke {
                    subject: key(7),
                    through: None,
                },
            ),
            (12, 7, 0, &[11], Op::Leave),
        ]);
        let state = g.current();
        let observer = &state.members[&key(7)];
        assert_eq!(
            (observer.role, observer.history),
            (Role::Reader, HistoryAccess::Full)
        );
        assert!(
            observer.permanent && !state.valid.contains(&id(11)) && !state.valid.contains(&id(12))
        );

        let mut g = graph(&[
            (10, A, 0, &[], watched()),
            (11, A, 1, &[10], grant(7, Role::Writer)),
        ]);
        let observer = &g.current().members[&key(7)];
        assert!(observer.role == Role::Writer && observer.permanent);
    }

    #[test]
    fn grants_raise_and_never_lower() {
        let mut g = graph(&[
            (10, A, 0, &[], create()),
            (11, A, 1, &[10], grant(B, Role::Writer)),
            (12, A, 2, &[11], grant(B, Role::Reader)),
        ]);
        assert_eq!(g.current().members[&key(B)].role, Role::Writer);
    }

    #[test]
    fn non_admins_cannot_grant() {
        let mut g = graph(&[
            (10, A, 0, &[], create()),
            (11, A, 1, &[10], grant(B, Role::Writer)),
            (12, B, 0, &[11], grant(C, Role::Writer)),
        ]);
        assert!(!g.current().members.contains_key(&key(C)));
    }
}
