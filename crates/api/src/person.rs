//! The [`api::Person`] of an identity, assembled from what the channels
//! this identity tracks hold. The daemon answers `person_get` with it; a
//! client of a daemon without that operation assembles the same result
//! from `channel_list` and the [`lists::roster`] of each group channel.

use std::collections::HashMap;

use crate::api;
use crate::client::{Client, Error};
use crate::lists::{self, Roster};

/// A tracked channel and what it holds about its participants.
#[derive(Clone, Debug)]
pub struct Snapshot {
    /// The channel.
    pub channel: api::Channel,
    /// Its members, cards, and statuses.
    pub roster: Roster,
}

/// Whether the group channel `channel` counts for a [`api::Person`]: this
/// identity is a current member of it.
pub fn shared(channel: &api::Channel) -> bool {
    channel.member && channel.kind == api::ChannelKind::Group
}

/// Assembles the [`api::Person`] of `identity` as the acting identity `me`
/// sees it. Only snapshots of [`shared`] channels count; `channels` names
/// the direct channel, if any.
pub fn assemble(
    identity: &str,
    me: &str,
    channels: &[api::Channel],
    snapshots: &[Snapshot],
) -> api::Person {
    let shared: Vec<&Snapshot> = snapshots
        .iter()
        .filter(|snapshot| shared(&snapshot.channel))
        .collect();

    // Display names by identity, the latest card of each across the shared
    // channels.
    let mut names: HashMap<&str, (u64, &str)> = HashMap::new();
    for card in shared.iter().flat_map(|snapshot| &snapshot.roster.cards) {
        let entry = names
            .entry(card.identity.as_str())
            .or_insert((card.timestamp_ms, card.display_name.as_str()));
        if card.timestamp_ms > entry.0 {
            *entry = (card.timestamp_ms, card.display_name.as_str());
        }
    }
    let present = |key: &str| {
        shared.iter().any(|snapshot| {
            snapshot
                .roster
                .members
                .iter()
                .any(|member| member.identity == key)
                || snapshot
                    .roster
                    .cards
                    .iter()
                    .any(|card| card.identity == key)
        })
    };
    let link = |key: &str| api::PersonLink {
        identity: key.to_owned(),
        name: names.get(key).map(|(_, name)| (*name).to_owned()),
        shared: present(key),
    };

    let mut owner = identity.to_owned();
    let mut person = api::Person {
        identity: identity.to_owned(),
        me: identity == me,
        card: None,
        card_channel: None,
        status: None,
        owner: link(identity),
        kind: None,
        issuer: None,
        expires_ms: None,
        channels: Vec::new(),
        subs: Vec::new(),
        direct: channels
            .iter()
            .find(|held| {
                held.member
                    && held.kind == api::ChannelKind::Direct
                    && held.peer.as_deref() == Some(identity)
            })
            .map(|held| held.channel.clone()),
    };
    let mut status_at = 0;
    for snapshot in &shared {
        let Roster {
            members,
            cards,
            statuses,
        } = &snapshot.roster;
        let member = members.iter().find(|member| member.identity == identity);
        let card = cards.iter().find(|card| card.identity == identity);
        if let Some(member) = member {
            owner.clone_from(&member.owner);
            person.kind = person.kind.take().or_else(|| member.kind.clone());
            if let Some(issuer) = &member.issuer {
                person.issuer = Some(link(issuer));
                person.expires_ms = member.expires_ms;
            }
        }
        if let Some(card) = card {
            if member.is_none() && person.channels.iter().all(|shared| shared.member.is_none()) {
                owner.clone_from(&card.owner);
            }
            if person
                .card
                .as_ref()
                .is_none_or(|held| card.timestamp_ms > held.timestamp_ms)
            {
                person.card = Some(card.clone());
                person.card_channel = Some(snapshot.channel.channel.clone());
            }
        }
        if member.is_some() || card.is_some() {
            person.channels.push(api::PersonChannel {
                channel: snapshot.channel.channel.clone(),
                name: snapshot.channel.name.clone(),
                member: member.map(|member| api::PersonMembership {
                    role: member.role,
                    history: member.history,
                    permanent: member.permanent,
                }),
            });
        }
        if let Some(status) = statuses
            .iter()
            .find(|status| status.identity == identity)
            .filter(|status| status.timestamp_ms >= status_at)
        {
            status_at = status.timestamp_ms;
            person.status = (!status.status.is_clear()).then(|| status.status.clone());
        }
        for sub in members
            .iter()
            .filter(|member| member.issuer.as_deref() == Some(identity))
        {
            person.subs.push(api::PersonSub {
                identity: sub.identity.clone(),
                name: names
                    .get(sub.identity.as_str())
                    .map(|(_, name)| (*name).to_owned()),
                channel: snapshot.channel.channel.clone(),
                channel_name: snapshot.channel.name.clone(),
                expires_ms: sub.expires_ms,
            });
        }
    }
    person.owner = link(&owner);
    person
}

/// Reads the [`api::Person`] of `identity` with `person_get`, or, from a
/// daemon of the same API version without that operation, assembles it
/// from `status`, `channel_list`, and the roster of each shared channel.
pub fn get(client: &mut Client, identity: &str) -> Result<api::Person, Error> {
    let request = api::Request::PersonGet {
        identity: identity.to_owned(),
    };
    match client.call_as(&request) {
        Err(error) if error.unknown_operation("person_get") => read(client, identity),
        result => result,
    }
}

/// Assembles the [`api::Person`] of `identity` from `status`,
/// `channel_list`, and the roster of each shared channel: one request for
/// the channels and three for each shared channel.
pub fn read(client: &mut Client, identity: &str) -> Result<api::Person, Error> {
    let me: api::Status = client.call_as(&api::Request::Status)?;
    let channels = lists::channels(client)?;
    let mut snapshots = Vec::new();
    for held in channels.iter().filter(|held| shared(held)) {
        snapshots.push(Snapshot {
            channel: held.clone(),
            roster: lists::roster(client, &held.channel)?,
        });
    }
    Ok(assemble(identity, &me.identity, &channels, &snapshots))
}
