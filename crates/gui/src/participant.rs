//! Another participant as the channels this identity shares with it show
//! it: a glance on hover and a participant pane.
//!
//! Everything here is read from group channels of which this identity is a
//! current member. A channel it left or was removed from is not read, though
//! its daemon still holds the log. Nothing reports whether a participant is
//! connected.

use airc_api::api;
use egui::{
    Align, CursorIcon, FontId, Layout, RichText, ScrollArea, Sense, TextureHandle, Ui, vec2,
};

use crate::icons::Icon;
use crate::people::People;
use crate::reference::card;
use crate::theme::{self, MUTED, WARNING, accent, caption, literal, short};
use crate::widgets;

mod model;

use model::Link;
pub(crate) use model::{Glance, Participant, glances, read};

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
    card::header(ui, |ui| {
        ui.label(card::bold("Participant"));
        if let Some(channel) = &people.group {
            ui.label(card::meta(ui, people.location(channel, None)));
        }
    });
    card::body(ui, |ui| {
        card::person(ui, &people, identity, name, |ui| {
            card::prose(ui, theme::display_name(name, identity), true);
            let mut facts = Vec::new();
            if let Some(kind) = glance.kind {
                facts.push(kind_label(kind).to_owned());
            }
            if let Some(role) = people.roles.get(identity) {
                facts.push((*role).to_owned());
            }
            if let Some(owner) = &glance.owner {
                facts.push(format!("Owner {}", literal(owner, false)));
            }
            if !facts.is_empty() {
                ui.label(card::meta(ui, facts.join(" · ")));
            }
            let full = literal(identity, false);
            let abbreviated = if full.len() > 16 && full.is_ascii() {
                format!("{}…{}", &full[..9], &full[full.len() - 4..])
            } else {
                full.clone()
            };
            ui.label(card::code(ui, abbreviated).color(theme::PROSE))
                .on_hover_text(full);
            if !glance.about.is_empty() {
                card::prose(ui, literal(&glance.about, false), false);
            }
            let now = airc_api::text::now_ms();
            if let Some(status) = people.statuses.get(identity)
                && status.until_ms.is_none_or(|ms| ms > now)
            {
                let mut label = "Published status".to_owned();
                if let Some(ms) = status.until_ms {
                    label.push_str(&format!(" · Until {}", theme::time(ms, "%H:%M UTC")));
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(ms - now));
                }
                card::excerpt(ui, &label, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        if let Some(emoji) = &status.emoji {
                            let (rect, _) = ui.allocate_exact_size(vec2(16., 16.), Sense::hover());
                            crate::emoji::paint(ui, rect, emoji, theme::TEXT);
                        }
                        if !status.text.is_empty() {
                            card::prose(ui, literal(&status.text, false), false);
                        }
                    });
                });
            }
        });
    });
}

/// The participant pane's state.
pub(crate) struct ParticipantView {
    pub identity: String,
    pub profile: Option<Participant>,
    pub error: Option<String>,
}

impl ParticipantView {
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
    Introduce(String),
    Close,
    /// Opens the profile of another participant.
    Open(String),
    /// Opens the direct channel with the participant.
    Direct(String, Option<String>),
    /// Opens a shared channel.
    Channel(String),
    /// Previews the participant's admissions in groups whose creator seat is ours.
    RevokeMembershipPlan(String),
}

const AVATAR: f32 = 56.0;

/// Draws the participant pane.
pub(crate) fn pane(
    ui: &mut Ui,
    view: &ParticipantView,
    face: Option<&TextureHandle>,
) -> Option<PaneAction> {
    let mut action = None;
    ui.horizontal(|ui| {
        ui.label(RichText::new("Participant").size(18.0).strong());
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

fn body(ui: &mut Ui, profile: &Participant, face: Option<&TextureHandle>) -> Option<PaneAction> {
    let mut action = None;
    let name = profile.name();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        let (rect, _) = ui.allocate_exact_size(vec2(AVATAR, AVATAR), Sense::hover());
        crate::people::paint(ui, rect, face, &profile.identity, name);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            ui.add_space(9.0);
            let title = theme::display_name(name, &profile.identity);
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
        if ui
            .add_sized(
                [ui.available_width(), 28.0],
                egui::Button::new("Introduce to…"),
            )
            .clicked()
        {
            action = Some(PaneAction::Introduce(profile.identity.clone()));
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

    if !profile.me && reachable && ui.link("Revoke membership across channels…").clicked() {
        action = Some(PaneAction::RevokeMembershipPlan(profile.identity.clone()));
    }

    if !profile.channels.is_empty() {
        heading(ui, "Channels you share");
        for shared in &profile.channels {
            let title = theme::channel_label(shared.name.as_deref(), &shared.channel);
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
            let title = theme::display_name(sub.name.as_deref(), &sub.identity);
            let channel = theme::channel_label(sub.channel_name.as_deref(), &sub.channel);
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
    let text = theme::display_name(link.name.as_deref(), &link.identity);
    ui.add(egui::Link::new(RichText::new(text).color(accent())))
        .on_hover_text("Show participant")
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
    let margin = egui::Margin {
        left: 11,
        right: 4,
        top: 3,
        bottom: 3,
    };
    widgets::key_box(ui, theme::BACKGROUND, margin, |ui| {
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
            widgets::copy_at_end(ui, |_| egui::Id::unique((label, value)), label, value);
        });
    });
}
