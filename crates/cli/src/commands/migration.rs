//! Channel migration commands.

use std::path::Path;

use airc_api::api::{self, Request};
use airc_api::client::Client;
use airc_api::text;
use airc_crypto::Registry;
use airc_daemon::state::{Keys, MigrationAuthority};
use airc_proto::limits;
use airc_proto::migration::{
    MigrationApproval, MigrationBootstrap, MigrationHistory, MigrationPolicy, MigrationProposal,
    MigrationRoster,
};
use serde_json::{Value, json};

use super::owner::invalid;
use super::{Passphrases, Session};
use crate::args::{MigrationCommand, SuiteArg};
use crate::files::{read_limited, read_limited_hex, save_new, save_new_hex, to_file};
use crate::output::{Failure, Output, failure, optional, records, typed, yes};

fn suite_name(suite: SuiteArg) -> &'static str {
    match suite {
        SuiteArg::Classic => "classic",
        SuiteArg::PostQuantum => "post-quantum",
        SuiteArg::Hybrid => "hybrid",
    }
}

fn read_proposal(path: &Path) -> Result<MigrationProposal, Failure> {
    let bytes = read_limited(path, limits::MAX_MIGRATION_PROPOSAL_BYTES, "proposal")?;
    MigrationProposal::from_bytes(&bytes, &Registry::default()).map_err(invalid("proposal"))
}

fn proposal_output(proposal: api::MigrationProposal, value: Value, files: Value) -> Output {
    let mut value = value;
    for field in ["proposal", "history", "roster"] {
        if let Some(object) = value.as_object_mut() {
            object.remove(field);
        }
    }
    if !files.is_null() {
        value["files"] = files;
    }
    let seats = proposal
        .seats
        .iter()
        .map(|seat| {
            let standing = match (seat.standing, seat.role) {
                (api::MigrationStanding::Member, Some(role)) => api::name(&role),
                (standing, _) => api::name(&standing),
            };
            format!("  {standing:<9} {}  {}", seat.owner, seat.identity)
        })
        .collect::<Vec<_>>()
        .join("\n");
    let text = format!(
        "Migration {} of {} to {}\nBoundary: {} author logs\nSeats:\n{seats}",
        proposal.migration, proposal.channel, proposal.successor, proposal.authors
    );
    Output::single(value, proposal.migration, text)
}

fn status_text(status: &api::MigrationStatus) -> String {
    let mut lines = vec![format!("Channel:   {}", status.channel)];
    match &status.policy {
        Some(policy) => lines.push(format!(
            "Policy:    {} ({} of {}, {} faults)",
            policy.id,
            policy.threshold,
            policy.voters.len(),
            policy.max_faults
        )),
        None => lines.push("Policy:    none pinned".to_owned()),
    }
    if let Some(migration) = &status.migration {
        lines.push(format!("Cutover:   {migration}"));
    }
    if let Some(successor) = &status.successor {
        lines.push(format!("Successor: {successor}"));
    }
    if status.succession_disputed {
        lines.push("Successor: disputed by another certified cutover".to_owned());
    }
    if let Some(predecessor) = &status.predecessor {
        lines.push(format!("Succeeds:  {predecessor}"));
    }
    if let Some(missing) = status.missing_history {
        lines.push(format!("Missing:   {missing} history epochs"));
    }
    if let Some(pending) = status.pending_resends {
        lines.push(format!("Pending:   {pending} messages to resend"));
    }
    for abandoned in &status.abandoned {
        lines.push(format!("Abandoned: {abandoned}"));
    }
    lines.join("\n")
}

fn status_output(value: Value) -> Result<Output, Failure> {
    let status: api::MigrationStatus = typed(&value)?;
    Ok(Output {
        plain: records([vec![
            status.channel.clone(),
            optional(status.policy.as_ref().map(|policy| policy.id.as_str())),
            optional(status.migration.as_deref()),
            optional(status.successor.as_deref()),
            yes(status.succession_disputed).to_owned(),
            optional(status.predecessor.as_deref()),
            status.missing_history.unwrap_or(0).to_string(),
            status.pending_resends.unwrap_or(0).to_string(),
            status.abandoned.len().to_string(),
        ]]),
        text: status_text(&status),
        value,
    })
}

pub(super) fn migration(
    command: MigrationCommand,
    session: &Session,
    input: &Passphrases,
) -> Result<Output, Failure> {
    match command {
        MigrationCommand::Policy {
            channel,
            voter,
            threshold,
            faults,
            to,
        } => {
            let voters = voter
                .iter()
                .map(|pair| {
                    let (owner, authority) = pair
                        .split_once('=')
                        .ok_or_else(|| failure("invalid_argument", "a voter is OWNER=IDENTITY"))?;
                    Ok(api::MigrationVoter {
                        owner: owner.to_owned(),
                        authority: authority.to_owned(),
                    })
                })
                .collect::<Result<Vec<_>, Failure>>()?;
            let mut value = session.call(Request::MigrationPolicy(api::op::MigrationPolicy {
                channel,
                voters,
                threshold,
                max_faults: faults,
            }))?;
            let policy: api::MigrationPolicy = typed(&value)?;
            let file = to_file(&mut value, "policy", &to, "policy")?;
            let text = format!(
                "Wrote migration policy {} of {} ({} of {} votes, {} faults) to {file}\nEach original anchor approves it with 'airc migration approve {file} --to FILE'.",
                policy.id,
                policy.channel,
                policy.threshold,
                policy.voters.len(),
                policy.max_faults
            );
            Ok(Output::single(value, policy.id, text))
        }
        MigrationCommand::Approve { policy, to } => {
            let mut value = session.call(Request::MigrationApprove(api::op::MigrationApprove {
                policy: read_limited_hex(&policy, limits::MAX_MIGRATION_POLICY_BYTES, "policy")?,
            }))?;
            let approvals: api::MigrationApprovals = typed(&value)?;
            let file = to_file(&mut value, "approvals", &to, "approvals")?;
            let text = format!(
                "Approved migration policy {} of {} for {}; wrote {file}",
                approvals.id,
                approvals.channel,
                approvals.anchors.join(", ")
            );
            Ok(Output::single(value, approvals.id, text))
        }
        MigrationCommand::Bootstrap {
            policy,
            approval,
            to,
        } => {
            let registry = Registry::default();
            let bytes = read_limited(&policy, limits::MAX_MIGRATION_POLICY_BYTES, "policy")?;
            let policy =
                MigrationPolicy::from_bytes(&bytes, &registry).map_err(invalid("policy"))?;
            let mut approvals = Vec::new();
            for path in &approval {
                let bytes = read_limited(path, limits::MAX_MIGRATION_APPROVALS_BYTES, "approvals")?;
                approvals.extend(
                    MigrationApproval::list_from_bytes(&bytes).map_err(invalid("approvals"))?,
                );
            }
            let count = approvals.len();
            let id = policy.id(&registry).map_err(invalid("policy"))?;
            let channel = text::channel(policy.source());
            let bootstrap =
                MigrationBootstrap::new(policy, approvals).map_err(invalid("approvals"))?;
            let bytes = bootstrap.to_bytes().map_err(invalid("bootstrap"))?;
            let file = save_new(&to, &bytes, "bootstrap evidence")?;
            let id = text::hex(&id.0.bytes);
            let text = format!(
                "Wrote the bootstrap evidence of migration policy {id} of {channel} with {count} approvals to {file}"
            );
            let value = json!({
                "channel": channel,
                "id": id,
                "approvals": count,
                "file": file,
            });
            Ok(Output::single(value, id, text))
        }
        MigrationCommand::Pin {
            bootstrap,
            policy,
            id,
        } => {
            let value = session.call(Request::MigrationPin(api::op::MigrationPin {
                bootstrap: bootstrap
                    .map(|path| {
                        read_limited_hex(
                            &path,
                            limits::MAX_MIGRATION_BOOTSTRAP_BYTES,
                            "bootstrap evidence",
                        )
                    })
                    .transpose()?,
                policy: policy
                    .map(|path| {
                        read_limited_hex(&path, limits::MAX_MIGRATION_POLICY_BYTES, "policy")
                    })
                    .transpose()?,
                id,
            }))?;
            status_output(value)
        }
        MigrationCommand::Propose {
            channel,
            suite,
            name,
            max_hops,
            sub_ttl,
            max_subs,
            proposal,
            history,
            roster,
            leave_contracts,
        } => {
            let value = session.call(Request::MigrationPropose(api::op::MigrationPropose {
                channel,
                suite: suite.map(|suite| suite_name(suite).to_owned()),
                name,
                max_hops,
                sub_ttl_ms: sub_ttl.map(|seconds| seconds.saturating_mul(1000)),
                max_subs,
                leave_contracts,
            }))?;
            let drafted: api::MigrationProposal = typed(&value)?;
            let missing = || failure("connection_failed", "unexpected answer from the daemon");
            let files = json!({
                "proposal": save_new_hex(&proposal, drafted.proposal.as_deref().ok_or_else(missing)?, "proposal")?,
                "history": save_new_hex(&history, drafted.history.as_deref().ok_or_else(missing)?, "history evidence")?,
                "roster": save_new_hex(&roster, drafted.roster.as_deref().ok_or_else(missing)?, "roster")?,
            });
            Ok(proposal_output(drafted, value, files))
        }
        MigrationCommand::Check {
            proposal,
            history,
            roster,
            leave_contracts,
        } => {
            let value = session.call(Request::MigrationCheck(api::op::MigrationCheck {
                proposal: read_limited_hex(
                    &proposal,
                    limits::MAX_MIGRATION_PROPOSAL_BYTES,
                    "proposal",
                )?,
                history: read_limited_hex(
                    &history,
                    limits::MAX_MIGRATION_HISTORY_BYTES,
                    "history evidence",
                )?,
                roster: read_limited_hex(&roster, limits::MAX_MIGRATION_ROSTER_BYTES, "roster")?,
                leave_contracts,
            }))?;
            let checked: api::MigrationProposal = typed(&value)?;
            let mut output = proposal_output(checked, value, Value::Null);
            output.text = format!("The proposal holds on this daemon\n{}", output.text);
            Ok(output)
        }
        MigrationCommand::Vote {
            proposal,
            history,
            roster,
            policy,
            policy_id,
            to,
        } => {
            let paths = &session.paths;
            if Client::connect(paths).is_ok() {
                return Err(failure(
                    "daemon_already_running",
                    "a vote needs the daemon stopped: check the proposal with 'airc migration check', then stop it with 'airc daemon stop'",
                ));
            }
            let registry = Registry::default();
            let proposal = read_proposal(&proposal)?;
            let bytes = read_limited(
                &history,
                limits::MAX_MIGRATION_HISTORY_BYTES,
                "history evidence",
            )?;
            let history =
                MigrationHistory::from_bytes(&bytes, &registry).map_err(invalid("history"))?;
            let bytes = read_limited(&roster, limits::MAX_MIGRATION_ROSTER_BYTES, "roster")?;
            let roster =
                MigrationRoster::from_bytes(&bytes, &registry).map_err(invalid("roster"))?;
            let passphrase = input.unlock(paths)?;
            let keys = Keys::load(paths, passphrase.as_ref())?;
            let mut authority = MigrationAuthority::open(paths, registry.clone())?;
            if let (Some(policy), Some(expected)) = (policy, policy_id) {
                let bytes = read_limited(&policy, limits::MAX_MIGRATION_POLICY_BYTES, "policy")?;
                let policy =
                    MigrationPolicy::from_bytes(&bytes, &registry).map_err(invalid("policy"))?;
                let id = policy.id(&registry).map_err(invalid("policy"))?;
                if text::hex(&id.0.bytes) != expected.to_ascii_lowercase() {
                    return Err(failure(
                        "invalid_argument",
                        "the policy file does not have the given policy ID",
                    ));
                }
                authority.pin_policy(&id, &policy)?;
            }
            let vote = authority.vote(&proposal, &history, &roster, &keys.identity)?;
            let bytes = vote.to_bytes().map_err(invalid("vote"))?;
            let file = save_new(&to, &bytes, "vote")?;
            let migration =
                text::hex(&proposal.id(&registry).map_err(invalid("proposal"))?.0.bytes);
            let channel = text::channel(&proposal.source);
            let text = format!("Voted for migration {migration} of {channel}; wrote {file}");
            let value = json!({
                "channel": channel,
                "migration": migration,
                "successor": text::channel(&proposal.successor),
                "position": vote.position(),
                "file": file,
            });
            Ok(Output::single(value, migration, text))
        }
        MigrationCommand::Certify { proposal, vote, to } => {
            let votes = vote
                .iter()
                .map(|path| read_limited_hex(path, limits::MAX_MIGRATION_VOTE_BYTES, "vote"))
                .collect::<Result<Vec<_>, _>>()?;
            let mut value = session.call(Request::MigrationCertify(api::op::MigrationCertify {
                proposal: read_limited_hex(
                    &proposal,
                    limits::MAX_MIGRATION_PROPOSAL_BYTES,
                    "proposal",
                )?,
                votes,
            }))?;
            let certificate: api::MigrationCertificate = typed(&value)?;
            let file = to_file(&mut value, "certificate", &to, "certificate")?;
            let text = format!(
                "Certified migration {} of {} to {} with {} votes; wrote {file}\nApply it with 'airc channel migrate --certificate {file} --history FILE --roster FILE'.",
                certificate.migration,
                certificate.channel,
                certificate.successor,
                certificate.votes
            );
            Ok(Output::single(value, certificate.migration, text))
        }
        MigrationCommand::PrepareActivation {
            certificate,
            roster,
            to,
        } => {
            let mut value =
                session.call(Request::MigrationActivation(api::op::MigrationActivation {
                    certificate: read_limited_hex(
                        &certificate,
                        limits::MAX_MIGRATION_CERTIFICATE_BYTES,
                        "certificate",
                    )?,
                    roster: read_limited_hex(
                        &roster,
                        limits::MAX_MIGRATION_ROSTER_BYTES,
                        "roster",
                    )?,
                }))?;
            let prepared: api::MigrationActivation = typed(&value)?;
            let file = to_file(&mut value, "activation", &to, "activation")?;
            let text = format!(
                "Wrote the genesis and {} grants of {}, the successor of {}, to {file}\nOnce the cutover applies, any daemon that applied it starts the successor with 'airc migration activate {file}'.",
                prepared.entries.saturating_sub(1),
                prepared.successor,
                prepared.channel
            );
            Ok(Output::single(value, prepared.successor, text))
        }
        MigrationCommand::Activate { activation } => {
            let value = session.call(Request::MigrationActivate(api::op::MigrationActivate {
                activation: read_limited_hex(
                    &activation,
                    limits::MAX_SUCCESSOR_ACTIVATION_BYTES,
                    "activation",
                )?,
            }))?;
            let channel: api::Channel = typed(&value)?;
            let text = format!("Started {}", channel.channel);
            Ok(Output::single(value, channel.channel, text))
        }
        MigrationCommand::Abandon {
            channel,
            migration,
            policy,
            policy_id,
            to,
        } => {
            let paths = &session.paths;
            if Client::connect(paths).is_ok() {
                return Err(failure(
                    "daemon_already_running",
                    "an abandonment needs the daemon stopped: stop it with 'airc daemon stop'",
                ));
            }
            let registry = Registry::default();
            let source = text::parse_channel(&channel)
                .ok_or_else(|| failure("invalid_argument", "the channel is a ch:… token"))?;
            let abandoned = migration
                .iter()
                .map(|hex| {
                    text::unhex(hex)
                        .and_then(|bytes| airc_crypto::DigestBytes::new(&bytes))
                        .map(|bytes| {
                            airc_proto::migration::MigrationId(airc_crypto::Digest {
                                suite: source.suite(),
                                bytes,
                            })
                        })
                        .ok_or_else(|| failure("invalid_argument", "a migration ID is hexadecimal"))
                })
                .collect::<Result<Vec<_>, Failure>>()?;
            let passphrase = input.unlock(paths)?;
            let keys = Keys::load(paths, passphrase.as_ref())?;
            let mut authority = MigrationAuthority::open(paths, registry.clone())?;
            if let (Some(policy), Some(expected)) = (policy, policy_id) {
                let bytes = read_limited(&policy, limits::MAX_MIGRATION_POLICY_BYTES, "policy")?;
                let policy =
                    MigrationPolicy::from_bytes(&bytes, &registry).map_err(invalid("policy"))?;
                let id = policy.id(&registry).map_err(invalid("policy"))?;
                if text::hex(&id.0.bytes) != expected.to_ascii_lowercase() {
                    return Err(failure(
                        "invalid_argument",
                        "the policy file does not have the given policy ID",
                    ));
                }
                authority.pin_policy(&id, &policy)?;
            }
            let (abandonment, signature) = authority.abandon(&source, abandoned, &keys.identity)?;
            let bytes = signature.to_bytes().map_err(invalid("signature"))?;
            let file = save_new(&to, &bytes, "abandonment signature")?;
            let channel = text::channel(&source);
            let ids: Vec<String> = abandonment
                .abandoned()
                .iter()
                .map(|id| text::hex(&id.0.bytes))
                .collect();
            let text = format!(
                "Abandoned {} migration proposals of {channel}; wrote {file}",
                ids.len()
            );
            let value = json!({
                "channel": channel,
                "abandoned": ids,
                "position": signature.position(),
                "locked": signature.locked().map(|id| text::hex(&id.0.bytes)),
                "file": file,
            });
            Ok(Output::single(value, channel, text))
        }
        MigrationCommand::Unlock {
            channel,
            migration,
            signature,
        } => {
            let signatures = signature
                .iter()
                .map(|path| read_limited_hex(path, limits::MAX_MIGRATION_VOTE_BYTES, "signature"))
                .collect::<Result<Vec<_>, _>>()?;
            status_output(
                session.call(Request::MigrationUnlock(api::op::MigrationUnlock {
                    channel,
                    migrations: migration,
                    signatures,
                }))?,
            )
        }
        MigrationCommand::Status { channel } => status_output(session.call(
            Request::MigrationStatus(api::op::MigrationStatus { channel }),
        )?),
    }
}
