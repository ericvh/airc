//! Typed readers for the daemon's list results. Each result is an object
//! whose one named field holds the list.

use serde::de::DeserializeOwned;

use crate::api::{self, Request, op};
use crate::client::{Client, Error};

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
pub fn channels(client: &mut Client) -> Result<Vec<api::Channel>, Error> {
    list(client, &Request::ChannelList, "channels")
}

/// The owner key histories the daemon has pinned.
pub fn owners(client: &mut Client) -> Result<Vec<api::OwnerHistory>, Error> {
    list(
        client,
        &Request::OwnerShow(op::OwnerShow { owner: None }),
        "owners",
    )
}

/// The members of `channel`.
pub fn members(client: &mut Client, channel: &str) -> Result<Vec<api::Member>, Error> {
    let channel = channel.to_owned();
    list(
        client,
        &Request::ChannelMembers(op::ChannelMembers { channel }),
        "members",
    )
}

/// The acting identity's helpers held by this daemon.
pub fn subs(client: &mut Client) -> Result<Vec<api::Sub>, Error> {
    list(client, &Request::SubList, "subs")
}

/// The cards published in `channel`.
pub fn cards(client: &mut Client, channel: &str) -> Result<Vec<api::Card>, Error> {
    let channel = channel.to_owned();
    list(
        client,
        &Request::CardList(op::CardList { channel }),
        "cards",
    )
}

/// The latest card `identity` published in `channel`, if any. A daemon of
/// the same API version that lacks `card_get` is read through its card
/// list instead.
pub fn card(
    client: &mut Client,
    channel: &str,
    identity: &str,
) -> Result<Option<api::Card>, Error> {
    let request = Request::CardGet(op::CardGet {
        channel: channel.to_owned(),
        identity: identity.to_owned(),
    });
    match client.call_as(&request) {
        Ok(card) => Ok(Some(card)),
        Err(Error::Api(error)) if error.code == crate::api::code::NOT_FOUND => Ok(None),
        Err(error) if error.unknown_operation("card_get") => Ok(cards(client, channel)?
            .into_iter()
            .find(|card| card.identity == identity)),
        Err(error) => Err(error),
    }
}

/// The member statuses of `channel`.
pub fn statuses(client: &mut Client, channel: &str) -> Result<Vec<api::MemberStatus>, Error> {
    let channel = channel.to_owned();
    list(
        client,
        &Request::StatusList(op::StatusList { channel }),
        "statuses",
    )
}

/// The sub-channels of `channel`.
pub fn subchannels(client: &mut Client, channel: &str) -> Result<Vec<api::Subchannel>, Error> {
    let channel = channel.to_owned();
    list(
        client,
        &Request::SubchannelList(op::SubchannelList { channel }),
        "subchannels",
    )
}

/// The tasks of `channel` in every state.
pub fn tasks(client: &mut Client, channel: &str) -> Result<Vec<api::Task>, Error> {
    let channel = channel.to_owned();
    let request = Request::TaskList(op::TaskList {
        channel,
        state: None,
    });
    list(client, &request, "tasks")
}

/// The contracts of `channel`.
pub fn contracts(client: &mut Client, channel: &str) -> Result<Vec<api::Contract>, Error> {
    let channel = channel.to_owned();
    list(
        client,
        &Request::ContractList(op::ContractList { channel }),
        "contracts",
    )
}

/// The quorums of `channel`.
pub fn quorums(client: &mut Client, channel: &str) -> Result<Vec<api::Quorum>, Error> {
    let channel = channel.to_owned();
    list(
        client,
        &Request::QuorumList(op::QuorumList { channel }),
        "quorums",
    )
}

/// What one group channel holds about its participants.
#[derive(Clone, Debug)]
pub struct Roster {
    /// The members.
    pub members: Vec<api::Member>,
    /// The cards published in the channel.
    pub cards: Vec<api::Card>,
    /// The members' statuses.
    pub statuses: Vec<api::MemberStatus>,
}

/// Reads the members, cards, and statuses of the group channel `channel`.
pub fn roster(client: &mut Client, channel: &str) -> Result<Roster, Error> {
    Ok(Roster {
        members: members(client, channel)?,
        cards: cards(client, channel)?,
        statuses: statuses(client, channel)?,
    })
}
