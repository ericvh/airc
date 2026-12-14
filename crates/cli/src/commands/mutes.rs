//! Read and change the acting identity's private notification mutes.

use airc_api::api::{Mute, Mutes, Request, op};

use super::Session;
use crate::args::MuteCommand;
use crate::output::{Failure, Output, typed};

pub(super) fn execute(command: MuteCommand, session: &Session) -> Result<Output, Failure> {
    let (request, status) = match command {
        MuteCommand::Add(args) => (
            Request::MuteSet(op::MuteSet {
                channel: args.channel,
                sub: args.sub,
                active: true,
            }),
            Some("Mute saved"),
        ),
        MuteCommand::Remove(args) => (
            Request::MuteSet(op::MuteSet {
                channel: args.channel,
                sub: args.sub,
                active: false,
            }),
            Some("Mute cleared"),
        ),
        MuteCommand::List => (Request::MuteList, None),
    };
    let value = session.call(request)?;
    let mutes: Mutes = typed(&value)?;
    let mut output = Output::listing(
        value,
        &mutes.items,
        |rule| {
            vec![
                rule.channel.clone(),
                rule.sub.clone().unwrap_or_else(|| "-".to_owned()),
            ]
        },
        |Mute { channel, sub }| {
            sub.as_ref()
                .map_or_else(|| channel.clone(), |sub| format!("{channel}  {sub}"))
        },
        Some("No active mutes"),
    );
    if let Some(status) = status {
        output.text = format!("{status}\n{}", output.text);
    }
    Ok(output)
}
