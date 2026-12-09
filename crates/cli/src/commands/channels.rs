//! Channel lifecycle, membership, and retention commands.

use airc_api::api::{self, Request};
use airc_api::text;
use serde_json::Value;

use super::Session;
use crate::args::{ChannelCommand, HistoryCommand};
use crate::output::{
    Failure, Output, label, list, optional, printable, records, short, typed, utc, written, yes,
};

pub(super) fn execute(command: ChannelCommand, session: &Session) -> Result<Output, Failure> {
    match command {
        ChannelCommand::Rotate {
            channel,
            rotation,
            idem,
        } => written(
            "Rotated",
            session.call(Request::ChannelRotate {
                channel,
                rotation,
                idem: idem.idem,
            })?,
        ),
        ChannelCommand::Forge {
            channel,
            sub,
            github,
            gitlab,
            url,
            clear,
            idem,
        } => {
            let forge = (!clear).then(|| {
                let (provider, repository, default) = match (github, gitlab) {
                    (Some(repository), _) => {
                        (api::ForgeProvider::Github, repository, "https://github.com")
                    }
                    (None, repository) => (
                        api::ForgeProvider::Gitlab,
                        repository.unwrap_or_default(),
                        "https://gitlab.com",
                    ),
                };
                api::Forge {
                    provider,
                    base_url: url.unwrap_or_else(|| default.to_owned()),
                    repository: Some(repository),
                }
            });
            written(
                if clear { "Cleared with" } else { "Set with" },
                session.call(Request::ChannelForge {
                    channel,
                    sub,
                    forge,
                    idem: idem.idem,
                })?,
            )
        }
        ChannelCommand::Policy {
            channel,
            edits,
            operator_retraction,
            idem,
        } => {
            if edits.is_some() || operator_retraction.is_some() {
                return written(
                    "Set with",
                    session.call(Request::ChannelPolicySet {
                        channel,
                        edits,
                        operator_retraction,
                        idem: idem.idem,
                    })?,
                );
            }
            let value = session.call(Request::ChannelPolicy { channel })?;
            let policy: api::ChannelPolicy = typed(&value)?;
            let allowed = |on: bool| if on { "allowed" } else { "denied" };
            Ok(Output {
                plain: Some(format!(
                    "{}\t{}",
                    yes(policy.edits),
                    yes(policy.operator_retraction)
                )),
                text: format!(
                    "Edits {}, operator retraction {}",
                    allowed(policy.edits),
                    allowed(policy.operator_retraction)
                ),
                value,
            })
        }
        ChannelCommand::Retention { channel } => {
            retention_output(session.call(Request::ChannelRetention { channel })?)
        }
        ChannelCommand::Retain {
            channel,
            since_ms,
            idem,
            ..
        } => retention_output(session.call(Request::ChannelRetain {
            channel,
            since_ms,
            idem: idem.idem,
        })?),
        ChannelCommand::Create {
            name,
            observer,
            max_hops,
            sub_ttl,
            max_subs,
            idem,
        } => {
            let value = session.call(Request::ChannelCreate {
                name,
                observers: observer,
                max_hops: Some(max_hops),
                sub_ttl_ms: Some(sub_ttl.saturating_mul(1000)),
                max_subs: Some(max_subs),
                idem: idem.idem,
            })?;
            let channel: api::Channel = typed(&value)?;
            Ok(Output {
                plain: Some(channel.channel.clone()),
                text: format!("Created channel {}", channel.channel),
                value,
            })
        }
        ChannelCommand::Join { channel } => {
            let inviter = text::parse_invite(&channel)
                .and_then(|invite| invite.name)
                .map(|name| {
                    format!(
                        ", invited by {} (in a token of {})",
                        printable(&name.name),
                        short(&text::identity(&name.identity))
                    )
                });
            let value = session.call(Request::ChannelJoin { channel })?;
            let channel: api::Channel = typed(&value)?;
            Ok(Output {
                plain: Some(channel.channel.clone()),
                text: format!(
                    "Tracking channel {}{}",
                    channel.channel,
                    inviter.unwrap_or_default()
                ),
                value,
            })
        }
        ChannelCommand::Migrate {
            certificate,
            history,
            roster,
            bootstrap,
        } => {
            let value = session.call(Request::ChannelMigrate {
                certificate: evidence(&certificate)?,
                history: evidence(&history)?,
                roster: evidence(&roster)?,
                bootstrap: bootstrap.as_deref().map(evidence).transpose()?,
            })?;
            let channel: api::Channel = typed(&value)?;
            let text = match &channel.successor {
                Some(successor) => format!(
                    "Channel {} is closed. New entries go to {successor}",
                    channel.channel
                ),
                None => format!(
                    "Channel {} is closed. Another certified cutover disputes its successor",
                    channel.channel
                ),
            };
            Ok(Output {
                plain: Some(channel.successor.unwrap_or_else(|| "-".to_owned())),
                text,
                value,
            })
        }
        ChannelCommand::History { command } => history(command, session),
        ChannelCommand::Invite {
            channel,
            role,
            history,
            ttl,
            uses,
            no_name,
        } => {
            let mut value = session.call(Request::ChannelInvite {
                channel,
                role: role.into(),
                history: history.into(),
                ttl_ms: ttl.saturating_mul(1000),
                uses,
            })?;
            let mut invite: api::Invite = typed(&value)?;
            if no_name && let Some(unnamed) = invite.unnamed_invite.take() {
                invite.invite = unnamed;
                value["invite"] = invite.invite.clone().into();
                if let Some(object) = value.as_object_mut() {
                    object.remove("unnamed_invite");
                }
            }
            Ok(Output {
                plain: None,
                text: invite.invite,
                value,
            })
        }
        ChannelCommand::List => {
            let value = session.call(Request::ChannelList)?;
            let channels: Vec<api::Channel> = list(&value, "channels")?;
            Ok(Output::listing(
                value,
                &channels,
                |c| {
                    vec![
                        c.channel.clone(),
                        api::name(&c.kind),
                        yes(c.member).to_owned(),
                        c.unread.to_string(),
                        c.cursor.to_string(),
                        optional(c.name.as_deref()),
                    ]
                },
                channel_line,
                Some("No channels. Create one with 'airc channel create NAME'."),
            ))
        }
        ChannelCommand::Direct { identity } => {
            let value = session.call(Request::ChannelDirect { identity })?;
            let channel: api::Channel = typed(&value)?;
            Ok(Output {
                plain: Some(channel.channel.clone()),
                text: format!("Opened {}", channel_line(&channel)),
                value,
            })
        }
        ChannelCommand::Members { channel } => {
            let value = session.call(Request::ChannelMembers { channel })?;
            let members: Vec<api::Member> = list(&value, "members")?;
            let lines: Vec<String> = members
                .iter()
                .map(|m| {
                    let mut line = format!(
                        "{:<6}  {:<4}  {}",
                        api::name(&m.role),
                        api::name(&m.history),
                        m.identity
                    );
                    match &m.kind {
                        Some(kind) => {
                            line.push_str(&format!("  {kind} of {}", short(&m.owner)));
                        }
                        None => line.push_str("  own owner"),
                    }
                    if m.permanent {
                        line.push_str("  permanent");
                    }
                    if let (Some(issuer), Some(end)) = (&m.issuer, m.expires_ms) {
                        line.push_str(&format!("  sub of {} until {}", short(issuer), utc(end)));
                    }
                    if m.me {
                        line.push_str("  (you)");
                    }
                    line
                })
                .collect();
            Ok(Output {
                plain: records(members.iter().map(|m| {
                    vec![
                        m.identity.clone(),
                        m.owner.clone(),
                        optional(m.kind.as_deref()),
                        api::name(&m.role),
                        api::name(&m.history),
                        yes(m.permanent).to_owned(),
                        yes(m.me).to_owned(),
                        optional(m.issuer.as_deref()),
                        m.expires_ms
                            .map_or_else(|| "-".to_owned(), |end| end.to_string()),
                    ]
                })),
                text: lines.join("\n"),
                value,
            })
        }
        ChannelCommand::Grant {
            channel,
            contact,
            role,
            history,
            idem,
        } => written(
            "Granted access with",
            session.call(Request::ChannelGrant {
                channel,
                contact,
                role: role.into(),
                history: history.into(),
                idem: idem.idem,
            })?,
        ),
        ChannelCommand::Revoke {
            channel,
            identity,
            idem,
        } => written(
            "Removed member with",
            session.call(Request::ChannelRevoke {
                channel,
                identity,
                idem: idem.idem,
            })?,
        ),
        ChannelCommand::Demote {
            channel,
            identity,
            role,
            previous,
            idem,
        } => written(
            "Changed member role with",
            session.call(Request::ChannelChangeMemberRole {
                channel,
                identity,
                role: role.into(),
                previous: Some(previous.into()),
                idem: idem.idem,
            })?,
        ),
        ChannelCommand::RequestKeys { channel } => written(
            "Asked for the keys with",
            session.call(Request::ChannelRequestKeys { channel })?,
        ),
        ChannelCommand::Leave { channel, idem } => written(
            "Left channel with",
            session.call(Request::ChannelLeave {
                channel,
                idem: idem.idem,
            })?,
        ),
    }
}

fn history(command: HistoryCommand, session: &Session) -> Result<Output, Failure> {
    match command {
        HistoryCommand::Export {
            channel,
            to,
            recipient,
        } => {
            let value = session.call(Request::HistoryExport { channel, recipient })?;
            let export: api::HistoryExport = typed(&value)?;
            let size = export.archive.len() as u64 / 2;
            crate::files::save_hex(&to, &export.archive, size, "history archive")?;
            let file = to.display().to_string();
            Ok(Output {
                plain: records([vec![
                    export.channel.clone(),
                    export.epochs.to_string(),
                    export.envelopes.to_string(),
                    file.clone(),
                ]]),
                text: format!(
                    "Wrote the keys of {} epochs of {} to {file}",
                    export.epochs, export.channel
                ),
                value: serde_json::json!({
                    "channel": export.channel,
                    "epochs": export.epochs,
                    "envelopes": export.envelopes,
                    "file": file,
                }),
            })
        }
        HistoryCommand::Import { from } => {
            let bytes = crate::files::read_bounded(
                &from,
                airc_api::limits::MAX_HISTORY_ARCHIVE_BYTES,
                "history archive",
                "history archive exceeds 4 MiB",
            )?;
            let value = session.call(Request::HistoryImport {
                archive: airc_api::text::hex(&bytes),
            })?;
            let imported: api::HistoryImport = typed(&value)?;
            let missing = imported.missing_history.unwrap_or(0);
            let mut text = format!(
                "Installed the keys of {} epochs of {} for {}",
                imported.installed, imported.channel, imported.identity
            );
            if imported.unchecked > 0 {
                text.push_str(&format!(
                    "; {} epochs wait for entries to check their keys",
                    imported.unchecked
                ));
            }
            if missing > 0 {
                text.push_str(&format!("; {missing} history epochs still missing"));
            }
            Ok(Output {
                plain: records([vec![
                    imported.channel.clone(),
                    imported.installed.to_string(),
                    imported.unchecked.to_string(),
                    missing.to_string(),
                ]]),
                text,
                value,
            })
        }
    }
}

fn retention_output(value: Value) -> Result<Output, Failure> {
    let policy: api::Retention = typed(&value)?;
    let since = policy
        .since_ms
        .map_or_else(|| "all".to_owned(), |since| since.to_string());
    let epoch = policy.epoch_ms.map(|epoch| epoch.to_string());
    let description = match (policy.since_ms, policy.epoch_ms) {
        (None, _) => "Retaining all available history".to_owned(),
        (Some(since), Some(epoch)) => {
            format!("Requested cutoff {since} ms, retaining epochs from {epoch} ms")
        }
        (Some(since), None) => format!("Requested cutoff {since} ms, awaiting epoch history"),
    };
    Ok(Output {
        plain: records([vec![since, optional(epoch.as_deref())]]),
        text: description,
        value,
    })
}

/// The hexadecimal encoding of an evidence file, read up to the largest
/// evidence a cutover carries.
fn evidence(path: &std::path::Path) -> Result<String, Failure> {
    let bytes = crate::files::read_bounded(
        path,
        airc_api::limits::MAX_MIGRATION_TRANSFER_BYTES,
        "evidence file",
        "evidence file exceeds 40 MiB",
    )?;
    Ok(airc_api::text::hex(&bytes))
}

fn channel_line(channel: &api::Channel) -> String {
    let name = match (&channel.name, channel.kind) {
        (Some(name), _) => label(name),
        (None, api::ChannelKind::Direct) => "(direct)".to_owned(),
        (None, _) => "(not synced)".to_owned(),
    };
    let member = if channel.member { "" } else { "  not a member" };
    let mut succession = String::new();
    if let Some(successor) = &channel.successor {
        succession.push_str(&format!("  succeeded by {successor}"));
    }
    if channel.succession_disputed {
        succession.push_str("  closed by disputed cutovers");
    }
    if let Some(predecessor) = &channel.predecessor {
        succession.push_str(&format!("  succeeds {predecessor}"));
    }
    if let Some(missing) = channel.missing_history {
        succession.push_str(&format!("  {missing} history epochs to deliver"));
    }
    format!(
        "{name}  {} unread{member}  {}{succession}",
        channel.unread, channel.channel
    )
}
