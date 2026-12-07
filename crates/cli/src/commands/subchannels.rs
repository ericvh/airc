//! Sub-channel metadata and subscriptions.

use airc_daemon::api::{self, Request};

use super::Session;
use crate::args::SubchannelCommand;
use crate::output::{Failure, Output, field, label, list, optional, records, written, yes};

pub(super) fn execute(command: SubchannelCommand, session: &Session) -> Result<Output, Failure> {
    match command {
        SubchannelCommand::Create {
            channel,
            name,
            parent,
            description,
            idem,
        } => written(
            "Announced",
            session.call(Request::SubchannelCreate {
                channel,
                name,
                parent,
                description,
                idem: idem.idem,
            })?,
        ),
        SubchannelCommand::List { channel } => {
            let value = session.call(Request::SubchannelList { channel })?;
            let subchannels: Vec<api::Subchannel> = list(&value, "subchannels")?;
            Ok(Output {
                plain: records(subchannels.iter().map(|sub| {
                    vec![
                        sub.id.clone(),
                        optional(sub.parent.as_deref()),
                        optional(sub.path.as_deref()),
                        yes(sub.archived).to_owned(),
                        field(&sub.name),
                        field(&sub.description),
                    ]
                })),
                text: subchannels
                    .iter()
                    .map(|sub| {
                        format!(
                            "{}  {}{}{}",
                            sub.id,
                            label(sub.path.as_deref().unwrap_or(&sub.name)),
                            if sub.archived { "  [archived]" } else { "" },
                            if sub.description.is_empty() {
                                String::new()
                            } else {
                                format!("  {}", label(&sub.description))
                            }
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n"),
                value,
            })
        }
        SubchannelCommand::Rename { scope, name } => written(
            "Renamed with",
            session.call(Request::SubchannelRename {
                channel: scope.channel,
                sub: scope.sub,
                name,
                idem: scope.idem.idem,
            })?,
        ),
        SubchannelCommand::Describe { scope, description } => written(
            "Updated with",
            session.call(Request::SubchannelDescribe {
                channel: scope.channel,
                sub: scope.sub,
                description,
                idem: scope.idem.idem,
            })?,
        ),
        SubchannelCommand::Archive(_) | SubchannelCommand::Reopen(_) => {
            let archived = matches!(command, SubchannelCommand::Archive(_));
            let (SubchannelCommand::Archive(scope) | SubchannelCommand::Reopen(scope)) = command
            else {
                unreachable!();
            };
            written(
                if archived {
                    "Archived with"
                } else {
                    "Reopened with"
                },
                session.call(Request::SubchannelArchive {
                    channel: scope.channel,
                    sub: scope.sub,
                    archived,
                    idem: scope.idem.idem,
                })?,
            )
        }
        SubchannelCommand::Subscribe { .. } | SubchannelCommand::Subscriptions { .. } => {
            let request = match command {
                SubchannelCommand::Subscribe {
                    channel,
                    patterns,
                    idem,
                } => Request::SubchannelSubscribe {
                    channel,
                    patterns,
                    idem: idem.idem,
                },
                SubchannelCommand::Subscriptions { channel } => {
                    Request::SubchannelSubscriptions { channel }
                }
                _ => unreachable!(),
            };
            let value = session.call(request)?;
            let patterns: Vec<String> = list(&value, "patterns")?;
            let text = patterns.join("\n");
            Ok(Output {
                plain: records(patterns.into_iter().map(|pattern| vec![pattern])),
                text,
                value,
            })
        }
    }
}
