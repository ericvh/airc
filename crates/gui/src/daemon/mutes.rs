//! Scoped desktop mute edits on the alert worker's connection.

use airc_api::{
    api::{self, Request},
    client::Error,
    connection::Connection,
};

#[derive(Default)]
pub(crate) struct MuteChanges {
    pub(crate) mutes: Option<api::Mutes>,
    pub(crate) accepted: Vec<api::Mute>,
    pub(crate) refused: Vec<(api::Mute, Error)>,
    pub(crate) interrupted: Option<Error>,
}

pub(super) fn change(
    connection: &mut Connection,
    identity: &str,
    edits: Vec<(api::Mute, bool)>,
) -> Result<MuteChanges, Error> {
    let mut changes = MuteChanges::default();
    let result = connection.call(|client| {
        let status = client.check_version()?;
        if status.identity != identity || status.sub.is_some() {
            return Err(api::Error::new(
                airc_api::api::code::UNKNOWN_IDENTITY,
                "the daemon identity changed before the mute could be saved",
            )
            .into());
        }
        for (rule, active) in edits {
            match client.call_as(&Request::MuteSet(api::op::MuteSet {
                channel: rule.channel.clone(),
                sub: rule.sub.clone(),
                active,
            })) {
                Ok(mutes) => {
                    changes.mutes = Some(mutes);
                    changes.accepted.push(rule);
                }
                Err(error @ Error::Api(_)) => changes.refused.push((rule, error)),
                Err(error) => return Err(error),
            }
        }
        Ok(())
    });
    if let Err(error) = result {
        if changes.accepted.is_empty() && changes.refused.is_empty() {
            return Err(error);
        }
        changes.interrupted = Some(error);
    }
    Ok(changes)
}
