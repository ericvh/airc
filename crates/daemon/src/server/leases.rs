//! The local API for arbiter contracts and leases.

use serde_json::{Value, json};

use super::{Shared, api, channel, identity_arg, kind_out, message, text};

fn contract_out(contract: airc_node::Contract) -> api::Contract {
    let declaration = contract.declaration;
    api::Contract {
        id: text::message(&contract.id),
        declared_by: text::identity(&contract.declared_by),
        declared_owner: text::identity(&contract.declared_owner),
        declared_kind: kind_out(contract.declared_kind),
        name: declaration.name,
        arbiter: text::identity(&declaration.arbiter),
        slots: declaration.slots,
        lease_ms: declaration.lease_ms,
        margin_ms: declaration.margin_ms,
        complete: contract.complete,
        arbiter_present: contract.arbiter_present,
        tokens: contract
            .tokens
            .into_iter()
            .map(|(name, token)| {
                let leases = token
                    .leases
                    .into_iter()
                    .map(|lease| api::Lease {
                        grant: text::message(&lease.grant),
                        request: text::message(&lease.request),
                        holder: text::identity(&lease.holder),
                        counter: lease.counter,
                        deadline_ms: lease.deadline_ms,
                        extensions: lease.extensions,
                        renewal: lease.renewal.as_ref().map(text::message),
                        released: match lease.released {
                            Some(airc_proto::EndReason::Released) => {
                                Some(api::ReleaseReason::Released)
                            }
                            Some(airc_proto::EndReason::Forced) => Some(api::ReleaseReason::Forced),
                            _ => None,
                        },
                    })
                    .collect();
                let waiting = token
                    .waiting
                    .into_iter()
                    .map(|waiting| api::LeaseRequest {
                        request: text::message(&waiting.request),
                        identity: text::identity(&waiting.identity),
                    })
                    .collect();
                (
                    name,
                    api::LeaseToken {
                        counter: token.counter,
                        leases,
                        waiting,
                    },
                )
            })
            .collect(),
    }
}

impl Shared {
    pub(super) fn handle_contract_declare(
        &self,
        api::op::ContractDeclare {
            channel,
            name,
            arbiter,
            slots,
            lease_ms,
            margin_ms,
            idem,
        }: api::op::ContractDeclare,
    ) -> Result<Value, api::Error> {
        self.write(&channel, idem.as_deref(), |node, me, id, key, at| {
            let declaration = airc_proto::Declaration {
                arbiter: identity_arg(&arbiter, "arbiter identity")?,
                name,
                slots,
                lease_ms,
                margin_ms,
            };
            node.declare(me, id, declaration, key, at)
                .map_err(super::node_error)
        })
    }

    pub(super) fn handle_contract_list(
        &self,
        api::op::ContractList { channel: token }: api::op::ContractList,
    ) -> Result<Value, api::Error> {
        let contracts = self
            .core()
            .node
            .contracts(&self.me, &channel(&token)?)
            .map_err(super::node_error)?
            .into_iter()
            .map(contract_out)
            .collect::<Vec<_>>();
        Ok(json!({ "contracts": contracts }))
    }

    pub(super) fn handle_lease_request(
        &self,
        api::op::LeaseRequest {
            channel,
            contract,
            token,
            auto_renew,
            idem,
        }: api::op::LeaseRequest,
    ) -> Result<Value, api::Error> {
        self.write(&channel, idem.as_deref(), |node, me, id, key, at| {
            let request = airc_node::LeaseRequest {
                contract: &message(&contract)?,
                token: &token,
                renew: auto_renew,
            };
            node.lease_request(me, id, request, key, at)
                .map_err(super::node_error)
        })
    }

    pub(super) fn handle_lease_renew(
        &self,
        api::op::LeaseRenew {
            channel,
            contract,
            request,
            idem,
        }: api::op::LeaseRenew,
    ) -> Result<Value, api::Error> {
        self.write(&channel, idem.as_deref(), |node, me, id, key, at| {
            let (contract, request) = (message(&contract)?, message(&request)?);
            node.lease_renew(me, id, &contract, &request, key, at)
                .map_err(super::node_error)
        })
    }

    pub(super) fn handle_lease_release(
        &self,
        api::op::LeaseRelease {
            channel,
            contract,
            request,
            idem,
        }: api::op::LeaseRelease,
    ) -> Result<Value, api::Error> {
        self.write(&channel, idem.as_deref(), |node, me, id, key, at| {
            let (contract, request) = (message(&contract)?, message(&request)?);
            node.lease_release(me, id, &contract, &request, key, at)
                .map_err(super::node_error)
        })
    }
}
