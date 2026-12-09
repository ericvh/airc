//! Owner key history commands.

use std::path::Path;

use airc_api::api::{self, Request};
use airc_api::client::Client;
use airc_api::text;
use airc_crypto::Registry;
use airc_daemon::owner_history::{self, Transition};
use airc_proto::limits;
use airc_proto::owner::{OwnerChange, OwnerEndorsement, OwnerKeys, OwnerStatement};
use serde_json::{Value, json};

use super::{Passphrases, Session};
use crate::args::OwnerCommand;
use crate::files::{read_limited, save_new};
use crate::output::{Failure, Output, failure, optional, records, typed, yes};

pub(super) fn api_failure(error: api::Error) -> Failure {
    Failure { exit: 1, error }
}

/// The refusal of a malformed `what`.
pub(super) fn invalid(what: &str) -> impl FnOnce(airc_proto::Error) -> Failure + '_ {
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
    let bytes = read_limited(path, limits::MAX_OWNER_STATEMENT_FILE_BYTES, "statement")?;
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
    let file = save_new(to, &bytes, "statement")?;
    let mut value = statement_value(statement)?;
    value["file"] = file.clone().into();
    let owner = value["owner"].as_str().unwrap_or_default().to_owned();
    let text = format!(
        "Wrote the {} statement of {owner} to {file}\nEach signer endorses it with 'airc owner endorse {file} --to FILE'.",
        value["change"].as_str().unwrap_or_default()
    );
    Ok(Output::single(value, owner, text))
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
            let file = save_new(&to, &bytes, "endorsement")?;
            let mut value = statement_value(&statement)?;
            let signer = text::identity(endorsement.signer());
            value["signer"] = signer.clone().into();
            value["file"] = file.clone().into();
            let owner = value["owner"].as_str().unwrap_or_default().to_owned();
            let text = format!(
                "Endorsed the {} statement of {owner} as {signer}; wrote {file}",
                value["change"].as_str().unwrap_or_default()
            );
            Ok(Output::single(value, signer, text))
        }
        OwnerCommand::Submit {
            statement: path,
            endorsement,
        } => {
            let statement = read_statement(&path)?;
            let endorsements = endorsement
                .iter()
                .map(|path| read_limited(path, limits::MAX_OWNER_ENDORSEMENT_BYTES, "endorsement"))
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
            Ok(Output::single(
                serde_json::to_value(&history).expect("history serializes"),
                history.owner,
                text,
            ))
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
