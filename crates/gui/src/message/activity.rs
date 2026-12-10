//! Reply summaries and emoji reactions beneath a message.

use std::collections::HashMap;

use airc_api::api::{EmojiReaction, Message, MessageActivity};
use egui::{FontId, Rect, Stroke, StrokeKind, Ui, pos2, vec2};
use jiff::{Timestamp, tz::TimeZone};

use crate::emoji;
use crate::icons::Icon;
use crate::preferences::Preferences;
use crate::theme::{self, BORDER, MUTED, TOOLBAR, accent, short};

use super::Action;

const REACTION_HEIGHT: f32 = 29.0;
const REPLY_HEIGHT: f32 = 34.0;

pub(super) struct Activity {
    /// Identity and display name of each recent reply author.
    participants: Vec<(String, String)>,
    replies: usize,
    last_reply_ms: Option<u64>,
    reactions: Vec<Reaction>,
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
            last_reply_ms: activity.last_reply_ms,
            reactions: activity
                .reactions
                .iter()
                .map(|reaction| Reaction::new(reaction, names))
                .collect(),
            watched: activity.watched == Some(true),
        }
    }

    pub(super) fn height(&self) -> f32 {
        REPLY_HEIGHT * f32::from(self.replies > 0)
            + REACTION_HEIGHT * f32::from(!self.reactions.is_empty())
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
                        if response.clicked() {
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
            y += REACTION_HEIGHT;
        }
        if self.replies > 0 && self.thread_summary(ui, pos2(position.x, y), right, &message.id) {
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
        message_id: &str,
    ) -> bool {
        const AVATAR: f32 = 24.0;
        const GAP: f32 = 4.0;
        const PAD: f32 = 5.0;
        const CHEVRON_SLOT: f32 = 22.0;
        let label = if self.replies == 1 {
            "1 reply".to_owned()
        } else {
            format!("{} replies", self.replies)
        };
        let count =
            ui.painter()
                .layout_no_wrap(label, FontId::new(13.5, theme::bold_family()), accent());
        let bounds = Rect::from_min_max(
            pos2(position.x - PAD, position.y),
            pos2(right, position.y + REPLY_HEIGHT - 2.0),
        );
        if bounds.width() <= 0.0 {
            return false;
        }
        let response = ui
            .interact(
                bounds,
                ui.make_persistent_id((message_id, "thread-summary")),
                egui::Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, count.text()));
        let painter = ui.painter_at(bounds);
        let reveal = response.hovered() || response.has_focus();
        let chevron_fits = bounds.width() >= count.size().x + CHEVRON_SLOT + 2.0 * PAD;
        let content_right = right - if chevron_fits { CHEVRON_SLOT } else { PAD };
        let center = bounds.center().y;
        if reveal {
            painter.rect(
                bounds,
                7.0,
                TOOLBAR,
                Stroke::new(1.0_f32, BORDER),
                StrokeKind::Inside,
            );
            if chevron_fits {
                Icon::ChevronRight.paint(
                    &painter,
                    pos2(right - CHEVRON_SLOT * 0.5, center),
                    14.0,
                    MUTED,
                );
            }
        }
        let mut x = position.x;
        for (identity, name) in &self.participants {
            if x + AVATAR + GAP + count.size().x > content_right {
                break;
            }
            let avatar = Rect::from_min_size(pos2(x, center - AVATAR / 2.0), vec2(AVATAR, AVATAR));
            crate::people::avatar(ui, avatar, identity, Some(name));
            x += AVATAR + GAP;
        }
        painter.galley(
            pos2(x, center - count.size().y / 2.0),
            count.clone(),
            accent(),
        );
        let last_reply_x = x + count.size().x + 8.0;
        if reveal
            && content_right - last_reply_x > 12.0
            && let Some(at) = self.last_reply_ms.and_then(theme::timestamp)
        {
            let label = last_reply_label(
                at,
                Timestamp::now(),
                &TimeZone::system(),
                Preferences::get(ui.ctx()).time_format(),
            );
            let timestamp = theme::single_line(
                ui,
                &label,
                FontId::proportional(13.5),
                MUTED,
                content_right - last_reply_x,
            );
            painter.galley(
                pos2(last_reply_x, center - timestamp.size().y / 2.0),
                timestamp,
                MUTED,
            );
        }
        response.clicked()
    }
}

struct Reaction {
    emoji: String,
    count: usize,
    mine: bool,
    actors: String,
}

impl Reaction {
    fn new(reaction: &EmojiReaction, names: &HashMap<String, String>) -> Self {
        let mut actors: Vec<_> = reaction
            .reactors
            .iter()
            .take(reaction.count)
            .map(|id| {
                theme::literal(
                    names.get(id).map_or_else(|| short(id), String::as_str),
                    false,
                )
            })
            .collect();
        let others = reaction.count.saturating_sub(actors.len());
        let actors = if actors.is_empty() {
            format!("{others} {}", if others == 1 { "person" } else { "people" })
        } else {
            if others > 0 {
                actors.push(format!(
                    "{others} {}",
                    if others == 1 { "other" } else { "others" }
                ));
            }
            match actors.as_slice() {
                [only] => only.clone(),
                [first, second] => format!("{first} and {second}"),
                [first @ .., last] => format!("{}, and {last}", first.join(", ")),
                [] => unreachable!("the list has at least one known actor"),
            }
        };
        Self {
            emoji: reaction.emoji.clone(),
            count: reaction.count,
            mine: reaction.mine,
            actors,
        }
    }
}

fn last_reply_label(at: Timestamp, now: Timestamp, zone: &TimeZone, format: &str) -> String {
    let at = at.to_zoned_datetime(zone.clone());
    let today = now.to_zoned_datetime(zone.clone()).date();
    let date = at.date();
    let day = if date == today {
        "today".to_owned()
    } else if date.tomorrow().ok() == Some(today) {
        "yesterday".to_owned()
    } else {
        let format = if date.year() == today.year() {
            "%b %-d"
        } else {
            "%b %-d, %Y"
        };
        date.strftime(format).to_string()
    };
    format!("Last reply {day} at {}", at.strftime(format))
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
    reaction: &Reaction,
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
    emoji::reaction_hover::show(&response, &reaction.emoji, &reaction.actors);
    response
}

/// The storage key for a reaction's widget ID in headless tests.
#[cfg(test)]
pub(crate) fn reaction_probe(message: &str, emoji: &str) -> egui::Id {
    egui::Id::unique(("reaction-test-response", message, emoji))
}

fn reaction_action(message: &Message, reaction: &Reaction) -> Action {
    Action::React {
        id: message.id.clone(),
        emoji: reaction.emoji.clone(),
        active: !reaction.mine,
    }
}

#[cfg(test)]
mod tests {
    use egui::{Context, Event, Modifiers, PointerButton, RawInput, Shape};

    use super::*;

    #[test]
    fn reaction_names_include_the_remaining_count_and_support_older_summaries() {
        let mut summary = EmojiReaction {
            emoji: "🎉".to_owned(),
            count: 6,
            reactors: ["a", "b", "c", "d"].map(str::to_owned).into(),
            mine: false,
        };
        let names = [("a", "Ada"), ("b", "Blake"), ("c", "Chen"), ("d", "Daria")]
            .map(|(id, name)| (id.to_owned(), name.to_owned()))
            .into();
        assert_eq!(
            Reaction::new(&summary, &names).actors,
            "Ada, Blake, Chen, Daria, and 2 others"
        );
        summary.reactors.clear();
        assert_eq!(Reaction::new(&summary, &names).actors, "6 people");
    }

    #[test]
    fn the_reply_row_reveals_details_and_opens_at_its_far_edge() {
        let ctx = Context::default();
        theme::install(&ctx);
        let activity = Activity {
            participants: Vec::new(),
            replies: 4,
            last_reply_ms: Some(1_785_000_000_000),
            reactions: Vec::new(),
            watched: false,
        };
        let point = pos2(289.0, 55.0);
        let render = |events| {
            let mut clicked = false;
            let mut output = ctx.run_ui(
                RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    clicked = activity.thread_summary(ui, pos2(20.0, 40.0), 300.0, "message");
                },
            );
            output.textures_delta.clear();
            (output, clicked)
        };
        let date_visible = |output: &egui::FullOutput| {
            output.shapes.iter().any(|shape| {
            matches!(&shape.shape, Shape::Text(text) if text.galley.text().starts_with("Last reply "))
        })
        };
        let border_visible = |output: &egui::FullOutput| {
            output.shapes.iter().any(|shape| {
            matches!(&shape.shape, Shape::Rect(rect) if rect.rect == Rect::from_min_max(pos2(15.0, 40.0), pos2(300.0, 72.0)) && rect.stroke.color == BORDER)
        })
        };
        let (idle, _) = render(Vec::new());
        assert!(!date_visible(&idle));
        assert!(!border_visible(&idle));

        let (hover, _) = render(vec![Event::PointerMoved(point)]);
        assert!(date_visible(&hover));
        assert!(border_visible(&hover));
        assert!(hover.shapes.iter().any(|shape| matches!(&shape.shape, Shape::Path(path) if path.points.len() >= 3 && path.points.iter().all(|point| point.x > 280.0))));

        let press = |pressed| Event::PointerButton {
            pos: point,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        assert!(!render(vec![press(true)]).1);
        assert!(render(vec![press(false)]).1);
    }

    #[test]
    fn reply_times_use_the_local_day_and_clock_setting() {
        let zone = TimeZone::get("America/New_York").unwrap();
        let at = "2026-12-07T21:33:00Z".parse::<Timestamp>().unwrap();
        assert_eq!(
            last_reply_label(at, at, &zone, "%-I:%M %p"),
            "Last reply today at 4:33 PM"
        );
        let now = "2026-12-08T05:00:00Z".parse::<Timestamp>().unwrap();
        assert_eq!(
            last_reply_label(at, now, &zone, "%H:%M"),
            "Last reply yesterday at 16:33"
        );
    }
}
