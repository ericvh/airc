//! Arbiter contract and lease commands.

use airc_daemon::api::{self, Request};

use super::Session;
use crate::args::{ContractCommand, LeaseAction, LeaseCommand};
use crate::output::{Failure, Output, contract_text, field, list, optional, records, written, yes};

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
            session.call(Request::ContractDeclare {
                channel,
                name,
                arbiter,
                slots,
                lease_ms,
                margin_ms,
                idem: idem.idem,
            })?,
        ),
        ContractCommand::List { channel } => {
            let value = session.call(Request::ContractList { channel })?;
            let contracts: Vec<api::Contract> = list(&value, "contracts")?;
            Ok(Output {
                plain: records(contracts.iter().map(|contract| {
                    vec![
                        contract.id.clone(),
                        contract.declared_by.clone(),
                        contract.declared_owner.clone(),
                        optional(contract.declared_kind.as_deref()),
                        contract.arbiter.clone(),
                        contract.slots.to_string(),
                        contract.lease_ms.to_string(),
                        contract.margin_ms.to_string(),
                        yes(contract.complete).to_owned(),
                        yes(contract.arbiter_present).to_owned(),
                        field(&contract.name),
                    ]
                })),
                text: contracts
                    .iter()
                    .map(contract_text)
                    .collect::<Vec<_>>()
                    .join("\n"),
                value,
            })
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
            session.call(Request::LeaseRequest {
                channel,
                contract,
                token,
                auto_renew,
                idem: idem.idem,
            })?,
        ),
        LeaseCommand::Renew(LeaseAction {
            channel,
            contract,
            request,
            idem,
        }) => written(
            "Requested renewal",
            session.call(Request::LeaseRenew {
                channel,
                contract,
                request,
                idem: idem.idem,
            })?,
        ),
        LeaseCommand::Release(LeaseAction {
            channel,
            contract,
            request,
            idem,
        }) => written(
            "Released lease request",
            session.call(Request::LeaseRelease {
                channel,
                contract,
                request,
                idem: idem.idem,
            })?,
        ),
    }
}
