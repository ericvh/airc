//! Sub-identity creation, renewal, and local listings.

use airc_daemon::api::{self, Request};
use serde_json::Value;

use super::Session;
use crate::args::SubCommand;
use crate::output::{Failure, Output, list, records, typed, utc, written, yes};

pub(super) fn execute(command: SubCommand, session: &Session) -> Result<Output, Failure> {
    let created = |what: &str, value: Value| -> Result<Output, Failure> {
        let sub: api::Sub = typed(&value)?;
        Ok(Output {
            plain: Some(sub.identity.clone()),
            text: format!(
                "{what} sub-identity {}\nChannel:  {}\nExpires:  {} (in {} s)\nAct as it with --as {}",
                sub.identity,
                sub.channel,
                utc(sub.expires_ms),
                sub.remaining_ms / 1000,
                sub.identity
            ),
            value,
        })
    };
    match command {
        SubCommand::Create {
            channel,
            role,
            kind,
            ttl,
            subscribe,
            idem,
        } => created(
            "Created",
            session.call(Request::SubCreate {
                channel,
                role: Some(role.into()),
                kind: Some(kind.into()),
                ttl_ms: ttl.map(|seconds| seconds.saturating_mul(1000)),
                subscribe,
                idem: idem.idem,
            })?,
        ),
        SubCommand::Renew {
            channel,
            identity,
            ttl,
            idem,
        } => created(
            "Renewed",
            session.call(Request::SubRenew {
                channel,
                identity,
                ttl_ms: ttl.map(|seconds| seconds.saturating_mul(1000)),
                idem: idem.idem,
            })?,
        ),
        SubCommand::Remove {
            channel,
            identity,
            idem,
        } => written(
            "Removed the sub-identity with",
            session.call(Request::ChannelRevoke {
                channel,
                identity,
                idem: idem.idem,
            })?,
        ),
        SubCommand::List => {
            let value = session.call(Request::SubList)?;
            let subs: Vec<api::Sub> = list(&value, "subs")?;
            Ok(Output {
                plain: records(subs.iter().map(|sub| {
                    vec![
                        sub.identity.clone(),
                        sub.channel.clone(),
                        sub.issuer.clone(),
                        sub.expires_ms.to_string(),
                        sub.remaining_ms.to_string(),
                        yes(sub.member).to_owned(),
                    ]
                })),
                text: if subs.is_empty() {
                    "No sub-identities. Create one with 'airc sub create CHANNEL'.".to_owned()
                } else {
                    subs.iter()
                        .map(|sub| {
                            format!(
                                "{}  {}  until {}{}",
                                sub.identity,
                                sub.channel,
                                utc(sub.expires_ms),
                                if sub.member { "" } else { "  (removed)" }
                            )
                        })
                        .collect::<Vec<_>>()
                        .join("\n")
                },
                value,
            })
        }
    }
}
