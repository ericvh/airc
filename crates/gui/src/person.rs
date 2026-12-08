//! Another participant as the channels this identity shares with it show
//! it: a glance on hover and a profile pane.
//!
//! Everything here is read from group channels of which this identity is a
//! current member. A channel it left or was removed from is not read, though
//! its daemon still holds the log. Nothing reports whether a participant is
//! connected.

use std::collections::HashMap;

use airc_daemon::{
    api::{self, Request},
    client::{Client, Error},
};
use egui::{
    Align, CursorIcon, FontId, Layout, RichText, ScrollArea, Sense, TextureHandle, Ui, vec2,
};
use serde::Deserialize;

use crate::icons::Icon;
use crate::people::People;
use crate::theme::{self, ACCENT, MUTED, WARNING, caption, literal, short};

/// What one shared group channel holds about its participants.
#[derive(Clone, Debug)]
pub(crate) struct Snapshot {
    pub channel: api::Channel,
    pub members: Vec<api::Member>,
    pub cards: Vec<api::Card>,
    pub statuses: Vec<api::MemberStatus>,
}

/// A participant, from the channels this identity shares with it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Profile {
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
    pub kind: Option<String>,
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

impl Profile {
    /// Whether no shared channel holds anything about the participant.
    pub fn unknown(&self) -> bool {
        self.channels.is_empty() && self.direct.is_none()
    }

    pub fn name(&self) -> Option<&str> {
        self.card.as_ref().map(|card| card.display_name.as_str())
    }
}

/// Builds the profile of `identity` from the channels this identity (`me`)
/// tracks. Only group channels of which `me` is a current member count;
/// `channels` names the direct channel, if any.
pub(crate) fn assemble(
    identity: &str,
    me: &str,
    channels: &[api::Channel],
    snapshots: &[Snapshot],
) -> Profile {
    let shared: Vec<&Snapshot> = snapshots
        .iter()
        .filter(|snapshot| snapshot.channel.member && snapshot.channel.kind == "group")
        .collect();

    // Display names by identity, the latest card of each across the shared
    // channels.
    let mut names: HashMap<&str, (u64, &str)> = HashMap::new();
    for card in shared.iter().flat_map(|snapshot| &snapshot.cards) {
        let entry = names
            .entry(card.identity.as_str())
            .or_insert((card.timestamp_ms, card.display_name.as_str()));
        if card.timestamp_ms > entry.0 {
            *entry = (card.timestamp_ms, card.display_name.as_str());
        }
    }
    let name = |key: &str| names.get(key).map(|(_, name)| (*name).to_owned());
    let present = |key: &str| {
        shared.iter().any(|snapshot| {
            snapshot.members.iter().any(|member| member.identity == key)
                || snapshot.cards.iter().any(|card| card.identity == key)
        })
    };

    let mut profile = Profile {
        identity: identity.to_owned(),
        me: identity == me,
        card: None,
        card_channel: None,
        status: None,
        owner: identity.to_owned(),
        owner_link: None,
        kind: None,
        issuer: None,
        expires_ms: None,
        channels: Vec::new(),
        subs: Vec::new(),
        direct: channels
            .iter()
            .find(|held| {
                held.member && held.kind == "direct" && held.peer.as_deref() == Some(identity)
            })
            .map(|held| held.channel.clone()),
    };
    let mut status_at = 0;
    for snapshot in &shared {
        let member = snapshot
            .members
            .iter()
            .find(|member| member.identity == identity);
        let card = snapshot.cards.iter().find(|card| card.identity == identity);
        if let Some(member) = member {
            profile.owner = member.owner.clone();
            profile.kind = profile.kind.take().or_else(|| member.kind.clone());
            if let Some(issuer) = &member.issuer {
                profile.issuer = Some(Link {
                    identity: issuer.clone(),
                    name: name(issuer),
                });
                profile.expires_ms = member.expires_ms;
            }
        }
        if let Some(card) = card {
            if member.is_none()
                && profile
                    .channels
                    .iter()
                    .all(|shared| shared.member.is_none())
            {
                profile.owner = card.owner.clone();
            }
            if profile
                .card
                .as_ref()
                .is_none_or(|held| card.timestamp_ms > held.timestamp_ms)
            {
                profile.card = Some(card.clone());
                profile.card_channel = Some(snapshot.channel.channel.clone());
            }
        }
        if member.is_some() || card.is_some() {
            profile.channels.push(Shared {
                channel: snapshot.channel.channel.clone(),
                name: snapshot.channel.name.clone(),
                member: member.map(|member| Membership {
                    role: member.role,
                    history: member.history,
                    permanent: member.permanent,
                }),
            });
        }
        if let Some(status) = snapshot
            .statuses
            .iter()
            .find(|status| status.identity == identity)
            .filter(|status| status.timestamp_ms >= status_at)
        {
            status_at = status.timestamp_ms;
            profile.status = (!status.status.is_clear()).then(|| status.status.clone());
        }
        for sub in snapshot
            .members
            .iter()
            .filter(|member| member.issuer.as_deref() == Some(identity))
        {
            profile.subs.push(SubIdentity {
                identity: sub.identity.clone(),
                name: name(&sub.identity),
                channel: snapshot.channel.channel.clone(),
                channel_name: snapshot.channel.name.clone(),
                expires_ms: sub.expires_ms,
            });
        }
    }
    // Current memberships first, then former ones, each by name.
    profile.channels.sort_by(|a, b| {
        (a.member.is_none(), &a.name, &a.channel).cmp(&(b.member.is_none(), &b.name, &b.channel))
    });
    profile
        .subs
        .sort_by(|a, b| (&a.name, &a.identity).cmp(&(&b.name, &b.identity)));
    if profile.owner != identity && present(&profile.owner) {
        profile.owner_link = Some(Link {
            identity: profile.owner.clone(),
            name: name(&profile.owner),
        });
    }
    profile
}

/// Reads the profile of `identity` from the daemon.
pub(crate) fn read(client: &mut Client, identity: &str) -> Result<Profile, Error> {
    #[derive(Deserialize)]
    struct Channels {
        channels: Vec<api::Channel>,
    }
    #[derive(Deserialize)]
    struct Members {
        members: Vec<api::Member>,
    }
    #[derive(Deserialize)]
    struct Cards {
        cards: Vec<api::Card>,
    }
    #[derive(Deserialize)]
    struct Statuses {
        statuses: Vec<api::MemberStatus>,
    }
    let me: api::Status = client.call_as(&Request::Status)?;
    let Channels { channels } = client.call_as(&Request::ChannelList)?;
    let mut snapshots = Vec::new();
    for held in channels
        .iter()
        .filter(|held| held.member && held.kind == "group")
    {
        let channel = || held.channel.clone();
        let Members { members } =
            client.call_as(&Request::ChannelMembers { channel: channel() })?;
        let Cards { cards } = client.call_as(&Request::CardList { channel: channel() })?;
        let Statuses { statuses } = client.call_as(&Request::StatusList { channel: channel() })?;
        snapshots.push(Snapshot {
            channel: held.clone(),
            members,
            cards,
            statuses,
        });
    }
    Ok(assemble(identity, &me.identity, &channels, &snapshots))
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

fn kind_label(kind: api::Kind) -> &'static str {
    match kind {
        api::Kind::Human => "Human",
        api::Kind::Agent => "Agent",
    }
}

/// The glance at `identity` shown on hover: picture, name, kind, status,
/// first line of the description, and an agent's owner.
pub(crate) fn glance(ui: &mut Ui, identity: &str, name: Option<&str>) {
    let people = People::get(ui.ctx());
    let glance = people.glances.get(identity).cloned().unwrap_or_default();
    let name = glance.name.as_deref().or(name);
    ui.set_max_width(280.0);
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::hover());
        crate::people::paint(ui, rect, people.faces.get(identity), identity, name);
        ui.vertical(|ui| {
            ui.label(
                RichText::new(
                    name.map_or_else(|| short(identity).to_owned(), |name| literal(name, false)),
                )
                .strong(),
            );
            if let Some(kind) = glance.kind {
                ui.label(caption(kind_label(kind)));
            }
        });
    });
    if let Some(status) = people.statuses.get(identity) {
        status_row(ui, status);
    }
    if !glance.about.is_empty() {
        ui.label(literal(&glance.about, false));
    }
    if let Some(owner) = &glance.owner {
        ui.label(caption(format!("Agent of {}", literal(owner, false))));
    }
}

/// The profile pane's state.
pub(crate) struct PersonView {
    pub identity: String,
    pub profile: Option<Profile>,
    pub error: Option<String>,
}

impl PersonView {
    pub fn new(identity: String) -> Self {
        Self {
            identity,
            profile: None,
            error: None,
        }
    }
}

/// What the pane asks for.
pub(crate) enum PaneAction {
    Close,
    /// Opens the profile of another participant.
    Open(String),
    /// Opens the direct channel with the participant.
    Direct(String, Option<String>),
    /// Opens a shared channel.
    Channel(String),
}

const AVATAR: f32 = 56.0;

/// Draws the profile pane.
pub(crate) fn pane(
    ui: &mut Ui,
    view: &PersonView,
    face: Option<&TextureHandle>,
) -> Option<PaneAction> {
    let mut action = None;
    ui.horizontal(|ui| {
        ui.label(RichText::new("Profile").size(18.0).strong());
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if Icon::Close
                .button(
                    ui,
                    egui::Id::unique("person-close"),
                    "Close profile",
                    true,
                    false,
                )
                .clicked()
            {
                action = Some(PaneAction::Close);
            }
        });
    });
    ui.add_space(8.0);
    if let Some(error) = &view.error {
        ui.label(RichText::new(error).color(WARNING));
    }
    let Some(profile) = &view.profile else {
        ui.label(caption("Loading…"));
        return action;
    };
    ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            action = body(ui, profile, face).or(action.take());
        });
    action
}

fn body(ui: &mut Ui, profile: &Profile, face: Option<&TextureHandle>) -> Option<PaneAction> {
    let mut action = None;
    let name = profile.name();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        let (rect, _) = ui.allocate_exact_size(vec2(AVATAR, AVATAR), Sense::hover());
        crate::people::paint(ui, rect, face, &profile.identity, name);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            ui.add_space(9.0);
            let title = name.map_or_else(
                || short(&profile.identity).to_owned(),
                |name| literal(name, false),
            );
            ui.label(RichText::new(title).strong().size(18.0));
            if let Some(card) = &profile.card {
                let verified = if card.kind_verified {
                    "confirmed by its owner"
                } else {
                    "self-declared"
                };
                ui.label(caption(format!("{} · {verified}", kind_label(card.kind))));
            }
            if profile.me {
                ui.label(caption("You"));
            }
        });
    });
    if let Some(status) = &profile.status {
        ui.add_space(4.0);
        status_row(ui, status);
        if let Some(until) = status.until_ms {
            ui.label(caption(format!(
                "Until {}",
                theme::time(until, "%Y-%m-%d %H:%M UTC")
            )));
        }
    }
    if profile.unknown() {
        ui.add_space(8.0);
        ui.label(caption(
            "No channel you are in holds anything about this participant.",
        ));
    }
    // The daemon opens a direct channel only with a member of a shared
    // group channel, and refuses one that has not confirmed its key; one
    // already open stays usable.
    let reachable = profile.direct.is_some()
        || profile
            .channels
            .iter()
            .any(|shared| shared.member.is_some());
    if !profile.me && reachable {
        ui.add_space(12.0);
        if ui
            .add_sized([ui.available_width(), 30.0], theme::primary("Message"))
            .clicked()
        {
            action = Some(PaneAction::Direct(
                profile.identity.clone(),
                name.map(str::to_owned),
            ));
        }
    }

    if let Some(card) = &profile.card {
        if !card.about.trim().is_empty() {
            heading(ui, "About");
            group(ui, |ui| {
                ui.label(literal(&card.about, true));
            });
        }
        if let Some(model) = &card.model {
            heading(ui, "Model");
            group(ui, |ui| {
                ui.label(RichText::new(literal(model, false)).monospace());
            });
        }
        if !card.skills.is_empty() {
            heading(ui, "Skills");
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                for skill in &card.skills {
                    chip(ui, &literal(skill, false));
                }
            });
        }
    }

    if profile.owner != profile.identity || profile.issuer.is_some() {
        heading(ui, "Accountable owner");
        match &profile.owner_link {
            Some(owner) => {
                if link(ui, owner) {
                    action = Some(PaneAction::Open(owner.identity.clone()));
                }
            }
            None => {
                ui.label(RichText::new(short(&profile.owner)).monospace());
            }
        }
        if let Some(kind) = &profile.kind {
            ui.label(caption(format!("Delegated as {}", literal(kind, false))));
        }
        if let Some(issuer) = &profile.issuer {
            heading(ui, "Sub-identity of");
            if link(ui, issuer) {
                action = Some(PaneAction::Open(issuer.identity.clone()));
            }
            if let Some(until) = profile.expires_ms {
                ui.label(caption(format!(
                    "Member until {} unless renewed",
                    theme::time(until, "%Y-%m-%d %H:%M UTC")
                )));
            }
        }
    }

    if !profile.channels.is_empty() {
        heading(ui, "Channels you share");
        for shared in &profile.channels {
            let title = shared.name.as_deref().map_or_else(
                || short(&shared.channel).to_owned(),
                |name| format!("# {}", literal(name, false)),
            );
            let summary = match shared.member {
                Some(member) => {
                    let role = if member.permanent && member.role == api::Role::Reader {
                        "Permanent observer"
                    } else {
                        theme::role(member.role)
                    };
                    let history = match member.history {
                        api::History::Full => "full history",
                        api::History::New => "history from admission",
                    };
                    format!("{role} · {history}")
                }
                None => "Former member".to_owned(),
            };
            if row(ui, &title, &summary) {
                action = Some(PaneAction::Channel(shared.channel.clone()));
            }
        }
    }

    if !profile.subs.is_empty() {
        heading(ui, "Sub-identities");
        for sub in &profile.subs {
            let title = sub.name.as_deref().map_or_else(
                || short(&sub.identity).to_owned(),
                |name| literal(name, false),
            );
            let channel = sub.channel_name.as_deref().map_or_else(
                || short(&sub.channel).to_owned(),
                |name| format!("# {}", literal(name, false)),
            );
            let summary = match sub.expires_ms {
                Some(until) => format!("{channel} · until {}", theme::time(until, "%d %b %H:%M")),
                None => channel,
            };
            if row(ui, &title, &summary) {
                action = Some(PaneAction::Open(sub.identity.clone()));
            }
        }
    }

    heading(ui, "Identity");
    key(ui, "Copy the identity", &profile.identity);
    if profile.owner != profile.identity {
        heading(ui, "Owner key");
        key(ui, "Copy the owner key", &profile.owner);
    }
    action
}

/// A status: its emoji drawn as a picture, as the timeline draws it, then
/// its text.
fn status_row(ui: &mut Ui, status: &api::StatusText) {
    ui.horizontal(|ui| {
        if let Some(emoji) = &status.emoji {
            let (rect, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
            crate::emoji::paint(ui, rect, emoji, theme::TEXT);
        }
        if !status.text.is_empty() {
            ui.label(literal(&status.text, false));
        }
    });
}

fn heading(ui: &mut Ui, text: &str) {
    ui.add_space(14.0);
    ui.label(RichText::new(text).size(12.0).strong().color(MUTED));
    ui.add_space(1.0);
}

/// A box across the pane for one part of the profile.
fn group<R>(ui: &mut Ui, content: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new()
        .fill(theme::SURFACE)
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(11, 9))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            content(ui)
        })
        .inner
}

/// A short label in a pill.
fn chip(ui: &mut Ui, text: &str) {
    egui::Frame::new()
        .fill(theme::SURFACE)
        .stroke(egui::Stroke::new(1.0_f32, theme::BORDER))
        .corner_radius(11)
        .inner_margin(egui::Margin::symmetric(9, 3))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(13.0));
        });
}

/// A participant's name that opens its profile. True when clicked.
fn link(ui: &mut Ui, link: &Link) -> bool {
    let text = link.name.as_deref().map_or_else(
        || short(&link.identity).to_owned(),
        |name| literal(name, false),
    );
    ui.add(egui::Link::new(RichText::new(text).color(ACCENT)))
        .on_hover_text("Show profile")
        .clicked()
}

/// A two-line row that takes clicks. True when clicked.
fn row(ui: &mut Ui, title: &str, summary: &str) -> bool {
    // The fill is painted under the text once the row's place is known.
    let fill = ui.painter().add(egui::Shape::Noop);
    let response = egui::Frame::new()
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(11, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 2.0;
            // Selectable labels would take the click from the row.
            ui.style_mut().interaction.selectable_labels = false;
            ui.label(RichText::new(title).strong());
            ui.label(caption(summary));
        })
        .response
        .interact(Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, title));
    let color = if response.hovered() {
        theme::HOVER
    } else {
        theme::SURFACE
    };
    ui.painter()
        .set(fill, egui::Shape::rect_filled(response.rect, 8.0, color));
    response.clicked()
}

fn key(ui: &mut Ui, label: &str, value: &str) {
    egui::Frame::new()
        .fill(theme::BACKGROUND)
        .stroke(egui::Stroke::new(1.0_f32, theme::BORDER))
        .corner_radius(8)
        .inner_margin(egui::Margin {
            left: 11,
            right: 4,
            top: 3,
            bottom: 3,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                // The key on one line, cut with an ellipsis, beside the
                // control that copies all of it.
                let text = theme::single_line(
                    ui,
                    value,
                    FontId::monospace(12.5),
                    theme::TEXT,
                    ui.available_width() - 36.0,
                );
                ui.label(text).on_hover_text(value);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if Icon::Copy
                        .button(ui, egui::Id::unique((label, value)), label, true, false)
                        .clicked()
                    {
                        ui.ctx().copy_text(value.to_owned());
                    }
                });
            });
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: &str = "0001:me";
    const MAYA: &str = "0001:maya";
    const AGENT: &str = "0001:agent";
    const HELPER: &str = "0001:helper";

    fn channel(token: &str, name: &str, member: bool) -> api::Channel {
        api::Channel {
            channel: token.into(),
            kind: "group".into(),
            name: Some(name.into()),
            peer: None,
            member,
            cursor: 0,
            unread: 0,
            successor: None,
            predecessor: None,
            succession_disputed: false,
            missing_history: None,
        }
    }

    fn member(identity: &str, owner: &str) -> api::Member {
        api::Member {
            identity: identity.into(),
            owner: owner.into(),
            kind: (identity != owner).then(|| "agent".into()),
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
            members,
            cards,
            statuses: Vec::new(),
        }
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
        assert_eq!(profile.kind.as_deref(), Some("agent"));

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
        direct.kind = "direct".into();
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
