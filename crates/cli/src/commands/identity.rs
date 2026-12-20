//! Identity creation, delegation, and key management.

use airc_api::api::{self, Request};
use airc_api::client::Client;
use airc_api::text;
use airc_daemon::identity;
use airc_daemon::state::Keys;
use airc_proto::ParticipantKind;
use airc_state::Paths;
use serde_json::{Value, json};

use super::{Passphrases, Session};
use crate::args::{IdentityCommand, KindArg, SuiteArg};
use crate::output::{Failure, Output, failure, now_ms, printable, typed};

pub(super) fn init(
    protect: bool,
    credential_store: bool,
    suite: SuiteArg,
    paths: &Paths,
    input: &Passphrases,
) -> Result<Output, Failure> {
    let passphrase = if protect {
        Some(input.choose(input.file.as_ref())?)
    } else {
        None
    };
    let suite = match suite {
        SuiteArg::Classic => airc_crypto::suites::Classic::ID,
        SuiteArg::PostQuantum => airc_crypto::suites::PostQuantum::ID,
        SuiteArg::Hybrid => airc_crypto::suites::Hybrid::ID,
    };
    if credential_store {
        Keys::create_in_credential_store(paths, suite)?;
    } else {
        Keys::create_with_suite(paths, suite, passphrase.as_ref())?;
    }
    let value = identity_value(paths, &identity::load(paths, now_ms())?);
    Ok(Output {
        plain: None,
        text: format!(
            "Created keys in {}\n{}\nStart the daemon with 'airc daemon run'.",
            paths.dir.display(),
            identity_text(&value)
        ),
        value,
    })
}

pub(super) fn execute(
    command: IdentityCommand,
    session: &Session,
    input: &Passphrases,
) -> Result<Output, Failure> {
    let paths = &session.paths;
    match command {
        IdentityCommand::SignAdmission { challenge } => {
            if session.acting.is_some() {
                return Err(failure(
                    "invalid_argument",
                    "use the state directory of the requester",
                ));
            }
            super::admission::sign(&challenge, paths, input)
        }
        IdentityCommand::VerifyAdmission {
            challenge,
            signature,
        } => super::admission::verify(&challenge, &signature),
        IdentityCommand::Show { no_name } => {
            let identity = identity::load(paths, now_ms())?;
            let mut value = identity_value(paths, &identity);
            if !no_name {
                name_from_daemon(paths, &identity, &mut value);
            }
            Ok(Output {
                plain: None,
                text: identity_text(&value),
                value,
            })
        }
        IdentityCommand::Delegate {
            contact,
            kind,
            expires_days,
            may_delegate,
            channel,
        } => {
            let argument = |what: &str| failure("invalid_argument", format!("invalid {what}"));
            let subject = text::parse_contact(&contact).ok_or_else(|| argument("contact"))?;
            let channels = channel
                .iter()
                .map(|token| text::parse_channel(token).ok_or_else(|| argument("channel")))
                .collect::<Result<Vec<_>, _>>()?;
            let now = now_ms();
            let terms = identity::Terms {
                kind: match kind {
                    KindArg::Agent => ParticipantKind::Agent,
                    KindArg::Human => ParticipantKind::Human,
                },
                may_delegate,
                channels,
                not_after_ms: terms_end(expires_days, now),
            };
            let passphrase = input.unlock(paths)?;
            let chain =
                identity::delegate(paths, passphrase.as_ref(), &subject.identity, terms, now)?;
            let token = text::delegation(&chain);
            let mut value = json!({
                "delegation": token,
                "subject": text::identity(&subject.identity),
                "not_after_ms": terms_end(expires_days, now),
            });
            let mut named = text::identity(&subject.identity);
            if let Some(name) = &subject.name {
                value["name"] = name.name.clone().into();
                value["name_source"] = api::name(&api::NameSource::Token).into();
                named.push_str(&format!("  {}", printable(&name.name)));
            }
            Ok(Output::single(
                value,
                token.clone(),
                format!(
                    "Delegation for {named}:\n{token}\nThe identity adopts it with 'airc identity adopt DELEGATION'."
                ),
            ))
        }
        IdentityCommand::Adopt { delegation } => {
            let offline_adopt = || -> Result<_, Failure> {
                let chain = text::parse_delegation(&delegation)
                    .ok_or_else(|| failure("invalid_argument", "invalid delegation"))?;
                let identity = identity::adopt(paths, &chain, now_ms())?;
                Ok(identity_value(paths, &identity))
            };
            let result = match Client::connect(paths) {
                Ok(mut client) => {
                    let request = Request::IdentityAdopt(api::op::IdentityAdopt {
                        delegation: delegation.clone(),
                    });
                    let value = match client.call_as::<api::Status>(&request) {
                        Ok(status) => json!({
                            "identity": status.identity,
                            "owner": status.owner,
                            "kind": status.kind,
                            "contact": status.contact,
                            "state_dir": paths.dir,
                        }),
                        Err(error) if error.unknown_operation("identity_adopt") => {
                            return Err(failure(
                                airc_api::api::code::INVALID_REQUEST,
                                "restart the daemon with this build to adopt a delegation",
                            ));
                        }
                        Err(error) => return Err(error.into()),
                    };
                    (value, true)
                }
                Err(_) => (offline_adopt()?, false),
            };
            let (mut value, reloaded) = result;
            value["daemon_reloaded"] = reloaded.into();
            Ok(Output {
                plain: None,
                text: format!("Adopted delegation\n{}", identity_text(&value)),
                value,
            })
        }
        IdentityCommand::Protect {
            new_passphrase_file,
            keyring,
        } => {
            let current = input.unlock(paths)?;
            let removed = if keyring {
                Keys::protect_with_stored_passphrase(paths, current.as_ref())?
            } else {
                let new = input.choose(new_passphrase_file.as_ref())?;
                Keys::protect(paths, current.as_ref(), Some(&new))?
            };
            Ok(Output {
                plain: None,
                value: json!({ "protected": true, "removed_backups": removed }),
                text: with_removed_backups(
                    "The secret keys are encrypted under the passphrase",
                    &removed,
                ),
            })
        }
        IdentityCommand::RotationProof { channel, former } => {
            let value = session.call(Request::IdentityRotationProof(
                api::op::IdentityRotationProof { channel, former },
            ))?;
            let consent: api::RotationOffer = typed(&value)?;
            Ok(Output::single(
                value,
                consent.rotation.clone(),
                consent.rotation,
            ))
        }
        IdentityCommand::Store => {
            let current = input.unlock(paths)?;
            let removed = Keys::move_to_credential_store(paths, current.as_ref())?;
            Ok(Output {
                plain: None,
                value: json!({ "key_storage": "credential_store", "removed_backups": removed }),
                text: with_removed_backups(
                    "Stored the private keys in the system credential store",
                    &removed,
                ),
            })
        }
        IdentityCommand::Unprotect => {
            let current = input.unlock(paths)?;
            Keys::protect(paths, current.as_ref(), None)?;
            Ok(Output {
                plain: None,
                value: json!({ "protected": false }),
                text: "The secret keys are stored unencrypted".to_owned(),
            })
        }
    }
}

/// `text`, then a line for each upgrade backup removed because it held the
/// secret keys in clear.
fn with_removed_backups(text: &str, removed: &[std::path::PathBuf]) -> String {
    let mut text = text.to_owned();
    for path in removed {
        text.push_str(&format!(
            "\nRemoved {}: an upgrade backup that held the secret keys in clear",
            path.display()
        ));
    }
    text
}

fn terms_end(expires_days: Option<u64>, now: u64) -> Option<u64> {
    expires_days.map(|days| now + days.saturating_mul(86_400_000))
}

/// Takes the contact token and the advertised name from the daemon serving
/// `paths`, when one runs as `identity` and its profile card has a name.
fn name_from_daemon(paths: &Paths, identity: &identity::Identity, value: &mut Value) {
    let Ok(mut client) = Client::connect(paths) else {
        return;
    };
    let Ok(status) = client.call_as::<api::Status>(&Request::Status) else {
        return;
    };
    if status.identity != text::identity(&identity.public) || status.sub.is_some() {
        return;
    }
    if let (Some(name), Some(source)) = (status.name, status.name_source) {
        value["contact"] = status.contact.into();
        value["name"] = name.into();
        value["name_source"] = api::name(&source).into();
    }
}

fn identity_value(paths: &Paths, identity: &identity::Identity) -> Value {
    json!({
        "identity": text::identity(&identity.public),
        "owner": text::identity(&identity.owner),
        "kind": identity.kind.map(|kind| api::name(&api::Kind::from(kind))),
        "contact": identity.contact(),
        "state_dir": paths.dir,
    })
}

fn identity_text(value: &Value) -> String {
    let field = |name: &str| value[name].as_str().unwrap_or_default().to_owned();
    let owner = match value["kind"].as_str() {
        Some(kind) => format!("{} ({kind})", field("owner")),
        None => "itself".to_owned(),
    };
    let identity = match value["name"].as_str() {
        Some(name) => format!("{}  {}", field("identity"), printable(name)),
        None => field("identity"),
    };
    format!(
        "Identity: {identity}\nOwner:    {owner}\nContact:  {}",
        field("contact")
    )
}
