//! The local API for arbiter contracts and leases.

use serde_json::{Value, json};

use super::{Request, Shared, api, channel, idem, kind_out, message, now, text};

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
    pub(super) fn handle_lease(&self, request: Request) -> Result<Value, api::Error> {
        match request {
            Request::ContractDeclare {
                channel: token,
                name,
                arbiter,
                slots,
                lease_ms,
                margin_ms,
                idem: key,
            } => {
                let channel = channel(&token)?;
                let declaration = airc_proto::Declaration {
                    arbiter: text::parse_identity(&arbiter)
                        .ok_or_else(|| api::Error::argument("arbiter identity"))?,
                    name,
                    slots,
                    lease_ms,
                    margin_ms,
                };
                let key = idem(key.as_deref())?;
                let id = self
                    .core()
                    .node
                    .declare(&self.me, &channel, declaration, key, now())?;
                Self::written(&id, &channel)
            }
            Request::ContractList { channel: token } => {
                let contracts = self
                    .core()
                    .node
                    .contracts(&self.me, &channel(&token)?)?
                    .into_iter()
                    .map(contract_out)
                    .collect::<Vec<_>>();
                Ok(json!({ "contracts": contracts }))
            }
            Request::LeaseRequest {
                channel: channel_token,
                contract,
                token,
                auto_renew,
                idem: key,
            } => {
                let channel = channel(&channel_token)?;
                let contract = message(&contract)?;
                let key = idem(key.as_deref())?;
                let id = self.core().node.lease_request(
                    &self.me,
                    &channel,
                    airc_node::LeaseRequest {
                        contract: &contract,
                        token: &token,
                        renew: auto_renew,
                    },
                    key,
                    now(),
                )?;
                Self::written(&id, &channel)
            }
            Request::LeaseRenew {
                channel: token,
                contract,
                request,
                idem: key,
            } => {
                let channel = channel(&token)?;
                let (contract, request) = (message(&contract)?, message(&request)?);
                let key = idem(key.as_deref())?;
                let id = self.core().node.lease_renew(
                    &self.me,
                    &channel,
                    &contract,
                    &request,
                    key,
                    now(),
                )?;
                Self::written(&id, &channel)
            }
            Request::LeaseRelease {
                channel: token,
                contract,
                request,
                idem: key,
            } => {
                let channel = channel(&token)?;
                let (contract, request) = (message(&contract)?, message(&request)?);
                let key = idem(key.as_deref())?;
                let id = self.core().node.lease_release(
                    &self.me,
                    &channel,
                    &contract,
                    &request,
                    key,
                    now(),
                )?;
                Self::written(&id, &channel)
            }
            _ => unreachable!("request belongs to the lease dispatcher"),
        }
    }
}
