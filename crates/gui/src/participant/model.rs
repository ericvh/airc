//! A participant as the channels this identity shares with it show it:
//! the profile assembled from members, cards and statuses, and the glances
//! at the participants of one channel. Drawing is in `participant.rs`.

use std::collections::HashMap;

use airc_api::{
    api,
    client::{Client, Error},
};

/// A participant, from the channels this identity shares with it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Participant {
    pub identity: String,
    /// Whether this is the local identity.
    pub me: bool,
    /// The card most recently published in a shared channel.
    pub card: Option<api::Card>,
    /// The channel the card was read from, which serves its picture.
    pub card_channel: Option<String>,
    pub status: Option<api::StatusText>,
    /// Key accountable for the participant.
    pub owner: String,
    /// The owner as a participant of a shared channel, when it is one and is
    /// not the participant itself.
    pub owner_link: Option<Link>,
    /// Kind the owner's delegation states, as a membership records it.
    pub kind: Option<api::AssertedKind>,
    /// For a sub-identity, the member that issued it.
    pub issuer: Option<Link>,
    /// For a sub-identity, when its membership ends unless renewed.
    pub expires_ms: Option<u64>,
    pub channels: Vec<Shared>,
    pub subs: Vec<SubIdentity>,
    /// The direct channel with the participant, when this identity tracks
    /// one.
    pub direct: Option<String>,
}

/// A participant named in a profile, which opens its own profile.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Link {
    pub identity: String,
    pub name: Option<String>,
}

/// A shared channel and the participant's place in it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Shared {
    pub channel: String,
    pub name: Option<String>,
    /// `None` for a former member: one whose card is in the channel but
    /// which is a member no longer.
    pub member: Option<Membership>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Membership {
    pub role: api::Role,
    pub history: api::History,
    pub permanent: bool,
}

/// A sub-identity issued by the participant, in a shared channel.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct SubIdentity {
    pub identity: String,
    pub name: Option<String>,
    pub channel: String,
    pub channel_name: Option<String>,
    pub expires_ms: Option<u64>,
}

impl Participant {
    /// Whether no shared channel holds anything about the participant.
    pub fn unknown(&self) -> bool {
        self.channels.is_empty() && self.direct.is_none()
    }

    pub fn name(&self) -> Option<&str> {
        self.card.as_ref().map(|card| card.display_name.as_str())
    }
}

impl From<api::Participant> for Participant {
    /// The profile the window shows: current memberships first, then
    /// former ones, each by name; sub-identities by name; the owner linked
    /// when it is another participant of a shared channel.
    fn from(participant: api::Participant) -> Self {
        let link = |link: api::ParticipantLink| Link {
            identity: link.identity,
            name: link.name,
        };
        let mut channels: Vec<Shared> = participant
            .channels
            .into_iter()
            .map(|shared| Shared {
                channel: shared.channel,
                name: shared.name,
                member: shared.member.map(|member| Membership {
                    role: member.role,
                    history: member.history,
                    permanent: member.permanent,
                }),
            })
            .collect();
        channels.sort_by(|a, b| {
            (a.member.is_none(), &a.name, &a.channel).cmp(&(
                b.member.is_none(),
                &b.name,
                &b.channel,
            ))
        });
        let mut subs: Vec<SubIdentity> = participant
            .subs
            .into_iter()
            .map(|sub| SubIdentity {
                identity: sub.identity,
                name: sub.name,
                channel: sub.channel,
                channel_name: sub.channel_name,
                expires_ms: sub.expires_ms,
            })
            .collect();
        subs.sort_by(|a, b| (&a.name, &a.identity).cmp(&(&b.name, &b.identity)));
        let owner = participant.owner.identity.clone();
        let owner_link = (owner != participant.identity && participant.owner.shared)
            .then(|| link(participant.owner));
        Self {
            identity: participant.identity,
            me: participant.me,
            card: participant.card,
            card_channel: participant.card_channel,
            status: participant.status,
            owner,
            owner_link,
            kind: participant.kind,
            issuer: participant.issuer.map(link),
            expires_ms: participant.expires_ms,
            channels,
            subs,
            direct: participant.direct,
        }
    }
}

/// Reads the profile of `identity` from the daemon: with `participant_get`, or
/// from its channels and their rosters when the daemon lacks it.
pub(crate) fn read(client: &mut Client, identity: &str) -> Result<Participant, Error> {
    airc_api::participant::get(client, identity).map(Participant::from)
}

/// What the hover glance shows beyond the picture and the status, for the
/// participants of the channel in view.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(crate) struct Glance {
    pub name: Option<String>,
    pub kind: Option<api::Kind>,
    /// Whether the owner's delegation states the same kind.
    pub verified: bool,
    pub about: String,
    /// The accountable owner's name, for an agent whose owner has a card
    /// in the channel.
    pub owner: Option<String>,
}

/// Glances at the participants of one channel.
pub(crate) fn glances(cards: &[api::Card]) -> HashMap<String, Glance> {
    let names: HashMap<&str, &str> = cards
        .iter()
        .map(|card| (card.identity.as_str(), card.display_name.as_str()))
        .collect();
    cards
        .iter()
        .map(|card| {
            let owner = (card.kind == api::Kind::Agent && card.owner != card.identity)
                .then(|| {
                    names
                        .get(card.owner.as_str())
                        .map(|name| (*name).to_owned())
                })
                .flatten();
            let about = card
                .about
                .lines()
                .find(|line| !line.trim().is_empty())
                .unwrap_or_default();
            (
                card.identity.clone(),
                Glance {
                    name: Some(card.display_name.clone()),
                    kind: Some(card.kind),
                    verified: card.kind_verified,
                    about: about.to_owned(),
                    owner,
                },
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use airc_api::participant::Snapshot;

    const ME: &str = "0001:me";
    const MAYA: &str = "0001:maya";
    const AGENT: &str = "0001:agent";
    const HELPER: &str = "0001:helper";

    fn channel(token: &str, name: &str, member: bool) -> api::Channel {
        api::Channel {
            channel: token.into(),
            kind: api::ChannelKind::Group,
            name: Some(name.into()),
            peer: None,
            member,
            join_stage: None,
            can_cancel_join: false,
            cursor: 0,
            unread: 0,
            successor: None,
            predecessor: None,
            archive_proof: None,
            succession_disputed: false,
            missing_history: None,
            forge: None,
        }
    }

    fn member(identity: &str, owner: &str) -> api::Member {
        api::Member {
            identity: identity.into(),
            owner: owner.into(),
            kind: (identity != owner).then_some(api::AssertedKind::Agent),
            role: api::Role::Writer,
            history: api::History::New,
            permanent: false,
            me: identity == ME,
            issuer: None,
            expires_ms: None,
        }
    }

    fn card(identity: &str, owner: &str, name: &str, at: u64) -> api::Card {
        api::Card {
            identity: identity.into(),
            owner: owner.into(),
            display_name: name.into(),
            kind: if identity == owner {
                api::Kind::Human
            } else {
                api::Kind::Agent
            },
            kind_verified: identity != owner,
            model: None,
            skills: Vec::new(),
            about: String::new(),
            timestamp_ms: at,
            me: identity == ME,
            avatar: None,
        }
    }

    fn snapshot(held: api::Channel, members: Vec<api::Member>, cards: Vec<api::Card>) -> Snapshot {
        Snapshot {
            channel: held,
            roster: airc_api::lists::Roster {
                members,
                cards,
                statuses: Vec::new(),
            },
        }
    }

    /// The profile the window shows of `identity`, from these channels.
    fn assemble(
        identity: &str,
        me: &str,
        channels: &[api::Channel],
        snapshots: &[Snapshot],
    ) -> Participant {
        Participant::from(airc_api::participant::assemble(
            identity, me, channels, snapshots,
        ))
    }

    #[test]
    fn only_channels_this_identity_is_a_member_of_count() {
        let shared = snapshot(
            channel("ch:a", "release", true),
            vec![member(ME, ME), member(MAYA, MAYA)],
            vec![card(MAYA, MAYA, "Maya", 1)],
        );
        // This identity was removed from "ops"; its log still names Maya.
        let left = snapshot(
            channel("ch:b", "ops", false),
            vec![member(MAYA, MAYA)],
            vec![card(MAYA, MAYA, "Maya (ops)", 9)],
        );
        let channels = vec![shared.channel.clone(), left.channel.clone()];
        let profile = assemble(MAYA, ME, &channels, &[shared, left]);
        assert_eq!(profile.channels.len(), 1);
        assert_eq!(profile.channels[0].name.as_deref(), Some("release"));
        assert_eq!(profile.name(), Some("Maya"));
    }

    #[test]
    fn a_former_member_keeps_the_card_it_published() {
        let shared = snapshot(
            channel("ch:a", "release", true),
            vec![member(ME, ME)],
            vec![card(MAYA, MAYA, "Maya", 1)],
        );
        let profile = assemble(
            MAYA,
            ME,
            std::slice::from_ref(&shared.channel),
            std::slice::from_ref(&shared),
        );
        assert_eq!(profile.name(), Some("Maya"));
        assert_eq!(profile.channels.len(), 1);
        assert!(profile.channels[0].member.is_none());
        assert!(!profile.unknown());
    }

    #[test]
    fn sub_identities_are_listed_from_shared_channels_only() {
        let mut helper = member(HELPER, MAYA);
        helper.issuer = Some(MAYA.into());
        helper.expires_ms = Some(5);
        let mut hidden = member("0001:hidden", MAYA);
        hidden.issuer = Some(MAYA.into());
        let shared = snapshot(
            channel("ch:a", "release", true),
            vec![member(ME, ME), member(MAYA, MAYA), helper],
            vec![card(MAYA, MAYA, "Maya", 1), card(HELPER, MAYA, "Helper", 2)],
        );
        let left = snapshot(
            channel("ch:b", "ops", false),
            vec![member(MAYA, MAYA), hidden],
            Vec::new(),
        );
        let channels = vec![shared.channel.clone(), left.channel.clone()];
        let profile = assemble(MAYA, ME, &channels, &[shared.clone(), left]);
        assert_eq!(profile.subs.len(), 1);
        assert_eq!(profile.subs[0].identity, HELPER);
        assert_eq!(profile.subs[0].name.as_deref(), Some("Helper"));
        assert_eq!(profile.subs[0].expires_ms, Some(5));

        let sub = assemble(
            HELPER,
            ME,
            std::slice::from_ref(&shared.channel),
            std::slice::from_ref(&shared),
        );
        let issuer = sub.issuer.expect("issued by Maya");
        assert_eq!(issuer.identity, MAYA);
        assert_eq!(issuer.name.as_deref(), Some("Maya"));
    }

    #[test]
    fn an_owner_in_a_shared_channel_is_linked() {
        let shared = snapshot(
            channel("ch:a", "release", true),
            vec![member(ME, ME), member(MAYA, MAYA), member(AGENT, MAYA)],
            vec![
                card(MAYA, MAYA, "Maya", 1),
                card(AGENT, MAYA, "Claude Code", 2),
            ],
        );
        let profile = assemble(
            AGENT,
            ME,
            std::slice::from_ref(&shared.channel),
            std::slice::from_ref(&shared),
        );
        assert_eq!(profile.owner, MAYA);
        let owner = profile.owner_link.expect("Maya is a member");
        assert_eq!(owner.name.as_deref(), Some("Maya"));
        assert_eq!(profile.kind, Some(api::AssertedKind::Agent));

        // An owner that is no participant of a shared channel has no link.
        let elsewhere = snapshot(
            channel("ch:a", "release", true),
            vec![member(ME, ME), member(AGENT, "0001:absent")],
            vec![card(AGENT, "0001:absent", "Codex", 2)],
        );
        let profile = assemble(
            AGENT,
            ME,
            std::slice::from_ref(&elsewhere.channel),
            std::slice::from_ref(&elsewhere),
        );
        assert_eq!(profile.owner, "0001:absent");
        assert!(profile.owner_link.is_none());
    }

    #[test]
    fn the_latest_card_and_the_direct_channel_are_found() {
        let first = snapshot(
            channel("ch:a", "release", true),
            vec![member(ME, ME), member(MAYA, MAYA)],
            vec![card(MAYA, MAYA, "Maya", 1)],
        );
        let second = snapshot(
            channel("ch:b", "docs", true),
            vec![member(ME, ME), member(MAYA, MAYA)],
            vec![card(MAYA, MAYA, "Maya S.", 7)],
        );
        let mut direct = channel("ch:d", "", true);
        direct.kind = api::ChannelKind::Direct;
        direct.name = None;
        direct.peer = Some(MAYA.into());
        let channels = vec![first.channel.clone(), second.channel.clone(), direct];
        let profile = assemble(MAYA, ME, &channels, &[first, second]);
        assert_eq!(profile.name(), Some("Maya S."));
        assert_eq!(profile.card_channel.as_deref(), Some("ch:b"));
        assert_eq!(profile.direct.as_deref(), Some("ch:d"));
        // Sorted by name: docs before release.
        assert_eq!(profile.channels[0].name.as_deref(), Some("docs"));
    }

    #[test]
    fn a_participant_in_no_shared_channel_is_unknown() {
        let profile = assemble(MAYA, ME, &[], &[]);
        assert!(profile.unknown());
        assert!(profile.card.is_none());
    }

    #[test]
    fn a_glance_names_the_owner_of_an_agent() {
        let mut agent = card(AGENT, MAYA, "Claude Code", 2);
        agent.about = "\n  \nReviews commits\nand more".into();
        let glances = glances(&[card(MAYA, MAYA, "Maya", 1), agent]);
        let glance = &glances[AGENT];
        assert_eq!(glance.owner.as_deref(), Some("Maya"));
        assert_eq!(glance.about, "Reviews commits");
        assert_eq!(glances[MAYA].owner, None);
    }
}
