//! Authoring and automatic coordination of arbiter leases.

use std::collections::{BTreeMap, BTreeSet};

use airc_crypto::PublicKey;
use airc_proto::{
    Body, ChannelId, ContractOp, Declaration, EndReason, EntryRef, IdemKey, MsgId, Role,
};

use super::{Error, Node, Reject, Stored};
use crate::acl::Member;
use crate::contract::{Contract, Lease};

#[cfg(test)]
mod tests;

/// The token and renewal policy for an arbiter lease request.
pub struct LeaseRequest<'a> {
    /// Arbiter contract declaring the token.
    pub contract: &'a MsgId,
    /// Token the lease would hold.
    pub token: &'a str,
    /// Whether the node should request extensions automatically.
    pub renew: bool,
}

impl Node {
    /// Derived state of the contracts of `channel` as `me` reads them.
    pub fn contracts(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
    ) -> crate::Result<Vec<Contract>> {
        if !self.locals.contains_key(me) {
            return Err(Error::UnknownIdentity);
        }
        let registry = self.registry.clone();
        Ok(self.replica(channel)?.contracts(me, &registry))
    }

    fn contract(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        id: &MsgId,
    ) -> crate::Result<Contract> {
        self.contracts(me, channel)?
            .into_iter()
            .find(|contract| contract.id == *id)
            .ok_or(Error::UnknownContract)
    }

    /// Declares a contract in `channel`. Returns its ID. The arbiter must
    /// be a member.
    pub fn declare(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        declaration: Declaration,
        idem: IdemKey,
        now_ms: u64,
    ) -> crate::Result<MsgId> {
        if let Some(existing) = self.existing(me, channel, Some(idem))? {
            return Ok(existing);
        }
        let replica = self.replica(channel)?;
        if !replica.has_member(&declaration.arbiter) {
            return Err(Error::UnknownContract);
        }
        let body = Body::Contract(ContractOp::Declare(declaration));
        self.author(me, channel, body, Some(idem), now_ms)
    }

    /// Asks for a lease of `token` under `contract`. Returns the request,
    /// which names the lease in later calls. With `renew`, the node asks
    /// for the lease to be extended, without being told, for as long as
    /// the request is not released.
    pub fn lease_request(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        request: LeaseRequest<'_>,
        idem: IdemKey,
        now_ms: u64,
    ) -> crate::Result<MsgId> {
        let LeaseRequest {
            contract,
            token,
            renew,
        } = request;
        if let Some(existing) = self.existing(me, channel, Some(idem))? {
            return Ok(existing);
        }
        self.contract(me, channel, contract)?;
        if !self.replica(channel)?.may_write(me) {
            return Err(Reject::Role.into());
        }
        let body = Body::Contract(ContractOp::Request {
            contract: contract.clone(),
            token: token.to_owned(),
        });
        let request = self.author(me, channel, body, Some(idem), now_ms)?;
        if renew {
            self.set_renewing(me, channel, &request, true);
        }
        Ok(request)
    }

    /// Asks for the lease granted for `request` to be extended.
    pub fn lease_renew(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        contract: &MsgId,
        request: &MsgId,
        idem: IdemKey,
        now_ms: u64,
    ) -> crate::Result<MsgId> {
        if let Some(existing) = self.existing(me, channel, Some(idem))? {
            return Ok(existing);
        }
        let state = self.contract(me, channel, contract)?;
        let lease = state
            .tokens
            .values()
            .flat_map(|token| &token.leases)
            .find(|lease| lease.request == *request && lease.holder == *me)
            .ok_or(Error::NoLease)?;
        let body = Body::Contract(ContractOp::Renew {
            contract: contract.clone(),
            grant: lease.grant.clone(),
        });
        self.author(me, channel, body, Some(idem), now_ms)
    }

    /// Withdraws `request` or releases its lease. An operator can release
    /// another member's lease. An admin can also withdraw their request.
    pub fn lease_release(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        contract: &MsgId,
        request: &MsgId,
        idem: IdemKey,
        now_ms: u64,
    ) -> crate::Result<MsgId> {
        if let Some(existing) = self.existing(me, channel, Some(idem))? {
            return Ok(existing);
        }
        let state = self.contract(me, channel, contract)?;
        let (requester, required_role) = state
            .tokens
            .values()
            .find_map(|token| {
                token
                    .leases
                    .iter()
                    .map(|lease| (&lease.request, &lease.holder, Role::Operator))
                    .chain(
                        token
                            .waiting
                            .iter()
                            .map(|entry| (&entry.request, &entry.identity, Role::Admin)),
                    )
                    .find_map(|(id, who, role)| (id == request).then_some((who, role)))
            })
            .ok_or(Error::NoLease)?;
        if requester != me
            && !self
                .replica(channel)?
                .members()
                .get(me)
                .is_some_and(|m| m.role >= required_role)
        {
            return Err(Reject::Role.into());
        }
        let body = Body::Contract(ContractOp::Release {
            contract: contract.clone(),
            request: request.clone(),
        });
        let id = self.author(me, channel, body, Some(idem), now_ms)?;
        self.set_renewing(requester, channel, request, false);
        Ok(id)
    }

    /// Sets whether the node renews the lease of `request` by itself.
    pub fn set_renewing(&mut self, me: &PublicKey, channel: &ChannelId, request: &MsgId, on: bool) {
        if on && self.require_lifecycle_writable(channel).is_err() {
            return;
        }
        let key = (me.clone(), channel.clone(), request.clone());
        let changed = if on {
            self.renewing.insert(key)
        } else {
            self.renewing.remove(&key)
        };
        if changed {
            self.stored.push(Stored::Renewal {
                identity: me.clone(),
                channel: channel.clone(),
                request: request.clone(),
                enabled: on,
            });
        }
    }

    /// Requests whose lease the node renews by itself: identity, channel,
    /// request.
    pub fn renewing(&self) -> impl Iterator<Item = &(PublicKey, ChannelId, MsgId)> {
        self.renewing
            .iter()
            .filter(|(_, channel, _)| self.require_lifecycle_writable(channel).is_ok())
    }

    /// Plans and writes automatic lease transitions for each local identity.
    pub(super) fn coordinate(&mut self, now_ms: u64) -> bool {
        let mut active = false;
        let registry = self.registry.clone();
        let locals: Vec<_> = self.locals.keys().cloned().collect();
        let channels: Vec<_> = self.lifecycle_open_channels().cloned().collect();
        for channel in &channels {
            for me in &locals {
                let replica = self.channels.get_mut(channel).expect("listed");
                let states = replica.contracts(me, &registry);
                if states.is_empty() {
                    continue;
                }
                let members = replica.members();
                let positions = states
                    .iter()
                    .any(|state| state.declaration.arbiter == *me)
                    .then(|| replica.contract_positions(me));
                let view = LeaseView {
                    identity: me,
                    states: &states,
                    members: &members,
                    direct: replica.is_direct(),
                    positions: positions.as_ref(),
                };
                let plan = view.plan(
                    now_ms,
                    |request| {
                        self.renewing
                            .contains(&(me.clone(), channel.clone(), request.clone()))
                    },
                    |id| replica.entry_ref(id),
                );
                active |= plan.active;
                // A request that is neither waiting nor held is over once
                // every contract the identity can read is complete.
                if states.iter().all(|state| state.complete) {
                    let ended = self
                        .renewing
                        .iter()
                        .filter_map(|(who, at, request)| {
                            (who == me && at == channel && !plan.live_requests.contains(request))
                                .then_some(request.clone())
                        })
                        .collect::<Vec<_>>();
                    for request in ended {
                        self.set_renewing(me, channel, &request, false);
                    }
                }
                for op in plan.operations {
                    // A failure leaves the move to the next call.
                    let _ = self.author(me, channel, Body::Contract(op), None, now_ms);
                }
            }
        }
        active
    }
}

struct LeaseView<'a> {
    identity: &'a PublicKey,
    states: &'a [Contract],
    members: &'a BTreeMap<PublicKey, Member>,
    direct: bool,
    positions: Option<&'a BTreeMap<MsgId, usize>>,
}

#[derive(Default)]
struct LeasePlan {
    active: bool,
    live_requests: BTreeSet<MsgId>,
    operations: Vec<ContractOp>,
}

impl LeaseView<'_> {
    fn may_hold(&self, identity: &PublicKey) -> bool {
        self.direct
            || self
                .members
                .get(identity)
                .is_some_and(|m| m.role >= Role::Writer)
    }

    fn end_reason(&self, lease: &Lease, now_ms: u64) -> Option<EndReason> {
        if !self.may_hold(&lease.holder) {
            return Some(EndReason::Removed);
        }
        lease
            .released
            .or_else(|| (now_ms >= lease.deadline_ms).then_some(EndReason::Expired))
    }

    /// Computes the ordered operations and the local requests still waiting
    /// or held. The caller supplies the local renewal policy and held references.
    fn plan(
        &self,
        now_ms: u64,
        renews: impl Fn(&MsgId) -> bool,
        entry_ref: impl Fn(&MsgId) -> Option<EntryRef>,
    ) -> LeasePlan {
        let mut plan = LeasePlan::default();
        for state in self.states {
            let contract = &state.id;
            let arbiter = state.declaration.arbiter == *self.identity && state.complete;
            let half = state.declaration.lease_ms / 2;
            for token in state.tokens.values() {
                // A counter remains after the last lease has ended.
                plan.active |= !token.leases.is_empty() || !token.waiting.is_empty();
                let mut holders = Vec::new();
                for lease in &token.leases {
                    if lease.holder == *self.identity {
                        plan.live_requests.insert(lease.request.clone());
                        if renews(&lease.request)
                            && lease.renewal.is_none()
                            && lease.released.is_none()
                            && now_ms < lease.deadline_ms
                            && now_ms.saturating_add(half) >= lease.deadline_ms
                        {
                            plan.operations.push(ContractOp::Renew {
                                contract: contract.clone(),
                                grant: lease.grant.clone(),
                            });
                        }
                    }
                    if !arbiter {
                        continue;
                    }
                    if let Some(reason) = self.end_reason(lease, now_ms) {
                        plan.operations.push(ContractOp::End {
                            contract: contract.clone(),
                            grant: lease.grant.clone(),
                            reason,
                        });
                        continue;
                    }
                    holders.push(&lease.holder);
                    if let Some(renew) = lease.renewal.as_ref().and_then(&entry_ref) {
                        plan.operations.push(ContractOp::Extend {
                            contract: contract.clone(),
                            grant: lease.grant.clone(),
                            renew,
                        });
                    }
                }
                let mut waiting_requests: Vec<_> = token.waiting.iter().collect();
                if let Some(positions) = self.positions {
                    waiting_requests.sort_unstable_by_key(|waiting| positions[&waiting.request]);
                }
                for waiting in waiting_requests {
                    if waiting.identity == *self.identity {
                        plan.live_requests.insert(waiting.request.clone());
                    }
                    if !arbiter
                        || holders.len() >= usize::from(state.declaration.slots)
                        || holders.contains(&&waiting.identity)
                        || !self.may_hold(&waiting.identity)
                    {
                        continue;
                    }
                    let Some(request) = entry_ref(&waiting.request) else {
                        continue;
                    };
                    holders.push(&waiting.identity);
                    plan.operations.push(ContractOp::Grant {
                        contract: contract.clone(),
                        request,
                    });
                }
            }
        }
        plan
    }
}
