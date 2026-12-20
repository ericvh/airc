//! The arbiter contract state each channel reader can derive.

use std::collections::BTreeMap;

use airc_crypto::{PublicKey, Registry};
use airc_proto::{Body, ContractOp, EndReason, EntryRef, MsgId, Principal, Role};

use super::Channel;
use crate::contract::{ArbiterLog, Contract, Known, Lease, Move, ResolveEvents, resolve};

impl Channel {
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
            role,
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
                body if let Some(sealed) = body.sealed() => {
                    self.sealing_keys(reader, sealed).is_some()
                }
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
            .slots()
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

    /// Whether a contract `reader` can read is unsettled: an arbiter
    /// contract with a lease or a waiting request, or a state `reader`
    /// cannot complete; or a quorum lease contract with a lease, a request
    /// waiting for one, a candidate not yet certified, or conflicting
    /// certificates. A quorum vote holds no resource and does not count,
    /// decided or not.
    pub(crate) fn has_unsettled_contracts(
        &mut self,
        reader: &PublicKey,
        registry: &Registry,
    ) -> bool {
        let arbiter = self.contracts(reader, registry).iter().any(|contract| {
            !contract.complete
                || contract
                    .tokens
                    .values()
                    .any(|token| !token.leases.is_empty() || !token.waiting.is_empty())
        });
        arbiter
            || self
                .quorum_state(reader, registry)
                .iter()
                .any(|evaluation| {
                    let state = &evaluation.state;
                    matches!(
                        state.declaration.kind,
                        airc_proto::QuorumKind::Leases { .. }
                    ) && (evaluation.waiting_for_lease
                        || !state.leases.is_empty()
                        || !state.pending.is_empty()
                        || !state.conflicting.is_empty())
                })
    }

    /// Derived state of every contract `reader` can read, by declaration ID.
    pub fn contracts(&mut self, reader: &PublicKey, registry: &Registry) -> Vec<Contract> {
        self.resolve_contracts(reader, registry, &mut |_, _, _| {})
    }

    pub(super) fn resolve_contracts(
        &mut self,
        reader: &PublicKey,
        registry: &Registry,
        ended: &mut dyn FnMut(&MsgId, &Lease, EndReason),
    ) -> Vec<Contract> {
        let ids = self
            .views
            .get(reader)
            .map_or_default(|view| view.contracts.clone());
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
            let named = match self.direct_party(&declaration.arbiter) {
                Some(party) => party,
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
                ResolveEvents {
                    known: &|entry| self.dependency_known(reader, entry),
                    arbiter_present: present,
                    ended,
                },
            ));
        }
        out.sort_unstable_by(|left, right| left.id.cmp(&right.id));
        out
    }
}
