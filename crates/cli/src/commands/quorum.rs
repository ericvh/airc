//! Vote and quorum command mapping and presentation.

use airc_api::api::{self, Request};
use serde_json::Value;

use super::Session;
use crate::args::{BallotArg, ElectorateArgs, QuorumCommand, ThresholdArg, VoteCommand};
use crate::output::{Failure, Output, field, label, list, optional, utc, written};

impl From<ElectorateArgs> for api::QuorumOptions {
    fn from(args: ElectorateArgs) -> Self {
        Self {
            owners: args.owner,
            role: args.role.map(Into::into),
            threshold: match args.threshold {
                ThresholdArg::Majority => api::Threshold::Majority,
                ThresholdArg::TwoThirds => api::Threshold::TwoThirds,
                ThresholdArg::Unanimous => api::Threshold::Unanimous,
            },
            optimistic: args.optimistic,
        }
    }
}

pub(super) fn vote(command: VoteCommand, session: &Session) -> Result<Output, Failure> {
    match command {
        VoteCommand::Declare {
            channel,
            name,
            deadline_ms,
            electorate,
            idem,
        } => written(
            "Opened vote",
            session.call(Request::VoteDeclare(api::op::VoteDeclare {
                channel,
                name,
                deadline_ms,
                options: electorate.into(),
                idem: idem.idem,
            }))?,
        ),
        VoteCommand::Cast {
            channel,
            contract,
            ballot,
            epoch,
            idem,
        } => {
            let approve = matches!(ballot, BallotArg::Approve);
            let request = match epoch {
                Some(epoch) => Request::VoteCastInEpoch(api::op::VoteCastInEpoch {
                    channel,
                    contract,
                    epoch,
                    approve,
                    idem: idem.idem,
                }),
                None => Request::VoteCast(api::op::VoteCast {
                    channel,
                    contract,
                    approve,
                    idem: idem.idem,
                }),
            };
            written("Cast ballot", session.call(request)?)
        }
        VoteCommand::List { channel } => {
            format_list(session.call(Request::VoteList(api::op::VoteList { channel }))?)
        }
    }
}

pub(super) fn quorum(command: QuorumCommand, session: &Session) -> Result<Output, Failure> {
    let (verb, request) = match command {
        QuorumCommand::List { channel } => {
            return format_list(
                session.call(Request::QuorumList(api::op::QuorumList { channel }))?,
            );
        }
        QuorumCommand::Declare {
            channel,
            name,
            slots,
            lease_ms,
            margin_ms,
            electorate,
            idem,
        } => (
            "Declared",
            Request::QuorumDeclare(api::op::QuorumDeclare {
                channel,
                name,
                slots,
                lease_ms,
                margin_ms,
                options: electorate.into(),
                idem: idem.idem,
            }),
        ),
        QuorumCommand::Acquire {
            action,
            token,
            auto_renew,
        } => (
            "Requested lease",
            Request::QuorumAcquire(api::op::QuorumAcquire {
                channel: action.channel,
                contract: action.contract,
                token,
                auto_renew,
                idem: action.idem.idem,
            }),
        ),
        QuorumCommand::Renew(scope) => (
            "Requested renewal",
            Request::QuorumRenew(api::op::QuorumRenew {
                channel: scope.action.channel,
                contract: scope.action.contract,
                grant: scope.grant,
                idem: scope.action.idem.idem,
            }),
        ),
        QuorumCommand::Release(scope) => (
            "Requested release",
            Request::QuorumRelease(api::op::QuorumRelease {
                channel: scope.action.channel,
                contract: scope.action.contract,
                grant: scope.grant,
                idem: scope.action.idem.idem,
            }),
        ),
        QuorumCommand::Propose(action) => (
            "Published candidate with",
            Request::QuorumPropose(api::op::QuorumPropose {
                channel: action.channel,
                contract: action.contract,
                idem: action.idem.idem,
            }),
        ),
        QuorumCommand::Ack { action, candidate } => (
            "Acknowledged with",
            Request::QuorumAck(api::op::QuorumAck {
                channel: action.channel,
                contract: action.contract,
                candidate,
                idem: action.idem.idem,
            }),
        ),
    };
    written(verb, session.call(request)?)
}

fn outcome(state: &api::Quorum) -> Option<&'static str> {
    state
        .outcome
        .map(|approved| if approved { "approved" } else { "rejected" })
}

fn format_list(value: Value) -> Result<Output, Failure> {
    let states: Vec<api::Quorum> = list(&value, "quorums")?;
    Ok(Output::listing(
        value,
        &states,
        |state| {
            vec![
                state.id.clone(),
                api::name(&state.kind),
                state.epoch.clone(),
                state.parent.clone(),
                state.author.clone(),
                state.author_owner.clone(),
                optional(state.author_kind.map(airc_api::api::AssertedKind::as_str)),
                state.owners.len().to_string(),
                state.required.to_string(),
                optional(outcome(state)),
                state.leases.len().to_string(),
                state.equivocations.len().to_string(),
                field(&state.name),
            ]
        },
        format_state,
        None,
    ))
}

fn format_state(state: &api::Quorum) -> String {
    use std::fmt::Write as _;
    let mut lines = format!(
        "{}  {}  ({})\n  declared by {}  owner {}  kind {}\n  {} of {} owners required",
        state.id,
        label(&state.name),
        api::name(&state.kind),
        state.author,
        state.author_owner,
        state
            .author_kind
            .map_or("-", airc_api::api::AssertedKind::as_str),
        state.required,
        state.owners.len(),
    );
    if let Some(verdict) = outcome(state) {
        let _ = write!(lines, "  {verdict}");
    }
    if state.reconfiguring {
        lines.push_str("  electorate change pending");
    }
    if !state.conflicting.is_empty() {
        lines.push_str("  conflicting certificates");
    }
    for pending in &state.pending {
        let tentative = state.tentative.as_ref() == Some(&pending.id);
        let status = if tentative { "tentative" } else { "pending" };
        let _ = write!(lines, "\n  {status} {}  {}", pending.action, pending.id);
    }
    for lease in &state.leases {
        let _ = write!(
            lines,
            "\n  {}  held by {} until {}  fence {}  grant {}",
            label(&lease.token),
            lease.holder,
            utc(lease.deadline_ms),
            lease.fence,
            lease.grant
        );
    }
    for proof in &state.equivocations {
        let _ = write!(
            lines,
            "\n  owner {} signed conflicting statements",
            proof.owner
        );
    }
    lines
}
