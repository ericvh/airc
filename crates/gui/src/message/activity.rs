//! Reply summaries and emoji reactions beneath a message.

use std::collections::HashMap;

use airc_daemon::api::{EmojiReaction, Message, MessageActivity};
use egui::{FontId, Rect, RichText, Stroke, StrokeKind, Ui, pos2, vec2};

use crate::theme::{self, ACCENT, BORDER, MUTED, TOOLBAR, short};
use crate::{emoji, identifiers};

use super::Action;

const FOOTER_HEIGHT: f32 = 29.0;

pub(super) struct Activity {
    /// Identity and display name of each recent reply author.
    participants: Vec<(String, String)>,
    replies: usize,
    reactions: Vec<EmojiReaction>,
    /// Whether the replies of the message's thread address the reader.
    watched: bool,
}

impl Activity {
    pub(super) fn new(activity: &MessageActivity, names: &HashMap<String, String>) -> Self {
        Self {
            participants: activity
                .participants
                .iter()
                .map(|id| {
                    let name = names.get(id).map_or_else(|| short(id), String::as_str);
                    (id.clone(), name.to_owned())
                })
                .collect(),
            replies: activity.replies,
            reactions: activity.reactions.clone(),
            watched: activity.watched == Some(true),
        }
    }

    pub(super) fn height(&self) -> f32 {
        FOOTER_HEIGHT * (f32::from(self.replies > 0) + f32::from(!self.reactions.is_empty()))
    }

    pub(super) fn watched(&self) -> bool {
        self.watched
    }

    pub(super) fn reacted(&self, emoji: &str) -> bool {
        self.reactions.iter().any(|reaction| {
            reaction.mine
                && reaction
                    .emoji
                    .chars()
                    .eq(emoji.chars().filter(|&character| character != '\u{fe0f}'))
        })
    }

    pub(super) fn show(
        &self,
        ui: &mut Ui,
        position: egui::Pos2,
        right: f32,
        message: &Message,
        can_react: bool,
    ) -> Option<Action> {
        let mut result = None;
        let mut y = position.y;
        if !self.reactions.is_empty() {
            let available = right - position.x - if can_react { 35.0 } else { 0.0 };
            let fits = |width: f32| (width / 54.0).floor().max(0.0) as usize;
            let limit = if self.reactions.len() <= fits(available) {
                self.reactions.len()
            } else {
                fits(available - 36.0)
            };
            ui.scope_builder(
                egui::UiBuilder::new()
                    .id_salt((&message.id, "reactions"))
                    .max_rect(Rect::from_min_max(
                        pos2(position.x, y),
                        pos2(right, y + 24.0),
                    ))
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for reaction in self.reactions.iter().take(limit) {
                        let response = reaction_button(ui, message, reaction, can_react);
                        let tooltip = if reaction.mine {
                            "Remove your reaction"
                        } else {
                            "Add this reaction"
                        };
                        if response.on_hover_text(tooltip).clicked() {
                            result = Some(reaction_action(message, reaction));
                        }
                    }
                    if self.reactions.len() > limit {
                        let response = emoji::overflow(ui, self.reactions.len() - limit);
                        if let Some(choice) = egui::Popup::menu(&response)
                            .show(|ui| {
                                self.reactions[limit..].iter().find(|reaction| {
                                    reaction_button(ui, message, reaction, can_react).clicked()
                                })
                            })
                            .and_then(|popup| popup.inner)
                        {
                            result = Some(reaction_action(message, choice));
                        }
                    }
                    if can_react {
                        let add =
                            emoji::add(ui, ui.make_persistent_id("add-reaction"), "Add reaction");
                        if let Some(reaction) = pick_reaction(&add, message) {
                            result = Some(reaction);
                        }
                    }
                },
            );
            y += FOOTER_HEIGHT;
        }
        if self.replies > 0 && self.thread_summary(ui, pos2(position.x, y), right, message) {
            result = Some(Action::Reply(message.id.clone()));
        }
        result
    }

    /// Draws the participant avatars and reply count as one control that
    /// opens the thread, and reports whether it was clicked.
    fn thread_summary(
        &self,
        ui: &mut Ui,
        position: egui::Pos2,
        right: f32,
        message: &Message,
    ) -> bool {
        const AVATAR: f32 = 22.0;
        const GAP: f32 = 4.0;
        const PAD: f32 = 3.0;
        let label = if self.replies == 1 {
            "1 reply".to_owned()
        } else {
            format!("{} replies", self.replies)
        };
        let label =
            ui.painter()
                .layout_no_wrap(label, FontId::new(13.5, theme::bold_family()), ACCENT);
        let count = self.participants.len() as f32;
        let avatars = count * AVATAR + (count - 1.0).max(0.0) * GAP;
        let width = avatars + if count > 0.0 { 8.0 } else { 0.0 } + label.size().x;
        let bounds = Rect::from_min_size(
            pos2(position.x - PAD, position.y),
            vec2(
                (width + 2.0 * PAD).min(right - position.x + PAD),
                AVATAR + 2.0 * PAD,
            ),
        );
        let response = ui.interact(
            bounds,
            ui.make_persistent_id((&message.id, "thread-summary")),
            egui::Sense::click(),
        );
        let painter = ui.painter_at(bounds);
        if response.hovered() || response.has_focus() {
            painter.rect(
                bounds,
                7.0,
                TOOLBAR,
                Stroke::new(1.0_f32, BORDER),
                StrokeKind::Inside,
            );
        }
        let center = bounds.center().y;
        let mut x = position.x;
        for (identity, name) in &self.participants {
            let avatar = Rect::from_min_size(pos2(x, center - AVATAR / 2.0), vec2(AVATAR, AVATAR));
            crate::people::avatar(ui, avatar, identity, Some(name));
            x += AVATAR + GAP;
        }
        if count > 0.0 {
            x += 8.0 - GAP;
        }
        painter.galley(pos2(x, center - label.size().y / 2.0), label, ACCENT);
        let names = self
            .participants
            .iter()
            .map(|(_, name)| name.as_str())
            .collect::<Vec<_>>();
        response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_ui(|ui| {
                ui.label(RichText::new("Open thread").strong());
                if !names.is_empty() {
                    ui.label(identifiers::label(
                        &format!("Recent replies from {}", names.join(", ")),
                        12.0,
                        MUTED,
                    ));
                }
            })
            .clicked()
    }
}

pub(super) fn pick_reaction(response: &egui::Response, message: &Message) -> Option<Action> {
    emoji::picker(response).map(|emoji| Action::React {
        id: message.id.clone(),
        emoji,
        active: true,
    })
}

fn reaction_button(
    ui: &mut Ui,
    message: &Message,
    reaction: &EmojiReaction,
    can_react: bool,
) -> egui::Response {
    let response = emoji::button(
        ui,
        ui.make_persistent_id((
            "emoji-reaction",
            message.id.as_str(),
            reaction.emoji.as_str(),
        )),
        &reaction.emoji,
        reaction.count,
        reaction.mine,
        can_react,
    );
    #[cfg(test)]
    ui.ctx().data_mut(|data| {
        data.insert_temp(reaction_probe(&message.id, &reaction.emoji), response.id);
    });
    response
}

/// The storage key for a reaction's widget ID in headless tests.
#[cfg(test)]
pub(crate) fn reaction_probe(message: &str, emoji: &str) -> egui::Id {
    egui::Id::unique(("reaction-test-response", message, emoji))
}

fn reaction_action(message: &Message, reaction: &EmojiReaction) -> Action {
    Action::React {
        id: message.id.clone(),
        emoji: reaction.emoji.clone(),
        active: !reaction.mine,
    }
}
