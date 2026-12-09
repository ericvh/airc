//! Typed readers for the daemon's list results. Each result is an object
//! whose one named field holds the list.

use airc_api::{
    api::{self, Request},
    client::{Client, Error},
};
use serde::de::DeserializeOwned;

/// Sends `request` and decodes the list in the result's `field`.
fn list<T: DeserializeOwned>(
    client: &mut Client,
    request: &Request,
    field: &str,
) -> Result<Vec<T>, Error> {
    let mut result = client.call(request)?;
    let items = result.get_mut(field).ok_or(Error::Protocol)?.take();
    serde_json::from_value(items).map_err(|_| Error::Protocol)
}

/// The tracked channels.
pub(crate) fn channels(client: &mut Client) -> Result<Vec<api::Channel>, Error> {
    list(client, &Request::ChannelList, "channels")
}

/// The members of `channel`.
pub(crate) fn members(client: &mut Client, channel: &str) -> Result<Vec<api::Member>, Error> {
    let channel = channel.to_owned();
    list(client, &Request::ChannelMembers { channel }, "members")
}

/// The cards published in `channel`.
pub(crate) fn cards(client: &mut Client, channel: &str) -> Result<Vec<api::Card>, Error> {
    let channel = channel.to_owned();
    list(client, &Request::CardList { channel }, "cards")
}

/// The latest card `identity` published in `channel`, if any. A daemon of
/// the same API version that lacks `card_get` is read through its card
/// list instead.
pub(crate) fn card(
    client: &mut Client,
    channel: &str,
    identity: &str,
) -> Result<Option<api::Card>, Error> {
    let request = Request::CardGet {
        channel: channel.to_owned(),
        identity: identity.to_owned(),
    };
    match client.call_as(&request) {
        Ok(card) => Ok(Some(card)),
        Err(Error::Api(error)) if error.code == "not_found" => Ok(None),
        Err(error) if error.unknown_operation("card_get") => Ok(cards(client, channel)?
            .into_iter()
            .find(|card| card.identity == identity)),
        Err(error) => Err(error),
    }
}

/// The member statuses of `channel`.
pub(crate) fn statuses(
    client: &mut Client,
    channel: &str,
) -> Result<Vec<api::MemberStatus>, Error> {
    let channel = channel.to_owned();
    list(client, &Request::StatusList { channel }, "statuses")
}

/// The sub-channels of `channel`.
pub(crate) fn subchannels(
    client: &mut Client,
    channel: &str,
) -> Result<Vec<api::Subchannel>, Error> {
    let channel = channel.to_owned();
    list(client, &Request::SubchannelList { channel }, "subchannels")
}

/// The tasks of `channel` in every state.
pub(crate) fn tasks(client: &mut Client, channel: &str) -> Result<Vec<api::Task>, Error> {
    let channel = channel.to_owned();
    let request = Request::TaskList {
        channel,
        state: None,
    };
    list(client, &request, "tasks")
}

/// The contracts of `channel`.
pub(crate) fn contracts(client: &mut Client, channel: &str) -> Result<Vec<api::Contract>, Error> {
    let channel = channel.to_owned();
    list(client, &Request::ContractList { channel }, "contracts")
}

/// The quorums of `channel`.
pub(crate) fn quorums(client: &mut Client, channel: &str) -> Result<Vec<api::Quorum>, Error> {
    let channel = channel.to_owned();
    list(client, &Request::QuorumList { channel }, "quorums")
}

/// What one group channel holds about its participants.
#[derive(Clone, Debug)]
pub(crate) struct Roster {
    pub members: Vec<api::Member>,
    pub cards: Vec<api::Card>,
    pub statuses: Vec<api::MemberStatus>,
}

/// Reads the members, cards, and statuses of the group channel `channel`.
pub(crate) fn roster(client: &mut Client, channel: &str) -> Result<Roster, Error> {
    Ok(Roster {
        members: members(client, channel)?,
        cards: cards(client, channel)?,
        statuses: statuses(client, channel)?,
    })
}
