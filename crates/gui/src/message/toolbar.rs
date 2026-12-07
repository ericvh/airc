//! The message action strip and its menus.

use airc_daemon::api::Message;
use egui::{Id, Rect, Stroke, StrokeKind, Ui, pos2, vec2};
use jiff::Timestamp;
use jiff::tz::TimeZone;

use crate::emoji;
use crate::icons::{Control, Icon};
use crate::theme::{self, TEXT};

use super::activity::{Activity, pick_reaction};
use super::{Action, Permissions};

const BUTTON_WIDTH: f32 = 28.0;
const BUTTON_HEIGHT: f32 = 25.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Button<'a> {
    Quick(usize, &'a str),
    React,
    Reply,
    Forward,
    More,
}

impl Button<'_> {
    fn id(self, row: Id) -> Id {
        match self {
            Self::Quick(index, _) => row.with(("quick", index)),
            Self::React => row.with("react"),
            Self::Reply => row.with("reply"),
            Self::Forward => row.with("forward"),
            Self::More => row.with("more"),
        }
    }
}

struct Commands<'a> {
    quick: &'a [String],
    content: bool,
    can: Permissions,
}

impl<'a> Commands<'a> {
    fn can_reply(&self) -> bool {
        self.content && self.can.write
    }

    fn buttons(&self) -> impl Iterator<Item = Button<'a>> {
        let reply = self.can_reply();
        let quick = if reply { self.quick } else { &[] };
        let controls = [
            reply.then_some(Button::React),
            reply.then_some(Button::Reply),
            (self.content && self.can.unread).then_some(Button::Forward),
            Some(Button::More),
        ];
        quick
            .iter()
            .enumerate()
            .map(|(index, emoji)| Button::Quick(index, emoji))
            .chain(controls.into_iter().flatten())
    }
}

pub(super) struct Toolbar<'a> {
    id: Id,
    strip: Rect,
    commands: Commands<'a>,
    reaction_open: bool,
    menu_open: bool,
    revealed: bool,
}

impl<'a> Toolbar<'a> {
    pub(super) fn new(
        ui: &Ui,
        id: Id,
        rect: Rect,
        can: Permissions,
        content: bool,
        quick: &'a [String],
    ) -> Self {
        let commands = Commands {
            quick,
            content,
            can,
        };
        let size = vec2(
            commands.buttons().count() as f32 * BUTTON_WIDTH + 6.0,
            BUTTON_HEIGHT + 8.0,
        );
        // Each strip straddles its row's top edge. The row above yields the
        // matching part of its bottom edge to the next row's strip.
        let strip_at = |edge: f32| {
            Rect::from_min_size(
                pos2(rect.right() - 22.0 - size.x, (edge - size.y / 2.0).round()),
                size,
            )
        };
        let strip = strip_at(rect.top());
        let clip = ui.clip_rect();
        let hover = (ui.rect_contains_pointer(rect.intersect(clip))
            && !ui.rect_contains_pointer(strip_at(rect.bottom())))
            || ui.rect_contains_pointer(strip.intersect(clip));
        let keyboard = ui.memory(|memory| {
            commands
                .buttons()
                .any(|button| memory.has_focus(button.id(id)))
        });
        let popup_open =
            |button: Button<'_>| egui::Popup::is_id_open(ui.ctx(), button.id(id).with("popup"));
        let reaction_open = popup_open(Button::React);
        let menu_open = popup_open(Button::More);
        Self {
            id,
            strip,
            commands,
            reaction_open,
            menu_open,
            revealed: hover || keyboard || reaction_open || menu_open,
        }
    }

    pub(super) fn revealed(&self) -> bool {
        self.revealed
    }

    pub(super) fn can_reply(&self) -> bool {
        self.commands.can_reply()
    }

    pub(super) fn show(
        &self,
        ui: &mut Ui,
        message: &Message,
        activity: Option<&Activity>,
    ) -> Option<Action> {
        if self.revealed {
            ui.painter().rect(
                self.strip,
                8.0,
                theme::ACTIONS,
                Stroke::new(1.0_f32, theme::ACTIONS_BORDER),
                StrokeKind::Inside,
            );
        }
        let mut action = None;
        for (column, button) in self.commands.buttons().enumerate() {
            let bounds = Rect::from_min_size(
                self.strip.min + vec2(3.0 + column as f32 * BUTTON_WIDTH, 4.0),
                vec2(BUTTON_WIDTH, BUTTON_HEIGHT),
            );
            let style = |label, selected| Control {
                id: button.id(self.id),
                label,
                visible: self.revealed,
                selected,
            };
            let chosen = match button {
                Button::Quick(_, emoji) => {
                    let mine = activity.is_some_and(|activity| activity.reacted(emoji));
                    let label = if mine {
                        format!("Remove your {emoji} reaction")
                    } else {
                        format!("React with {emoji}")
                    };
                    crate::icons::control(ui, bounds, style(&label, mine), |ui, rect, _| {
                        emoji::paint(
                            ui,
                            Rect::from_center_size(rect.center(), vec2(18.0, 18.0)),
                            emoji,
                            TEXT,
                        );
                    })
                    .clicked()
                    .then(|| Action::React {
                        id: message.id.clone(),
                        emoji: emoji.to_owned(),
                        active: !mine,
                    })
                }
                Button::React => {
                    let response = Icon::React.control(
                        ui,
                        bounds,
                        style("Add emoji reaction", self.reaction_open),
                    );
                    pick_reaction(&response, message)
                }
                Button::Reply => Icon::Reply
                    .control(ui, bounds, style("Reply in thread", false))
                    .clicked()
                    .then(|| Action::Reply(message.id.clone())),
                Button::Forward => Icon::Forward
                    .control(ui, bounds, style("Forward message", false))
                    .clicked()
                    .then(|| Action::Forward(message.id.clone())),
                Button::More => {
                    let more =
                        Icon::More.control(ui, bounds, style("More actions", self.menu_open));
                    egui::Popup::menu(&more)
                        .show(|ui| {
                            let Commands { content, can, .. } = self.commands;
                            menu(
                                ui,
                                message,
                                &Menu {
                                    unread: can.unread,
                                    save: content && can.unread,
                                    watch: content && can.watch,
                                    copy: content,
                                    watched: activity.is_some_and(Activity::watched),
                                    saved: crate::later::Saved::of(ui.ctx(), &message.id),
                                },
                            )
                        })
                        .and_then(|popup| popup.inner)
                }
            };
            action = chosen.or(action);
        }
        action
    }
}

/// What the menu of a message offers.
struct Menu {
    /// Mark unread: the client is connected.
    unread: bool,
    /// Save for later and remind: a message with content.
    save: bool,
    /// Watch its thread: a message with content in a group channel.
    watch: bool,
    /// Copy its text: a message with content.
    copy: bool,
    /// Whether its thread is watched.
    watched: bool,
    /// Whether it is saved for later, and its reminder.
    saved: Option<crate::later::Saved>,
}

/// The items of a message's menu of actions, and the one chosen.
fn menu(ui: &mut Ui, message: &Message, offer: &Menu) -> Option<Action> {
    let mut chosen = None;
    let mut choose = |ui: &mut Ui, action: Action| {
        chosen = Some(action);
        ui.close();
    };
    let save = |remind_ms, remove| Action::Save {
        id: message.id.clone(),
        remind_ms,
        remove,
    };
    if offer.unread && ui.button("Mark unread").clicked() {
        choose(ui, Action::Unread(message.id.clone()));
    }
    if offer.save {
        if offer.saved.is_some() {
            if ui.button("Remove from saved").clicked() {
                choose(ui, save(None, true));
            }
        } else if ui.button("Add to saved").clicked() {
            choose(ui, save(None, false));
        }
        let reminder = offer.saved.and_then(|saved| saved.remind_ms);
        let label = if reminder.is_some() {
            "Change reminder"
        } else {
            "Add a reminder"
        };
        ui.menu_button(label, |ui| {
            for (label, at) in reminder_choices(Timestamp::now(), &TimeZone::system()) {
                if ui.button(label).clicked() {
                    choose(ui, save(Some(at), false));
                }
            }
            if reminder.is_some() {
                ui.separator();
                if ui.button("Remove reminder").clicked() {
                    choose(ui, save(None, false));
                }
            }
        });
    }
    if offer.watch {
        let label = if offer.watched {
            "Turn off notifications for replies"
        } else {
            "Get notified about new replies"
        };
        if ui.button(label).clicked() {
            choose(
                ui,
                Action::Watch {
                    id: message.id.clone(),
                    watch: !offer.watched,
                },
            );
        }
    }
    if offer.unread || offer.save || offer.watch {
        ui.separator();
    }
    if offer.copy {
        if ui.button("Copy message").clicked() {
            ui.ctx().copy_text(message.text.clone());
            ui.close();
        }
        ui.separator();
    }
    if ui.button("Message details").clicked() {
        choose(ui, Action::Inspect(message.id.clone()));
    }
    chosen
}

/// The reminder times the menu offers, by the local clock: soon, later
/// today, tomorrow morning, and next Monday morning.
fn reminder_choices(now: Timestamp, zone: &TimeZone) -> Vec<(&'static str, u64)> {
    let today = now.to_zoned_datetime(zone.clone()).date();
    let morning = |date: jiff::civil::Date| {
        date.at(9, 0, 0, 0)
            .to_zoned_datetime(zone.clone())
            .ok()
            .map(|at| at.timestamp())
    };
    let soon = [
        ("In 20 minutes", 20),
        ("In 1 hour", 60),
        ("In 3 hours", 180),
    ]
    .map(|(label, minutes)| {
        (
            label,
            now.checked_add(jiff::SignedDuration::from_mins(minutes))
                .ok(),
        )
    });
    let mornings = [
        ("Tomorrow morning", today.tomorrow().ok().and_then(morning)),
        (
            "Next Monday morning",
            today
                .nth_weekday(1, jiff::civil::Weekday::Monday)
                .ok()
                .and_then(morning),
        ),
    ];
    soon.into_iter()
        .chain(mornings)
        .filter_map(|(label, at)| Some((label, u64::try_from(at?.as_millisecond()).ok()?)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::message::Kind;

    #[test]
    fn buttons_follow_the_message_kind_and_reader_permissions() {
        let quick = ["👍".to_owned(), "👀".to_owned()];
        let buttons = |kind: Kind, can| {
            Commands {
                quick: &quick,
                content: kind.has_message_actions(),
                can,
            }
            .buttons()
            .collect::<Vec<_>>()
        };
        let writer = Permissions {
            write: true,
            watch: true,
            unread: true,
        };
        assert_eq!(
            buttons(Kind::Chat, writer),
            [
                Button::Quick(0, "👍"),
                Button::Quick(1, "👀"),
                Button::React,
                Button::Reply,
                Button::Forward,
                Button::More,
            ]
        );
        assert_eq!(
            buttons(
                Kind::Result,
                Permissions {
                    write: false,
                    ..writer
                }
            ),
            [Button::Forward, Button::More]
        );
        assert_eq!(buttons(Kind::Forward, writer), [Button::More]);
        assert_eq!(buttons(Kind::Unknown, writer), [Button::More]);
    }

    #[test]
    fn reminder_choices_roll_over_at_midnight_and_on_monday() {
        let ms = |text: &str| {
            u64::try_from(text.parse::<Timestamp>().unwrap().as_millisecond()).unwrap()
        };
        let sunday = "2026-12-06T23:30:00Z".parse().unwrap();
        assert_eq!(
            reminder_choices(sunday, &TimeZone::UTC),
            [
                ("In 20 minutes", ms("2026-12-06T23:50:00Z")),
                ("In 1 hour", ms("2026-12-07T00:30:00Z")),
                ("In 3 hours", ms("2026-12-07T02:30:00Z")),
                ("Tomorrow morning", ms("2026-12-07T09:00:00Z")),
                ("Next Monday morning", ms("2026-12-07T09:00:00Z")),
            ]
        );
        let monday = "2026-12-07T10:00:00Z".parse().unwrap();
        assert_eq!(
            reminder_choices(monday, &TimeZone::UTC).last(),
            Some(&("Next Monday morning", ms("2026-12-14T09:00:00Z")))
        );
    }
}
