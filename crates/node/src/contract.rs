//! Coordination contracts: evaluation of contract entries into derived
//! state.
//!
//! A contract's leases are decided by its arbiter's log. An author's log
//! is totally ordered and fork-evident, so the arbiter's grants,
//! extensions, and ends are a sequence every reader applies in the same
//! order. Entries of the arbiter that break the contract's rules are
//! skipped by every reader alike. Evaluation stops where the arbiter's
//! log, or an entry it refers to, is not yet held or readable, so two
//! readers differ only in how far they have got.

use std::collections::{BTreeMap, BTreeSet};

use airc_crypto::PublicKey;
use airc_proto::{
    ContractOp, Declaration, EndReason, EntryRef, MsgId, ParticipantKind, Principal, Role,
};

/// A valid contract entry as a reader holds it.
#[derive(Clone, Debug)]
pub(crate) struct Move {
    pub id: MsgId,
    pub author: PublicKey,
    pub seq: u64,
    pub timestamp_ms: u64,
    pub role: Role,
    pub op: ContractOp,
}

/// What a reader holds of an entry a move refers to.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Known {
    /// Not held, or held without the key to read it.
    Not,
    /// Readable or known to be invalid.
    Settled,
}

/// A lease of a token.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Lease {
    /// The arbiter's grant.
    pub grant: MsgId,
    /// The request granted.
    pub request: MsgId,
    /// The holder.
    pub holder: PublicKey,
    /// Fencing counter: the arbiter's signed log position plus one.
    /// A guarded resource refuses counters below one it has accepted.
    pub counter: u64,
    /// When the lease ends by the arbiter's clock unless extended.
    pub deadline_ms: u64,
    /// Extensions so far.
    pub extensions: u32,
    /// The holder's renewal the arbiter has not answered.
    pub renewal: Option<MsgId>,
    /// Set when the holder, or an admin, has released the lease and the
    /// arbiter has not ended it yet.
    pub released: Option<EndReason>,
}

/// A request not yet granted.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Waiting {
    /// The request.
    pub request: MsgId,
    /// Its author.
    pub identity: PublicKey,
}

/// State of one token.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Token {
    /// Fencing counter of the latest valid grant, or zero if none.
    pub counter: u64,
    /// Current leases, oldest grant first. Final: they are in the
    /// arbiter's log.
    pub leases: Vec<Lease>,
    /// Requests waiting, by ID. The arbiter grants in its local receipt order.
    pub waiting: Vec<Waiting>,
}

/// Derived state of a contract.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Contract {
    /// The contract: the ID of its declaration.
    pub id: MsgId,
    /// Who declared it.
    pub declared_by: PublicKey,
    /// Owner accountable for the declarer under the cited membership.
    pub declared_owner: PublicKey,
    /// Kind asserted by the declarer's owner, if recorded.
    pub declared_kind: Option<ParticipantKind>,
    /// Its parameters.
    pub declaration: Declaration,
    /// False while part of the arbiter's log, or an entry it refers to,
    /// is not held: the state is then that of an earlier point.
    pub complete: bool,
    /// Whether the arbiter is a member. Without it nothing is granted.
    pub arbiter_present: bool,
    /// Tokens that have a lease or a waiting request, by name.
    pub tokens: BTreeMap<String, Token>,
}

/// The arbiter's contract entries in log order, and whether the reader
/// holds and can read the log to its end.
pub(crate) type ArbiterLog = (Vec<Move>, bool);

pub(crate) struct ResolveEvents<'a> {
    pub known: &'a dyn Fn(&EntryRef) -> Known,
    pub arbiter_present: bool,
    pub ended: &'a mut dyn FnMut(&MsgId, &Lease, EndReason),
}

/// Evaluates one contract.
///
/// `moves` are the valid contract entries the reader can read. `log` is the
/// arbiter's. `known` says what the reader holds of an entry.
pub(crate) fn resolve(
    declared: &Move,
    principal: Principal,
    declaration: &Declaration,
    moves: &[Move],
    log: &ArbiterLog,
    events: ResolveEvents<'_>,
) -> Contract {
    let id = &declared.id;
    let mine = |op: &ContractOp| op.contract() == Some(id);
    // Requests, releases, and renewals, whoever wrote them.
    let mut requests: BTreeMap<&MsgId, (&Move, &str)> = BTreeMap::new();
    let mut releases: BTreeMap<&MsgId, Vec<&Move>> = BTreeMap::new();
    let mut renewals: Vec<(&Move, &MsgId)> = Vec::new();
    for entry in moves.iter().filter(|entry| mine(&entry.op)) {
        match &entry.op {
            ContractOp::Request { token, .. } => {
                requests.insert(&entry.id, (entry, token));
            }
            ContractOp::Release { request, .. } => {
                releases.entry(request).or_default().push(entry);
            }
            ContractOp::Renew { grant, .. } => renewals.push((entry, grant)),
            _ => {}
        }
    }

    let mut tokens: BTreeMap<String, Token> = BTreeMap::new();
    let mut granted: BTreeSet<&MsgId> = BTreeSet::new();
    let mut answered: BTreeSet<&MsgId> = BTreeSet::new();
    let mut complete = log.1;
    for entry in log.0.iter().filter(|entry| mine(&entry.op)) {
        match &entry.op {
            ContractOp::Grant { request, .. } => {
                let Some((asked, token)) = requests.get(&request.id) else {
                    if (events.known)(request) == Known::Not {
                        complete = false;
                        break;
                    }
                    continue;
                };
                if asked.author != request.author || asked.seq != request.seq {
                    continue;
                }
                let state = tokens.entry((*token).to_owned()).or_default();
                if granted.contains(&request.id)
                    || state.leases.len() >= usize::from(declaration.slots)
                    || state
                        .leases
                        .iter()
                        .any(|lease| lease.holder == asked.author)
                {
                    continue;
                }
                granted.insert(&request.id);
                state.counter = entry.seq + 1;
                state.leases.push(Lease {
                    grant: entry.id.clone(),
                    request: request.id.clone(),
                    holder: asked.author.clone(),
                    counter: state.counter,
                    deadline_ms: entry.timestamp_ms.saturating_add(declaration.lease_ms),
                    extensions: 0,
                    renewal: None,
                    released: None,
                });
            }
            ContractOp::Extend { grant, renew, .. } => {
                let Some(lease) = tokens
                    .values_mut()
                    .flat_map(|token| &mut token.leases)
                    .find(|lease| lease.grant == *grant)
                else {
                    continue;
                };
                let asked = renewals.iter().any(|(asked, of)| {
                    asked.id == renew.id
                        && asked.author == lease.holder
                        && asked.author == renew.author
                        && asked.seq == renew.seq
                        && *of == grant
                });
                if !asked {
                    if (events.known)(renew) == Known::Not {
                        complete = false;
                        break;
                    }
                    continue;
                }
                // A lease past its deadline by the arbiter's clock is over.
                if entry.timestamp_ms >= lease.deadline_ms || !answered.insert(&renew.id) {
                    continue;
                }
                let deadline = entry.timestamp_ms.saturating_add(declaration.lease_ms);
                if deadline > lease.deadline_ms {
                    lease.deadline_ms = deadline;
                    lease.extensions += 1;
                }
            }
            ContractOp::End { grant, reason, .. } => {
                for token in tokens.values_mut() {
                    if let Some(position) =
                        token.leases.iter().position(|lease| lease.grant == *grant)
                    {
                        let lease = token.leases.remove(position);
                        (events.ended)(&entry.id, &lease, *reason);
                        break;
                    }
                }
            }
            _ => {}
        }
    }

    for token in tokens.values_mut() {
        for lease in &mut token.leases {
            lease.renewal = renewals
                .iter()
                .filter(|(entry, of)| {
                    entry.author == lease.holder
                        && **of == lease.grant
                        && !answered.contains(&entry.id)
                })
                .map(|(entry, _)| &entry.id)
                .min()
                .cloned();
            lease.released = releases.get(&lease.request).and_then(|entries| {
                if entries.iter().any(|entry| entry.author == lease.holder) {
                    Some(EndReason::Released)
                } else if entries.iter().any(|entry| entry.role >= Role::Operator) {
                    Some(EndReason::Forced)
                } else {
                    None
                }
            });
        }
    }
    for (request, (asked, token)) in requests {
        let withdrawn = releases.get(request).is_some_and(|entries| {
            entries
                .iter()
                .any(|entry| entry.author == asked.author || entry.role == Role::Admin)
        });
        if granted.contains(request) || withdrawn {
            continue;
        }
        tokens
            .entry(token.to_owned())
            .or_default()
            .waiting
            .push(Waiting {
                request: request.clone(),
                identity: asked.author.clone(),
            });
    }
    tokens.retain(|_, token| {
        !token.leases.is_empty() || !token.waiting.is_empty() || token.counter > 0
    });
    Contract {
        id: id.clone(),
        declared_by: declared.author.clone(),
        declared_owner: principal.owner,
        declared_kind: principal.kind,
        declaration: declaration.clone(),
        complete,
        arbiter_present: events.arbiter_present,
        tokens,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use airc_crypto::{Digest, SuiteId};

    fn id(n: u8) -> MsgId {
        MsgId(Digest::new(SuiteId(1), vec![n]))
    }

    fn key(n: u8) -> PublicKey {
        PublicKey::new(SuiteId(1), vec![n])
    }

    const ARBITER: u8 = 100;

    fn entry(n: u8, author: u8, at: u64, op: ContractOp) -> Move {
        Move {
            id: id(n),
            author: key(author),
            seq: u64::from(n),
            timestamp_ms: at,
            role: if author == 9 {
                Role::Admin
            } else {
                Role::Writer
            },
            op,
        }
    }

    fn request(n: u8, author: u8) -> Move {
        let op = ContractOp::Request {
            contract: id(0),
            token: "lock".into(),
        };
        entry(n, author, 0, op)
    }

    fn reference(n: u8, author: u8) -> EntryRef {
        EntryRef {
            id: id(n),
            author: key(author),
            seq: u64::from(n),
        }
    }

    fn grant(n: u8, at: u64, request: u8) -> Move {
        let op = ContractOp::Grant {
            contract: id(0),
            request: reference(request, request),
        };
        entry(n, ARBITER, at, op)
    }

    fn end(n: u8, grant: u8) -> Move {
        let op = ContractOp::End {
            contract: id(0),
            grant: id(grant),
            reason: EndReason::Expired,
        };
        entry(n, ARBITER, 0, op)
    }

    fn run(slots: u16, moves: &[Move], log: Vec<Move>, held: &[u8]) -> Contract {
        let declaration = Declaration {
            name: "c".into(),
            arbiter: key(ARBITER),
            slots,
            lease_ms: 1000,
            margin_ms: 100,
        };
        let known = |wanted: &EntryRef| {
            if moves.iter().any(|m| m.id == wanted.id) || held.iter().any(|n| id(*n) == wanted.id) {
                Known::Settled
            } else {
                Known::Not
            }
        };
        resolve(
            &entry(0, 1, 0, ContractOp::Declare(declaration.clone())),
            Principal {
                owner: key(1),
                kind: None,
                sub: None,
            },
            &declaration,
            moves,
            &(log, true),
            ResolveEvents {
                known: &known,
                arbiter_present: true,
                ended: &mut |_, _, _| {},
            },
        )
    }

    #[test]
    fn a_token_has_no_more_leases_than_slots() {
        let moves = [request(1, 1), request(2, 2), request(3, 3)];
        // The arbiter grants all three; the second and third break the rule.
        let log = vec![grant(11, 0, 1), grant(12, 0, 2), grant(13, 0, 3)];
        let state = run(1, &moves, log.clone(), &[]);
        let token = &state.tokens["lock"];
        assert_eq!(token.leases.len(), 1);
        assert_eq!(
            (token.leases[0].holder.clone(), token.counter),
            (key(1), 12)
        );
        assert_eq!(token.waiting.len(), 2);

        let token = &run(2, &moves, log, &[]).tokens["lock"];
        let holders: Vec<_> = token
            .leases
            .iter()
            .map(|l| (l.holder.clone(), l.counter))
            .collect();
        assert_eq!(holders, [(key(1), 12), (key(2), 13)]);
        assert_eq!(token.waiting[0].identity, key(3));
    }

    #[test]
    fn an_end_frees_the_slot_and_the_counter_keeps_rising() {
        let moves = [request(1, 1), request(2, 2), request(3, 1)];
        let log = vec![
            grant(11, 0, 1),
            end(12, 11),
            grant(13, 5, 2),
            grant(14, 6, 1),
            grant(15, 7, 1),
        ];
        let token = &run(1, &moves, log, &[]).tokens["lock"];
        // A request is granted once, and a second grant waits for an end.
        assert_eq!(token.leases.len(), 1);
        assert_eq!(
            (token.leases[0].holder.clone(), token.leases[0].counter),
            (key(2), 14)
        );
        assert_eq!(token.leases[0].deadline_ms, 1005);
        assert_eq!(token.waiting.len(), 1);
    }

    #[test]
    fn an_extension_needs_the_holders_renewal_before_the_deadline() {
        let renew = |n: u8, author: u8| {
            let op = ContractOp::Renew {
                contract: id(0),
                grant: id(11),
            };
            entry(n, author, 0, op)
        };
        let extend = |n: u8, at: u64, renew: u8| {
            let op = ContractOp::Extend {
                contract: id(0),
                grant: id(11),
                renew: reference(renew, if renew == 3 { 2 } else { 1 }),
            };
            entry(n, ARBITER, at, op)
        };
        let moves = [request(1, 1), renew(2, 1), renew(3, 2), renew(4, 1)];
        // By the holder: counts once. By another: does not. Late: does not.
        let log = vec![
            grant(11, 0, 1),
            extend(12, 500, 2),
            extend(13, 600, 2),
            extend(14, 700, 3),
        ];
        let lease = run(1, &moves, log, &[]).tokens["lock"].leases[0].clone();
        assert_eq!((lease.deadline_ms, lease.extensions), (1500, 1));
        assert_eq!(lease.renewal, Some(id(4)));
        let log = vec![grant(11, 0, 1), extend(12, 1000, 2)];
        let lease = run(1, &moves, log, &[]).tokens["lock"].leases[0].clone();
        assert_eq!((lease.deadline_ms, lease.extensions), (1000, 0));
    }

    #[test]
    fn evaluation_stops_at_an_entry_not_held() {
        let moves = [request(1, 1)];
        // The grant of a request this reader lacks hides what follows it.
        let log = vec![grant(11, 0, 1), end(12, 11), grant(13, 0, 2), end(14, 13)];
        let state = run(1, &moves, log.clone(), &[]);
        assert!(!state.complete);
        assert_eq!(state.tokens["lock"].leases.len(), 0);
        assert_eq!(state.tokens["lock"].counter, 12);
        // Held, and no request of this contract: skipped by everyone.
        let state = run(1, &moves, log, &[2]);
        assert!(state.complete);
        assert_eq!(state.tokens["lock"].counter, 12);
    }

    #[test]
    fn invalidating_an_earlier_request_keeps_the_next_grants_fence() {
        let first = request(1, 1);
        let second = request(2, 2);
        let log = vec![grant(11, 100, 1), end(12, 11), grant(13, 200, 2)];
        let before = run(1, &[first, second.clone()], log.clone(), &[]);
        let after = run(1, &[second], log, &[1]);
        assert!(after.complete);
        assert_eq!(before.tokens["lock"], after.tokens["lock"]);
    }

    #[test]
    fn a_regressing_arbiter_clock_does_not_shorten_a_lease() {
        let renewal = entry(
            2,
            1,
            50,
            ContractOp::Renew {
                contract: id(0),
                grant: id(11),
            },
        );
        let extension = entry(
            12,
            ARBITER,
            50,
            ContractOp::Extend {
                contract: id(0),
                grant: id(11),
                renew: reference(2, 1),
            },
        );
        let result = run(
            1,
            &[request(1, 1), renewal],
            vec![grant(11, 100, 1), extension],
            &[],
        );
        let lease = &result.tokens["lock"].leases[0];
        assert_eq!((lease.deadline_ms, lease.extensions), (1100, 0));
    }

    #[test]
    fn releases_withdraw_requests_and_mark_leases() {
        let release = |n: u8, author: u8, request: u8| {
            let op = ContractOp::Release {
                contract: id(0),
                request: id(request),
            };
            entry(n, author, 0, op)
        };
        let moves = [
            request(1, 1),
            request(2, 2),
            request(3, 3),
            request(4, 4),
            release(5, 1, 1),
            release(6, 3, 2),
            release(7, 3, 3),
            release(8, 9, 4),
        ];
        let state = run(1, &moves, vec![grant(11, 0, 1)], &[]);
        let token = &state.tokens["lock"];
        assert_eq!(token.leases[0].released, Some(EndReason::Released));
        // Another member's release does nothing; an admin's withdraws.
        let waiting: Vec<_> = token.waiting.iter().map(|w| w.identity.clone()).collect();
        assert_eq!(waiting, [key(2)]);
        let state = run(
            1,
            &[request(1, 1), release(8, 9, 1)],
            vec![grant(11, 0, 1)],
            &[],
        );
        assert_eq!(
            state.tokens["lock"].leases[0].released,
            Some(EndReason::Forced)
        );
    }

    mod properties {
        use super::*;
        use proptest::prelude::*;

        /// A non-arbiter move: a request, release, or renewal by one of
        /// four identities, referring to small entry numbers.
        fn member_move() -> impl Strategy<Value = (u8, u8, u8)> {
            (0u8..3, 1u8..5, 0u8..40)
        }

        /// An arbiter move: grant, extend, or end, referring likewise.
        fn arbiter_move() -> impl Strategy<Value = (u8, u8, u8, u64)> {
            (0u8..3, 0u8..40, 0u8..40, 0u64..3000)
        }

        fn build(
            members: &[(u8, u8, u8)],
            arbiter: &[(u8, u8, u8, u64)],
        ) -> (Vec<Move>, Vec<Move>) {
            let moves: Vec<Move> = members
                .iter()
                .enumerate()
                .map(|(n, (kind, author, target))| {
                    let op = match kind {
                        0 => ContractOp::Request {
                            contract: id(0),
                            token: if target % 2 == 0 { "a" } else { "b" }.into(),
                        },
                        1 => ContractOp::Release {
                            contract: id(0),
                            request: id(1 + target % 20),
                        },
                        _ => ContractOp::Renew {
                            contract: id(0),
                            grant: id(100 + target % 20),
                        },
                    };
                    entry(1 + n as u8, *author, 0, op)
                })
                .collect();
            let referenced = |n| {
                let mut result = reference(n, 0);
                if let Some(entry) = moves.get(usize::from(n - 1)) {
                    result.author = entry.author.clone();
                }
                result
            };
            let log = arbiter
                .iter()
                .enumerate()
                .map(|(n, (kind, first, second, at))| {
                    let op = match kind {
                        0 => ContractOp::Grant {
                            contract: id(0),
                            request: referenced(1 + first % 20),
                        },
                        1 => ContractOp::Extend {
                            contract: id(0),
                            grant: id(100 + first % 20),
                            renew: referenced(1 + second % 20),
                        },
                        _ => ContractOp::End {
                            contract: id(0),
                            grant: id(100 + first % 20),
                            reason: EndReason::Expired,
                        },
                    };
                    entry(100 + n as u8, ARBITER, *at, op)
                })
                .collect();
            (moves, log)
        }

        proptest! {
            /// Whatever the arbiter writes, a token never has more leases
            /// than slots, no identity holds two of one token, and the
            /// fencing counters of a token rise with each grant.
            #[test]
            fn leases_respect_the_contract(
                slots in 1u16..4,
                members in prop::collection::vec(member_move(), 0..20),
                arbiter in prop::collection::vec(arbiter_move(), 0..20),
            ) {
                let (moves, log) = build(&members, &arbiter);
                let state = run(slots, &moves, log, &[]);
                for token in state.tokens.values() {
                    prop_assert!(token.leases.len() <= usize::from(slots));
                    let holders: BTreeSet<_> = token.leases.iter().map(|l| &l.holder).collect();
                    prop_assert_eq!(holders.len(), token.leases.len());
                    let counters: Vec<u64> = token.leases.iter().map(|l| l.counter).collect();
                    prop_assert!(counters.windows(2).all(|pair| pair[0] < pair[1]));
                    prop_assert!(counters.iter().all(|c| *c >= 1 && *c <= token.counter));
                    for waiting in &token.waiting {
                        prop_assert!(token.leases.iter().all(|l| l.request != waiting.request));
                    }
                }
            }

            /// The leases do not depend on the order in which a reader
            /// received the members' entries, only on the arbiter's log.
            #[test]
            fn leases_do_not_depend_on_arrival_order(
                members in prop::collection::vec(member_move(), 0..20),
                arbiter in prop::collection::vec(arbiter_move(), 0..20),
                seed in any::<u64>(),
            ) {
                let (moves, log) = build(&members, &arbiter);
                let mut shuffled = moves.clone();
                let mut state = seed;
                for i in (1..shuffled.len()).rev() {
                    state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                    shuffled.swap(i, (state >> 33) as usize % (i + 1));
                }
                prop_assert_eq!(
                    run(2, &moves, log.clone(), &[]),
                    run(2, &shuffled, log, &[]),
                );
            }
        }
    }
}
