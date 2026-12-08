use super::*;
use crate::testing::{id, key};
use airc_crypto::SuiteId;

fn kem(n: u8) -> KemPublicKey {
    KemPublicKey::new(SuiteId(1), vec![n])
}

fn grant(subject: u8, role: Role) -> Op {
    Op::Grant {
        subject: key(subject),
        owner: key(subject),
        kind: None,
        role,
        history: HistoryAccess::Full,
        kem_key: kem(subject),
        sub: None,
    }
}

fn create() -> Op {
    Op::Create {
        owner: key(A),
        kind: None,
        creator_kem: kem(A),
        observers: Vec::new(),
        max_subs: 2,
    }
}

/// Genesis naming key 7 as observer.
fn watched() -> Op {
    Op::Create {
        owner: key(A),
        kind: None,
        creator_kem: kem(A),
        observers: vec![(key(7), kem(7))],
        max_subs: 2,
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
fn an_operator_cannot_remove_a_member_after_their_promotion() {
    let revoke = || Op::Revoke {
        subject: key(C),
        through: None,
        dependents: Vec::new(),
    };
    let base = [
        (10, A, 0, &[][..], create()),
        (11, A, 1, &[10], grant(B, Role::Operator)),
        (12, A, 2, &[11], grant(C, Role::Writer)),
        (13, A, 3, &[12], grant(C, Role::Admin)),
    ];
    let mut acknowledged = base.to_vec();
    acknowledged.push((14, B, 0, &[13], revoke()));
    let mut resolved = graph(&acknowledged);
    assert_eq!(resolved.current().members[&key(C)].role, Role::Admin);
    assert!(!resolved.current().valid.contains(&id(14)));

    let mut concurrent = base.to_vec();
    concurrent.push((14, B, 0, &[12], revoke()));
    let mut resolved = graph(&concurrent);
    assert!(!resolved.current().members.contains_key(&key(C)));
    assert!(resolved.current().valid.contains(&id(14)));
    assert!(!resolved.current().valid.contains(&id(13)));
}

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
                dependents: Vec::new(),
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
fn demotion_wins_over_late_authority_and_concurrent_promotion_in_any_arrival_order() {
    let mut prefix = vec![
        (10, A, 0, &[][..], create()),
        (11, A, 1, &[10][..], grant(B, Role::Admin)),
        (12, A, 2, &[11][..], grant(C, Role::Admin)),
    ];
    // The signed cutoff includes B's earlier admission of 8, even when that
    // admission arrives after the demotion.
    let operations = [
        (13, B, 0, &[12][..], grant(8, Role::Writer)),
        (14, B, 1, &[13][..], grant(9, Role::Reader)),
        (15, C, 0, &[12][..], grant(B, Role::Admin)),
        (
            16,
            A,
            3,
            &[12][..],
            Op::Demote {
                subject: key(B),
                admission: id(11),
                role: Role::Reader,
                through: Some(0),
                dependents: Vec::new(),
            },
        ),
    ];
    let baseline = prefix.clone();
    for order in [[0, 1, 2, 3], [3, 2, 0, 1], [2, 0, 3, 1]] {
        prefix.clone_from(&baseline);
        prefix.extend(order.map(|index| operations[index].clone()));
        let state = graph(&prefix).current();
        assert_eq!(state.members[&key(B)].role, Role::Reader);
        assert!(state.members.contains_key(&key(8)));
        assert!(!state.members.contains_key(&key(9)));
        assert!(state.valid.contains(&id(13)));
        assert!(!state.valid.contains(&id(14)) && !state.valid.contains(&id(15)));
    }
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
                dependents: Vec::new(),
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
                dependents: Vec::new(),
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
                dependents: Vec::new(),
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
                dependents: Vec::new(),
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
                dependents: Vec::new(),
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
                dependents: Vec::new(),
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
    assert!(observer.permanent && !state.valid.contains(&id(11)) && !state.valid.contains(&id(12)));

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

fn sub_grant(subject: u8, issuer: u8, role: Role, end: u64) -> Op {
    Op::Grant {
        subject: key(subject),
        owner: key(issuer),
        kind: Some(ParticipantKind::Agent),
        role,
        history: HistoryAccess::FromGrant,
        kem_key: kem(subject),
        sub: Some((key(issuer), end)),
    }
}

const S: u8 = 20;

#[test]
fn a_member_admits_renews_and_removes_its_own_sub_identities_within_the_limits() {
    let mut g = graph(&[
        (10, A, 0, &[], create()),
        (11, A, 1, &[10], grant(B, Role::Writer)),
        (12, A, 2, &[11], grant(C, Role::Reader)),
        (13, B, 0, &[12], sub_grant(S, B, Role::Writer, 100)),
        // Renewal: the later end counts, whatever the order.
        (14, B, 1, &[13], sub_grant(S, B, Role::Writer, 300)),
        (15, B, 2, &[14], sub_grant(S, B, Role::Writer, 200)),
        // Admin role, a role above the issuer's, another issuer's
        // sub-delegation, an admin's ordinary grant for a
        // sub-identity, and a sub-identity as issuer.
        (16, B, 3, &[15], sub_grant(21, B, Role::Admin, 100)),
        (17, C, 0, &[16], sub_grant(22, C, Role::Writer, 100)),
        (18, A, 3, &[17], sub_grant(23, B, Role::Reader, 100)),
        (19, A, 4, &[18], grant(S, Role::Admin)),
        (30, S, 0, &[19], sub_grant(24, S, Role::Reader, 100)),
        (31, B, 4, &[30], sub_grant(25, B, Role::Reader, 100)),
        // Over the count of 2.
        (32, B, 5, &[31], sub_grant(26, B, Role::Reader, 100)),
    ]);
    let state = g.current();
    let sub = &state.members[&key(S)];
    assert_eq!(
        (
            sub.role,
            sub.history,
            &sub.issuer,
            sub.expires_ms,
            &sub.owner
        ),
        (
            Role::Writer,
            HistoryAccess::FromGrant,
            &Some(key(B)),
            Some(300),
            &key(B)
        )
    );
    assert!(state.members.contains_key(&key(25)));
    for refused in [21, 22, 23, 24, 26] {
        assert!(!state.members.contains_key(&key(refused)), "{refused}");
    }

    // C did not issue it; B did.
    let revoke = |subject: u8| Op::Revoke {
        subject: key(subject),
        through: Some(0),
        dependents: Vec::new(),
    };
    let mut g = graph(&[
        (10, A, 0, &[], create()),
        (11, A, 1, &[10], grant(B, Role::Writer)),
        (12, A, 2, &[11], grant(C, Role::Writer)),
        (13, B, 0, &[12], sub_grant(S, B, Role::Writer, 100)),
        (14, C, 0, &[13], revoke(S)),
    ]);
    assert!(g.current().members.contains_key(&key(S)));
    g.insert(
        id(15),
        AclEntry {
            author: key(B),
            seq: 1,
            auth: vec![id(14)],
            op: revoke(S),
        },
    );
    let state = g.current();
    assert!(!state.members.contains_key(&key(S)) && state.valid.contains(&id(15)));
    // The place is free again.
    g.insert(
        id(16),
        AclEntry {
            author: key(B),
            seq: 2,
            auth: vec![id(15)],
            op: sub_grant(21, B, Role::Reader, 100),
        },
    );
    assert!(g.current().members.contains_key(&key(21)));
}

#[test]
fn removing_an_issuer_removes_its_sub_identities_in_any_arrival_order() {
    let base: Vec<(u8, u8, u64, &[u8], Op)> = vec![
        (10, A, 0, &[], create()),
        (11, A, 1, &[10], grant(B, Role::Writer)),
        (12, B, 0, &[11], sub_grant(S, B, Role::Writer, 100)),
    ];
    // Concurrent: the removal of B naming S, and two more admissions by
    // B, one at the cutoff and one past it.
    let concurrent: Vec<(u8, u8, u64, &[u8], Op)> = vec![
        (
            13,
            A,
            2,
            &[12],
            Op::Revoke {
                subject: key(B),
                through: Some(1),
                dependents: vec![(key(S), Some(4))],
            },
        ),
        (14, B, 1, &[12], sub_grant(21, B, Role::Reader, 100)),
        (15, B, 2, &[14], sub_grant(22, B, Role::Reader, 100)),
        (16, B, 3, &[13, 15], sub_grant(23, B, Role::Reader, 100)),
    ];
    let orders: [&[usize]; 3] = [&[0, 1, 2, 3], &[1, 0, 2, 3], &[1, 2, 0, 3]];
    let mut states = Vec::new();
    for order in orders {
        let mut ops = base.clone();
        ops.extend(order.iter().map(|i| concurrent[*i].clone()));
        states.push(graph(&ops).current());
    }
    for state in &states {
        assert_eq!(state, &states[0]);
    }
    let state = &states[0];
    for gone in [B, S, 21, 22, 23] {
        assert!(!state.members.contains_key(&key(gone)), "{gone}");
    }
    assert!(state.members.contains_key(&key(A)));
    // The listed sub-identity keeps its entries up to its cutoff. An
    // admission the removal does not acknowledge is not counted, even
    // at the issuer's cutoff: the issuer is no member when it is placed.
    assert_eq!(state.cutoffs[&key(S)], vec![(id(13), Some(4))]);
    assert!(!state.cutoffs.contains_key(&key(21)));
    assert!(!state.valid.contains(&id(14)) && !state.valid.contains(&id(15)));
}

mod ancestry {
    use super::*;
    use airc_proto::{decode_strict, encode};
    use proptest::prelude::*;

    /// Operation `n` of a random graph: the genesis, then grants by the
    /// creator that cite the earlier operations `parents` selects.
    fn operation(n: u8, parents: u32) -> (u8, AclEntry) {
        let auth: Vec<MsgId> = (0..n)
            .filter(|parent| parents & (1 << parent) != 0 || *parent + 1 == n)
            .map(id)
            .collect();
        let op = if n == 0 {
            create()
        } else {
            grant(20 + n, Role::Writer)
        };
        let entry = AclEntry {
            author: key(A),
            seq: u64::from(n),
            auth,
            op,
        };
        (n, entry)
    }

    /// Inserts `ops` in a topological order that `picks` chooses.
    fn arrive(ops: &[(u8, AclEntry)], picks: &[usize]) -> AclGraph {
        let mut graph = AclGraph::default();
        let mut waiting: Vec<&(u8, AclEntry)> = ops.iter().collect();
        let mut picks = picks.iter().cycle();
        while !waiting.is_empty() {
            let ready: Vec<usize> = (0..waiting.len())
                .filter(|i| {
                    waiting[*i]
                        .1
                        .auth
                        .iter()
                        .all(|parent| graph.contains(parent))
                })
                .collect();
            let chosen = ready[picks.next().unwrap_or(&0) % ready.len()];
            let (n, entry) = waiting.remove(chosen);
            graph.insert(id(*n), entry.clone());
        }
        graph
    }

    /// Strict ancestors by walking the references.
    fn reference(ops: &[(u8, AclEntry)], of: u8) -> BTreeSet<MsgId> {
        let mut found = BTreeSet::new();
        let mut stack = ops[usize::from(of)].1.auth.clone();
        while let Some(next) = stack.pop() {
            if found.insert(next.clone()) {
                let n = ops.iter().find(|(n, _)| id(*n) == next).unwrap();
                stack.extend(n.1.auth.iter().cloned());
            }
        }
        found
    }

    fn assert_same(ops: &[(u8, AclEntry)], left: &mut AclGraph, right: &mut AclGraph) {
        let ids: Vec<MsgId> = ops.iter().map(|(n, _)| id(*n)).collect();
        assert_eq!(left.heads(), right.heads());
        for (n, head) in ids.iter().enumerate() {
            let above = reference(ops, n as u8);
            for other in &ids {
                let covered = head == other || above.contains(other);
                assert_eq!(left.covers(std::slice::from_ref(head), other), covered);
                assert_eq!(right.covers(std::slice::from_ref(head), other), covered);
            }
            let heads = [head.clone()];
            assert_eq!(left.state_at(&heads), right.state_at(&heads));
            assert_eq!(left.historical(&heads), right.historical(&heads));
        }
        assert_eq!(left.current(), right.current());
    }

    proptest! {
        /// The ancestry derived when a graph is decoded answers as the one
        /// built while operations arrived, whatever their order, before
        /// and after a removal moves operations to the archive.
        #[test]
        fn derived_ancestry_matches_arrival(
            parents in prop::collection::vec(any::<u32>(), 1..20),
            first in prop::collection::vec(0usize..20, 1..20),
            second in prop::collection::vec(0usize..20, 1..20),
            cut in 1u64..24,
        ) {
            let ops: Vec<(u8, AclEntry)> = parents
                .iter()
                .enumerate()
                .map(|(n, mask)| operation(n as u8, *mask))
                .collect();
            let mut graph = arrive(&ops, &first);
            let mut other = arrive(&ops, &second);
            assert_same(&ops, &mut graph, &mut other);
            let bytes = encode(&graph).unwrap();
            let mut decoded: AclGraph = decode_strict(&bytes).unwrap();
            assert_same(&ops, &mut graph, &mut decoded);
            let inline = inline_ancestry(|| encode(&graph)).unwrap();
            prop_assert!(inline.len() >= bytes.len());
            let mut earlier: AclGraph = inline_ancestry(|| decode_strict(&inline)).unwrap();
            assert_same(&ops, &mut graph, &mut earlier);
            prop_assert_eq!(encode(&earlier).unwrap(), bytes);

            graph.remove_where(|_, seq| seq >= cut);
            let mut decoded: AclGraph = decode_strict(&encode(&graph).unwrap()).unwrap();
            assert_same(&ops, &mut graph, &mut decoded);
        }
    }
}
