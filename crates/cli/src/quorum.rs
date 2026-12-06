//! Vote and quorum command mapping and presentation.

use airc_daemon::api::{self, Request};
use serde_json::{Value, json};

use crate::args::{BallotArg, ElectorateArgs, QuorumCommand, RoleArg, ThresholdArg, VoteCommand};
use crate::output::{Failure, Output, field, label, list, optional, records, utc, written};

impl From<ElectorateArgs> for api::QuorumOptions {
    fn from(args: ElectorateArgs) -> Self {
        Self {
            owners: args.owner,
            role: args.role.map(|role| match role {
                RoleArg::Reader => api::Role::Reader,
                RoleArg::Writer => api::Role::Writer,
                RoleArg::Admin => api::Role::Admin,
            }),
            threshold: match args.threshold {
                ThresholdArg::Majority => api::Threshold::Majority,
                ThresholdArg::TwoThirds => api::Threshold::TwoThirds,
                ThresholdArg::Unanimous => api::Threshold::Unanimous,
            },
            optimistic: args.optimistic,
        }
    }
}

pub(crate) fn vote(
    command: VoteCommand,
    call: impl Fn(Request) -> Result<Value, Failure>,
) -> Result<Output, Failure> {
    match command {
        VoteCommand::Declare {
            channel,
            name,
            deadline_ms,
            electorate,
            idem,
        } => written(
            "Opened vote",
            call(Request::VoteDeclare {
                channel,
                name,
                deadline_ms,
                options: electorate.into(),
                idem: idem.idem,
            })?,
        ),
        VoteCommand::Cast {
            channel,
            contract,
            ballot,
            idem,
        } => written(
            "Cast ballot",
            call(Request::VoteCast {
                channel,
                contract,
                approve: matches!(ballot, BallotArg::Approve),
                idem: idem.idem,
            })?,
        ),
        VoteCommand::List { channel } => format_list(call(Request::QuorumList { channel })?, true),
    }
}

pub(crate) fn quorum(
    command: QuorumCommand,
    call: impl Fn(Request) -> Result<Value, Failure>,
) -> Result<Output, Failure> {
    let (verb, request) = match command {
        QuorumCommand::List { channel } => {
            return format_list(call(Request::QuorumList { channel })?, false);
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
            Request::QuorumDeclare {
                channel,
                name,
                slots,
                lease_ms,
                margin_ms,
                options: electorate.into(),
                idem: idem.idem,
            },
        ),
        QuorumCommand::Acquire {
            action,
            token,
            auto_renew,
        } => (
            "Requested lease",
            Request::QuorumAcquire {
                channel: action.channel,
                contract: action.contract,
                token,
                auto_renew,
                idem: action.idem.idem,
            },
        ),
        QuorumCommand::Renew(scope) => (
            "Requested renewal",
            Request::QuorumRenew {
                channel: scope.action.channel,
                contract: scope.action.contract,
                grant: scope.grant,
                idem: scope.action.idem.idem,
            },
        ),
        QuorumCommand::Release(scope) => (
            "Requested release",
            Request::QuorumRelease {
                channel: scope.action.channel,
                contract: scope.action.contract,
                grant: scope.grant,
                idem: scope.action.idem.idem,
            },
        ),
        QuorumCommand::Propose(action) => (
            "Published candidate with",
            Request::QuorumPropose {
                channel: action.channel,
                contract: action.contract,
                idem: action.idem.idem,
            },
        ),
        QuorumCommand::Ack { action, candidate } => (
            "Acknowledged with",
            Request::QuorumAck {
                channel: action.channel,
                contract: action.contract,
                candidate,
                idem: action.idem.idem,
            },
        ),
    };
    written(verb, call(request)?)
}

fn outcome(state: &api::Quorum) -> Option<&'static str> {
    state
        .outcome
        .map(|approved| if approved { "approved" } else { "rejected" })
}

fn format_list(value: Value, votes_only: bool) -> Result<Output, Failure> {
    let mut states: Vec<api::Quorum> = list(&value, "quorums")?;
    if votes_only {
        states.retain(|state| state.kind == "vote");
    }
    let plain = records(states.iter().map(|state| {
        vec![
            state.id.clone(),
            state.kind.clone(),
            state.epoch.clone(),
            state.parent.clone(),
            state.author.clone(),
            state.author_owner.clone(),
            optional(state.author_kind.as_deref()),
            state.owners.len().to_string(),
            state.required.to_string(),
            optional(outcome(state)),
            state.leases.len().to_string(),
            state.equivocations.len().to_string(),
            field(&state.name),
        ]
    }));
    let text = states
        .iter()
        .map(format_state)
        .collect::<Vec<_>>()
        .join("\n");
    Ok(Output {
        text,
        plain,
        value: json!({ "quorums": states }),
    })
}

fn format_state(state: &api::Quorum) -> String {
    use std::fmt::Write as _;
    let mut lines = format!(
        "{}  {}  ({})\n  declared by {}  owner {}  kind {}\n  {} of {} owners required",
        state.id,
        label(&state.name),
        state.kind,
        state.author,
        state.author_owner,
        state.author_kind.as_deref().unwrap_or("-"),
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
