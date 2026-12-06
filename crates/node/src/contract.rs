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
use airc_proto::{ContractOp, Declaration, EndReason, MsgId};

/// A valid contract entry as a reader holds it.
#[derive(Clone, Debug)]
pub(crate) struct Move {
    pub id: MsgId,
    pub author: PublicKey,
    pub timestamp_ms: u64,
    pub op: ContractOp,
}

/// What a reader holds of an entry a move refers to.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Known {
    /// Not held, or held without the key to read it.
    Not,
    /// Held and readable. It may still be no valid contract entry.
    Readable,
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
    /// Fencing counter: the number of this grant among the grants of its
    /// token. A system guarded by the lease refuses a holder that presents
    /// a lower counter than one it has seen.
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
    /// Grants so far.
    pub counter: u64,
    /// Current leases, oldest grant first. Final: they are in the
    /// arbiter's log.
    pub leases: Vec<Lease>,
    /// Requests waiting, in the order this reader received them. The
    /// arbiter grants in the order it received them.
    pub waiting: Vec<Waiting>,
}

/// Derived state of a contract.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Contract {
    /// The contract: the ID of its declaration.
    pub id: MsgId,
    /// Who declared it.
    pub declared_by: PublicKey,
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

/// Evaluates one contract.
///
/// `moves` are the valid contract entries the reader can read, in the
/// order it received them. `log` is the arbiter's. `known` says what the
/// reader holds of an entry, and `admins` who may release for others.
#[allow(clippy::too_many_arguments)]
pub(crate) fn resolve(
    id: &MsgId,
    declared_by: &PublicKey,
    declaration: &Declaration,
    moves: &[Move],
    log: &ArbiterLog,
    known: &dyn Fn(&MsgId) -> Known,
    admins: &BTreeSet<PublicKey>,
    arbiter_present: bool,
) -> Contract {
    let mine = |op: &ContractOp| op.contract() == Some(id);
    // Requests, releases, and renewals, whoever wrote them.
    let mut requests: BTreeMap<&MsgId, (&PublicKey, &str)> = BTreeMap::new();
    let mut order: Vec<&MsgId> = Vec::new();
    let mut releases: BTreeMap<&MsgId, Vec<&PublicKey>> = BTreeMap::new();
    let mut renewals: Vec<(&MsgId, &PublicKey, &MsgId)> = Vec::new();
    for entry in moves.iter().filter(|entry| mine(&entry.op)) {
        match &entry.op {
            ContractOp::Request { token, .. } => {
                requests.insert(&entry.id, (&entry.author, token));
                order.push(&entry.id);
            }
            ContractOp::Release { request, .. } => {
                releases.entry(request).or_default().push(&entry.author);
            }
            ContractOp::Renew { grant, .. } => renewals.push((&entry.id, &entry.author, grant)),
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
                let Some((author, token)) = requests.get(request) else {
                    if known(request) == Known::Not {
                        complete = false;
                        break;
                    }
                    continue;
                };
                let state = tokens.entry((*token).to_owned()).or_default();
                if granted.contains(request)
                    || state.leases.len() >= usize::from(declaration.slots)
                    || state.leases.iter().any(|lease| lease.holder == **author)
                {
                    continue;
                }
                granted.insert(request);
                state.counter += 1;
                state.leases.push(Lease {
                    grant: entry.id.clone(),
                    request: (*request).clone(),
                    holder: (*author).clone(),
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
                let asked = renewals.iter().any(|(id, author, of)| {
                    *id == renew && **author == lease.holder && *of == grant
                });
                if !asked {
                    if known(renew) == Known::Not {
                        complete = false;
                        break;
                    }
                    continue;
                }
                // A lease past its deadline by the arbiter's clock is over.
                if answered.contains(renew) || entry.timestamp_ms >= lease.deadline_ms {
                    continue;
                }
                answered.insert(renew);
                lease.deadline_ms = entry.timestamp_ms.saturating_add(declaration.lease_ms);
                lease.extensions += 1;
            }
            ContractOp::End { grant, .. } => {
                for token in tokens.values_mut() {
                    token.leases.retain(|lease| lease.grant != *grant);
                }
            }
            _ => {}
        }
    }

    for token in tokens.values_mut() {
        for lease in &mut token.leases {
            lease.renewal = renewals
                .iter()
                .find(|(id, author, of)| {
                    **author == lease.holder && **of == lease.grant && !answered.contains(id)
                })
                .map(|(id, ..)| (*id).clone());
            lease.released = releases.get(&lease.request).and_then(|authors| {
                if authors.contains(&&lease.holder) {
                    Some(EndReason::Released)
                } else if authors.iter().any(|author| admins.contains(*author)) {
                    Some(EndReason::Forced)
                } else {
                    None
                }
            });
        }
    }
    for request in order {
        let (author, token) = requests[request];
        let withdrawn = releases.get(request).is_some_and(|authors| {
            authors
                .iter()
                .any(|by| *by == author || admins.contains(*by))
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
                identity: author.clone(),
            });
    }
    tokens.retain(|_, token| {
        !token.leases.is_empty() || !token.waiting.is_empty() || token.counter > 0
    });
    Contract {
        id: id.clone(),
        declared_by: declared_by.clone(),
        declaration: declaration.clone(),
        complete,
        arbiter_present,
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
            timestamp_ms: at,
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

    fn grant(n: u8, at: u64, request: u8) -> Move {
        let op = ContractOp::Grant {
            contract: id(0),
            request: id(request),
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
        let known = |wanted: &MsgId| {
            if moves.iter().any(|m| m.id == *wanted) || held.iter().any(|n| id(*n) == *wanted) {
                Known::Readable
            } else {
                Known::Not
            }
        };
        let admins = BTreeSet::from([key(9)]);
        resolve(
            &id(0),
            &key(1),
            &declaration,
            moves,
            &(log, true),
            &known,
            &admins,
            true,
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
        assert_eq!((token.leases[0].holder.clone(), token.counter), (key(1), 1));
        assert_eq!(token.waiting.len(), 2);

        let token = &run(2, &moves, log, &[]).tokens["lock"];
        let holders: Vec<_> = token
            .leases
            .iter()
            .map(|l| (l.holder.clone(), l.counter))
            .collect();
        assert_eq!(holders, [(key(1), 1), (key(2), 2)]);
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
            (key(2), 2)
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
                renew: id(renew),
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
        assert_eq!(state.tokens["lock"].counter, 1);
        // Held, and no request of this contract: skipped by everyone.
        let state = run(1, &moves, log, &[2]);
        assert!(state.complete);
        assert_eq!(state.tokens["lock"].counter, 1);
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
            let moves = members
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
            let log = arbiter
                .iter()
                .enumerate()
                .map(|(n, (kind, first, second, at))| {
                    let op = match kind {
                        0 => ContractOp::Grant {
                            contract: id(0),
                            request: id(1 + first % 20),
                        },
                        1 => ContractOp::Extend {
                            contract: id(0),
                            grant: id(100 + first % 20),
                            renew: id(1 + second % 20),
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
                let leases = |moves: &[Move]| -> Vec<Vec<(MsgId, u64, u64)>> {
                    run(2, moves, log.clone(), &[])
                        .tokens
                        .values()
                        .map(|t| t.leases.iter().map(|l| (l.grant.clone(), l.counter, l.deadline_ms)).collect())
                        .collect()
                };
                prop_assert_eq!(leases(&moves), leases(&shuffled));
            }
        }
    }
}
