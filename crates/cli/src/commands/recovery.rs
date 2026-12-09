//! Owner key history and migration commands.

use std::path::Path;

use airc_api::api::{self, Request};
use airc_api::client::Client;
use airc_api::text;
use airc_crypto::Registry;
use airc_daemon::owner_history::{self, Transition};
use airc_daemon::state::{Keys, MigrationAuthority};
use airc_proto::limits;
use airc_proto::migration::{
    MigrationApproval, MigrationBootstrap, MigrationHistory, MigrationPolicy, MigrationProposal,
    MigrationRoster,
};
use airc_proto::owner::{OwnerChange, OwnerEndorsement, OwnerKeys, OwnerStatement};
use serde_json::{Value, json};

use super::{Passphrases, Session};
use crate::args::{MigrationCommand, OwnerCommand, SuiteArg};
use crate::output::{Failure, Output, failure, optional, records, typed, yes};

fn api_failure(error: api::Error) -> Failure {
    Failure { exit: 1, error }
}

fn read(path: &Path, limit: usize, what: &str) -> Result<Vec<u8>, Failure> {
    crate::files::read_bounded(path, limit, what, &format!("{what} exceeds {limit} bytes"))
}

fn read_hex(path: &Path, limit: usize, what: &str) -> Result<String, Failure> {
    read(path, limit, what).map(|bytes| text::hex(&bytes))
}

fn save(path: &Path, bytes: &[u8], what: &str) -> Result<String, Failure> {
    crate::files::write_new(path, bytes)
        .map_err(|error| failure("invalid_argument", format!("cannot save {what}: {error}")))?;
    Ok(path.display().to_string())
}

fn save_hex(path: &Path, hex: &str, what: &str) -> Result<String, Failure> {
    let bytes = text::unhex(hex)
        .ok_or_else(|| failure("connection_failed", format!("unexpected {what} data")))?;
    save(path, &bytes, what)
}

fn invalid(what: &str) -> impl FnOnce(airc_proto::Error) -> Failure + '_ {
    move |error| failure("invalid_argument", format!("{what}: {error}"))
}

fn identities(tokens: &[String]) -> Result<Vec<airc_crypto::PublicKey>, Failure> {
    tokens
        .iter()
        .map(|token| {
            text::parse_identity(token)
                .ok_or_else(|| failure("invalid_argument", format!("invalid identity {token}")))
        })
        .collect()
}

fn replacement(contact: &str) -> Result<OwnerKeys, Failure> {
    let contact = text::parse_contact(contact)
        .ok_or_else(|| failure("invalid_argument", "invalid contact"))?;
    Ok(OwnerKeys {
        signing: contact.identity,
        encapsulation: contact.kem,
    })
}

fn owner_arg(token: Option<&str>) -> Result<Option<airc_proto::owner::OwnerId>, Failure> {
    token
        .map(|token| {
            text::parse_owner(token).ok_or_else(|| failure("invalid_argument", "invalid owner"))
        })
        .transpose()
}

fn change_name(change: &OwnerChange) -> &'static str {
    match change {
        OwnerChange::Enroll { .. } => "enroll",
        OwnerChange::Rotate { .. } => "rotate",
        OwnerChange::Recover { .. } => "recover",
        OwnerChange::SetRecovery { .. } => "set_recovery",
    }
}

fn read_statement(path: &Path) -> Result<OwnerStatement, Failure> {
    let bytes = read(path, limits::MAX_OWNER_STATEMENT_FILE_BYTES, "statement")?;
    OwnerStatement::from_bytes(&bytes, &Registry::default()).map_err(invalid("statement"))
}

/// What a written or read statement is about, for every command's output.
fn statement_value(statement: &OwnerStatement) -> Result<Value, Failure> {
    let registry = Registry::default();
    let owner = statement.owner(&registry).map_err(invalid("statement"))?;
    let signers = statement.signers(&registry).map_err(invalid("statement"))?;
    Ok(json!({
        "owner": text::owner(&owner),
        "change": change_name(statement.change()),
        "keys": signers.keys.iter().map(text::identity).collect::<Vec<_>>(),
        "policies": signers.policies.iter().map(|policy| json!({
            "threshold": policy.threshold(),
            "signers": policy.signers().iter().map(text::identity).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
    }))
}

fn drafted(statement: &OwnerStatement, to: &Path) -> Result<Output, Failure> {
    let bytes = statement.to_bytes().map_err(invalid("statement"))?;
    let file = save(to, &bytes, "statement")?;
    let mut value = statement_value(statement)?;
    value["file"] = file.clone().into();
    let owner = value["owner"].as_str().unwrap_or_default().to_owned();
    Ok(Output {
        plain: Some(owner.clone()),
        text: format!(
            "Wrote the {} statement of {owner} to {file}\nEach signer endorses it with 'airc owner endorse {file} --to FILE'.",
            value["change"].as_str().unwrap_or_default()
        ),
        value,
    })
}

pub(super) fn owner(
    command: OwnerCommand,
    session: &Session,
    input: &Passphrases,
) -> Result<Output, Failure> {
    let paths = &session.paths;
    match command {
        OwnerCommand::Enroll {
            recovery,
            threshold,
            to,
        } => {
            let statement =
                owner_history::draft_enrollment(paths, identities(&recovery)?, threshold)
                    .map_err(api_failure)?;
            drafted(&statement, &to)
        }
        OwnerCommand::Rotate {
            replacement: contact,
            owner,
            to,
        } => {
            let statement = owner_history::draft_transition(
                paths,
                owner_arg(owner.as_deref())?.as_ref(),
                replacement(&contact)?,
                Transition::Rotate,
            )
            .map_err(api_failure)?;
            drafted(&statement, &to)
        }
        OwnerCommand::Recover {
            owner,
            replacement: contact,
            to,
        } => {
            let statement = owner_history::draft_transition(
                paths,
                owner_arg(Some(&owner))?.as_ref(),
                replacement(&contact)?,
                Transition::Recover,
            )
            .map_err(api_failure)?;
            drafted(&statement, &to)
        }
        OwnerCommand::SetRecovery {
            replacement: contact,
            recovery,
            threshold,
            owner,
            to,
        } => {
            let statement = owner_history::draft_transition(
                paths,
                owner_arg(owner.as_deref())?.as_ref(),
                replacement(&contact)?,
                Transition::SetRecovery(identities(&recovery)?, threshold),
            )
            .map_err(api_failure)?;
            drafted(&statement, &to)
        }
        OwnerCommand::Endorse { statement, to } => {
            let statement = read_statement(&statement)?;
            let passphrase = input.unlock(paths)?;
            let endorsement = owner_history::endorse(paths, passphrase.as_ref(), &statement)
                .map_err(api_failure)?;
            let bytes = endorsement.to_bytes().map_err(invalid("endorsement"))?;
            let file = save(&to, &bytes, "endorsement")?;
            let mut value = statement_value(&statement)?;
            let signer = text::identity(endorsement.signer());
            value["signer"] = signer.clone().into();
            value["file"] = file.clone().into();
            let owner = value["owner"].as_str().unwrap_or_default().to_owned();
            Ok(Output {
                plain: Some(signer.clone()),
                text: format!(
                    "Endorsed the {} statement of {owner} as {signer}; wrote {file}",
                    value["change"].as_str().unwrap_or_default()
                ),
                value,
            })
        }
        OwnerCommand::Submit {
            statement: path,
            endorsement,
        } => {
            let statement = read_statement(&path)?;
            let endorsements = endorsement
                .iter()
                .map(|path| read(path, limits::MAX_OWNER_ENDORSEMENT_BYTES, "endorsement"))
                .collect::<Result<Vec<_>, _>>()?;
            let history = match Client::connect(paths) {
                Ok(_) => typed(&session.call(Request::OwnerSubmit {
                    statement: text::hex(&statement.to_bytes().map_err(invalid("statement"))?),
                    endorsements: endorsements.iter().map(|bytes| text::hex(bytes)).collect(),
                })?)?,
                Err(_) => {
                    let endorsements = endorsements
                        .iter()
                        .map(|bytes| {
                            OwnerEndorsement::from_bytes(bytes).map_err(invalid("endorsement"))
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    owner_history::submit(paths, &statement, endorsements).map_err(api_failure)?
                }
            };
            let text = format!(
                "Pinned {} records of {}\n{}",
                history.records.len(),
                history.owner,
                owner_text(&history)
            );
            Ok(Output {
                plain: Some(history.owner.clone()),
                text,
                value: serde_json::to_value(&history).expect("history serializes"),
            })
        }
        OwnerCommand::Show { owner } => {
            let value = session.call(Request::OwnerShow { owner })?;
            let owners: Vec<api::OwnerHistory> = crate::output::list(&value, "owners")?;
            let text = if owners.is_empty() {
                "This daemon pins no owner key history".to_owned()
            } else {
                owners
                    .iter()
                    .map(owner_text)
                    .collect::<Vec<_>>()
                    .join("\n\n")
            };
            Ok(Output {
                plain: records(owners.iter().map(|owner| {
                    vec![
                        owner.owner.clone(),
                        api::name(&owner.state),
                        optional(owner.identity.as_deref()),
                        owner.records.len().to_string(),
                        owner.retired.join(","),
                        owner
                            .conflict
                            .map_or_else(|| "-".to_owned(), |c| api::name(&c)),
                        yes(owner.mine).to_owned(),
                    ]
                })),
                text,
                value,
            })
        }
    }
}

fn owner_text(owner: &api::OwnerHistory) -> String {
    let mut lines = vec![format!("Owner:    {}", owner.owner)];
    match (&owner.identity, owner.conflict) {
        (Some(identity), _) => lines.push(format!("Active:   {identity}")),
        (None, conflict) => lines.push(format!(
            "Disputed: competing {}s",
            conflict.map_or_else(|| "record".to_owned(), |c| api::name(&c))
        )),
    }
    if let Some(policy) = &owner.recovery {
        lines.push(format!(
            "Recovery: {} of {}",
            policy.threshold,
            policy.signers.join(", ")
        ));
    }
    for record in &owner.records {
        lines.push(format!(
            "  {:>3}  {:<12} {}",
            record.sequence,
            api::name(&record.change),
            record.identity
        ));
    }
    for key in &owner.retired {
        lines.push(format!("Retired:  {key}"));
    }
    lines.join("\n")
}

fn suite_name(suite: SuiteArg) -> &'static str {
    match suite {
        SuiteArg::Classic => "classic",
        SuiteArg::PostQuantum => "post-quantum",
        SuiteArg::Hybrid => "hybrid",
    }
}

fn read_proposal(path: &Path) -> Result<MigrationProposal, Failure> {
    let bytes = read(path, limits::MAX_MIGRATION_PROPOSAL_BYTES, "proposal")?;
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
    Output {
        plain: Some(proposal.migration.clone()),
        text: format!(
            "Migration {} of {} to {}\nBoundary: {} author logs\nSeats:\n{seats}",
            proposal.migration, proposal.channel, proposal.successor, proposal.authors
        ),
        value,
    }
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
            let mut value = session.call(Request::MigrationPolicy {
                channel,
                voters,
                threshold,
                max_faults: faults,
            })?;
            let policy: api::MigrationPolicy = typed(&value)?;
            let file = save_hex(&to, &policy.policy, "policy")?;
            value.as_object_mut().map(|object| object.remove("policy"));
            value["file"] = file.clone().into();
            Ok(Output {
                plain: Some(policy.id.clone()),
                text: format!(
                    "Wrote migration policy {} of {} ({} of {} votes, {} faults) to {file}\nEach original anchor approves it with 'airc migration approve {file} --to FILE'.",
                    policy.id,
                    policy.channel,
                    policy.threshold,
                    policy.voters.len(),
                    policy.max_faults
                ),
                value,
            })
        }
        MigrationCommand::Approve { policy, to } => {
            let mut value = session.call(Request::MigrationApprove {
                policy: read_hex(&policy, limits::MAX_MIGRATION_POLICY_BYTES, "policy")?,
            })?;
            let approvals: api::MigrationApprovals = typed(&value)?;
            let file = save_hex(&to, &approvals.approvals, "approvals")?;
            value
                .as_object_mut()
                .map(|object| object.remove("approvals"));
            value["file"] = file.clone().into();
            Ok(Output {
                plain: Some(approvals.id.clone()),
                text: format!(
                    "Approved migration policy {} of {} for {}; wrote {file}",
                    approvals.id,
                    approvals.channel,
                    approvals.anchors.join(", ")
                ),
                value,
            })
        }
        MigrationCommand::Bootstrap {
            policy,
            approval,
            to,
        } => {
            let registry = Registry::default();
            let bytes = read(&policy, limits::MAX_MIGRATION_POLICY_BYTES, "policy")?;
            let policy =
                MigrationPolicy::from_bytes(&bytes, &registry).map_err(invalid("policy"))?;
            let mut approvals = Vec::new();
            for path in &approval {
                let bytes = read(path, limits::MAX_MIGRATION_APPROVALS_BYTES, "approvals")?;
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
            let file = save(&to, &bytes, "bootstrap evidence")?;
            let id = text::hex(&id.0.bytes);
            Ok(Output {
                plain: Some(id.clone()),
                text: format!(
                    "Wrote the bootstrap evidence of migration policy {id} of {channel} with {count} approvals to {file}"
                ),
                value: json!({
                    "channel": channel,
                    "id": id,
                    "approvals": count,
                    "file": file,
                }),
            })
        }
        MigrationCommand::Pin {
            bootstrap,
            policy,
            id,
        } => {
            let value = session.call(Request::MigrationPin {
                bootstrap: bootstrap
                    .map(|path| {
                        read_hex(
                            &path,
                            limits::MAX_MIGRATION_BOOTSTRAP_BYTES,
                            "bootstrap evidence",
                        )
                    })
                    .transpose()?,
                policy: policy
                    .map(|path| read_hex(&path, limits::MAX_MIGRATION_POLICY_BYTES, "policy"))
                    .transpose()?,
                id,
            })?;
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
        } => {
            let value = session.call(Request::MigrationPropose {
                channel,
                suite: suite.map(|suite| suite_name(suite).to_owned()),
                name,
                max_hops,
                sub_ttl_ms: sub_ttl.map(|seconds| seconds.saturating_mul(1000)),
                max_subs,
            })?;
            let drafted: api::MigrationProposal = typed(&value)?;
            let missing = || failure("connection_failed", "unexpected answer from the daemon");
            let files = json!({
                "proposal": save_hex(&proposal, drafted.proposal.as_deref().ok_or_else(missing)?, "proposal")?,
                "history": save_hex(&history, drafted.history.as_deref().ok_or_else(missing)?, "history evidence")?,
                "roster": save_hex(&roster, drafted.roster.as_deref().ok_or_else(missing)?, "roster")?,
            });
            Ok(proposal_output(drafted, value, files))
        }
        MigrationCommand::Check {
            proposal,
            history,
            roster,
        } => {
            let value = session.call(Request::MigrationCheck {
                proposal: read_hex(&proposal, limits::MAX_MIGRATION_PROPOSAL_BYTES, "proposal")?,
                history: read_hex(
                    &history,
                    limits::MAX_MIGRATION_HISTORY_BYTES,
                    "history evidence",
                )?,
                roster: read_hex(&roster, limits::MAX_MIGRATION_ROSTER_BYTES, "roster")?,
            })?;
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
            let bytes = read(
                &history,
                limits::MAX_MIGRATION_HISTORY_BYTES,
                "history evidence",
            )?;
            let history =
                MigrationHistory::from_bytes(&bytes, &registry).map_err(invalid("history"))?;
            let bytes = read(&roster, limits::MAX_MIGRATION_ROSTER_BYTES, "roster")?;
            let roster =
                MigrationRoster::from_bytes(&bytes, &registry).map_err(invalid("roster"))?;
            let passphrase = input.unlock(paths)?;
            let keys = Keys::load(paths, passphrase.as_ref())?;
            let mut authority = MigrationAuthority::open(paths, registry.clone())
                .map_err(|error| api_failure(error.api()))?;
            if let (Some(policy), Some(expected)) = (policy, policy_id) {
                let bytes = read(&policy, limits::MAX_MIGRATION_POLICY_BYTES, "policy")?;
                let policy =
                    MigrationPolicy::from_bytes(&bytes, &registry).map_err(invalid("policy"))?;
                let id = policy.id(&registry).map_err(invalid("policy"))?;
                if text::hex(&id.0.bytes) != expected.to_ascii_lowercase() {
                    return Err(failure(
                        "invalid_argument",
                        "the policy file does not have the given policy ID",
                    ));
                }
                authority
                    .pin_policy(&id, &policy)
                    .map_err(|error| api_failure(error.api()))?;
            }
            let vote = authority
                .vote(&proposal, &history, &roster, &keys.identity)
                .map_err(|error| api_failure(error.api()))?;
            let bytes = vote.to_bytes().map_err(invalid("vote"))?;
            let file = save(&to, &bytes, "vote")?;
            let migration =
                text::hex(&proposal.id(&registry).map_err(invalid("proposal"))?.0.bytes);
            let channel = text::channel(&proposal.source);
            Ok(Output {
                plain: Some(migration.clone()),
                text: format!("Voted for migration {migration} of {channel}; wrote {file}"),
                value: json!({
                    "channel": channel,
                    "migration": migration,
                    "successor": text::channel(&proposal.successor),
                    "position": vote.position(),
                    "file": file,
                }),
            })
        }
        MigrationCommand::Certify { proposal, vote, to } => {
            let votes = vote
                .iter()
                .map(|path| read_hex(path, limits::MAX_MIGRATION_VOTE_BYTES, "vote"))
                .collect::<Result<Vec<_>, _>>()?;
            let mut value = session.call(Request::MigrationCertify {
                proposal: read_hex(&proposal, limits::MAX_MIGRATION_PROPOSAL_BYTES, "proposal")?,
                votes,
            })?;
            let certificate: api::MigrationCertificate = typed(&value)?;
            let file = save_hex(&to, &certificate.certificate, "certificate")?;
            value
                .as_object_mut()
                .map(|object| object.remove("certificate"));
            value["file"] = file.clone().into();
            Ok(Output {
                plain: Some(certificate.migration.clone()),
                text: format!(
                    "Certified migration {} of {} to {} with {} votes; wrote {file}\nApply it with 'airc channel migrate --certificate {file} --history FILE --roster FILE'.",
                    certificate.migration,
                    certificate.channel,
                    certificate.successor,
                    certificate.votes
                ),
                value,
            })
        }
        MigrationCommand::Status { channel } => {
            status_output(session.call(Request::MigrationStatus { channel })?)
        }
    }
}
