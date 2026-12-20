//! Arbiter contract and lease commands.

use airc_api::api::{self, Request};

use super::Session;
use crate::args::{ContractCommand, LeaseAction, LeaseCommand};
use crate::output::{Failure, Output, field, label, list, optional, utc, written, yes};

pub(super) fn contract(command: ContractCommand, session: &Session) -> Result<Output, Failure> {
    match command {
        ContractCommand::Declare {
            channel,
            name,
            arbiter,
            slots,
            lease_ms,
            margin_ms,
            idem,
        } => written(
            "Declared",
            session.call(Request::ContractDeclare(api::op::ContractDeclare {
                channel,
                name,
                arbiter,
                slots,
                lease_ms,
                margin_ms,
                idem: idem.idem,
            }))?,
        ),
        ContractCommand::List { channel } => {
            let value = session.call(Request::ContractList(api::op::ContractList { channel }))?;
            let contracts: Vec<api::Contract> = list(&value, "contracts")?;
            Ok(Output::listing(
                value,
                &contracts,
                |contract| {
                    vec![
                        contract.id.clone(),
                        contract.declared_by.clone(),
                        contract.declared_owner.clone(),
                        optional(
                            contract
                                .declared_kind
                                .map(airc_api::api::AssertedKind::as_str),
                        ),
                        contract.arbiter.clone(),
                        contract.slots.to_string(),
                        contract.lease_ms.to_string(),
                        contract.margin_ms.to_string(),
                        yes(contract.complete).to_owned(),
                        yes(contract.arbiter_present).to_owned(),
                        field(&contract.name),
                    ]
                },
                contract_text,
                None,
            ))
        }
    }
}

pub(super) fn lease(command: LeaseCommand, session: &Session) -> Result<Output, Failure> {
    match command {
        LeaseCommand::Request {
            channel,
            contract,
            token,
            auto_renew,
            idem,
        } => written(
            "Requested lease",
            session.call(Request::LeaseRequest(api::op::LeaseRequest {
                channel,
                contract,
                token,
                auto_renew,
                idem: idem.idem,
            }))?,
        ),
        LeaseCommand::Renew(LeaseAction {
            channel,
            contract,
            request,
            idem,
        }) => written(
            "Requested renewal",
            session.call(Request::LeaseRenew(api::op::LeaseRenew {
                channel,
                contract,
                request,
                idem: idem.idem,
            }))?,
        ),
        LeaseCommand::Release(LeaseAction {
            channel,
            contract,
            request,
            idem,
        }) => written(
            "Released lease request",
            session.call(Request::LeaseRelease(api::op::LeaseRelease {
                channel,
                contract,
                request,
                idem: idem.idem,
            }))?,
        ),
    }
}

fn contract_text(contract: &api::Contract) -> String {
    use std::fmt::Write as _;
    let mut text = format!(
        "{}  {}\n  declared by {}  owner {}  kind {}\n  arbiter {}  {} slot(s)  {} ms  margin {} ms",
        contract.id,
        label(&contract.name),
        contract.declared_by,
        contract.declared_owner,
        contract
            .declared_kind
            .map_or("-", airc_api::api::AssertedKind::as_str),
        contract.arbiter,
        contract.slots,
        contract.lease_ms,
        contract.margin_ms,
    );
    if !contract.arbiter_present {
        text.push_str("  arbiter absent");
    }
    if !contract.complete {
        text.push_str("  incomplete log");
    }
    for (name, token) in &contract.tokens {
        let _ = write!(text, "\n  {}  counter {}", label(name), token.counter);
        for lease in &token.leases {
            let _ = write!(
                text,
                "\n    {}  held by {} until {}  fence {}",
                lease.request,
                lease.holder,
                utc(lease.deadline_ms),
                lease.counter
            );
            if lease.released.is_some() {
                text.push_str("  released");
            } else if lease.renewal.is_some() {
                text.push_str("  renewal pending");
            }
        }
        for waiting in &token.waiting {
            let _ = write!(
                text,
                "\n    {}  waiting {}",
                waiting.request, waiting.identity
            );
        }
    }
    text
}
