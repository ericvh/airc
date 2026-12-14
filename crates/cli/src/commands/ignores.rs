//! Commands for the acting identity's private chat filters.

use airc_api::{
    api::{IgnoreScope, Ignores, Request, op},
    text,
};

use super::Session;
use crate::args::{IgnoreArgs, IgnoreCommand};
use crate::output::{Failure, Output, typed, usage};

pub(super) fn execute(command: IgnoreCommand, session: &Session) -> Result<Output, Failure> {
    let request = match command {
        IgnoreCommand::Add(args) => Request::IgnoreSet(op::IgnoreSet {
            scope: scope(args)?,
            active: true,
        }),
        IgnoreCommand::Remove(args) => Request::IgnoreSet(op::IgnoreSet {
            scope: scope(args)?,
            active: false,
        }),
        IgnoreCommand::List => Request::IgnoreList,
    };
    let value = session.call(request)?;
    let ignores: Ignores = typed(&value)?;
    Ok(Output::listing(
        value,
        &ignores.items,
        fields,
        |scope| fields(scope).join("  "),
        Some("No active ignores"),
    ))
}

fn scope(IgnoreArgs { target, channel }: IgnoreArgs) -> Result<IgnoreScope, Failure> {
    if text::parse_message(&target).is_some() {
        return Ok(IgnoreScope::Message {
            channel: channel.ok_or_else(|| usage("a message ignore requires --channel"))?,
            message: target,
        });
    }
    if text::parse_identity(&target).is_some() {
        return Ok(IgnoreScope::Identity {
            identity: target,
            channel,
        });
    }
    if text::parse_owner(&target).is_some() {
        if channel.is_some() {
            return Err(usage("an owner ignore applies across channels"));
        }
        return Ok(IgnoreScope::Owner { owner: target });
    }
    Err(usage(
        "give a message token, identity key, or stable owner token",
    ))
}

fn fields(scope: &IgnoreScope) -> Vec<String> {
    match scope {
        IgnoreScope::Message { channel, message } => {
            vec!["message".into(), message.clone(), channel.clone()]
        }
        IgnoreScope::Identity { identity, channel } => vec![
            "identity".into(),
            identity.clone(),
            channel.clone().unwrap_or_else(|| "-".into()),
        ],
        IgnoreScope::Owner { owner } => vec!["owner".into(), owner.clone(), "-".into()],
    }
}
