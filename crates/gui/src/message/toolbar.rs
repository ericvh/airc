//! The message action strip and its menus.

use airc_api::api::Message;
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
    Remind,
    More,
}

impl Button<'_> {
    fn id(self, row: Id) -> Id {
        match self {
            Self::Quick(index, _) => row.with(("quick", index)),
            Self::React => row.with("react"),
            Self::Reply => row.with("reply"),
            Self::Forward => row.with("forward"),
            Self::Remind => row.with("remind"),
            Self::More => row.with("more"),
        }
    }
}

struct Commands<'a> {
    quick: &'a [String],
    content: bool,
    can: Permissions<'a>,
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
            (self.content && self.can.unread).then_some(Button::Remind),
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
    reminder_open: bool,
    menu_open: bool,
    revealed: bool,
}

impl<'a> Toolbar<'a> {
    pub(super) fn new(
        ui: &Ui,
        id: Id,
        rect: Rect,
        can: Permissions<'a>,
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
        // egui clips the hit rect to this UI. Most rows miss both the
        // message and its overhanging strip.
        let hover = ui.rect_contains_pointer(rect.union(strip))
            && (ui.rect_contains_pointer(strip)
                || (ui.rect_contains_pointer(rect)
                    && !ui.rect_contains_pointer(strip_at(rect.bottom()))));
        let keyboard = ui.memory(|memory| {
            commands
                .buttons()
                .any(|button| memory.has_focus(button.id(id)))
        });
        let any_open = egui::Popup::is_any_open(ui.ctx());
        let popup_open = |button: Button<'_>| {
            any_open && egui::Popup::is_id_open(ui.ctx(), button.id(id).with("popup"))
        };
        let reaction_open = popup_open(Button::React);
        let reminder_open = popup_open(Button::Remind);
        let menu_open = popup_open(Button::More);
        Self {
            id,
            strip,
            commands,
            reaction_open,
            reminder_open,
            menu_open,
            revealed: hover || keyboard || reaction_open || reminder_open || menu_open,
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
        // Use this frame's window state. egui remembers the previous modal
        // for one more pass, when hit targets already need to be back.
        if self.commands.can.toolbar_blocked
            && !self.revealed
            && !ui.ctx().has_accesskit_node(ui.unique_id())
        {
            return None;
        }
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
                    crate::icons::control(ui, bounds, style(&label, mine), |ui, response, _| {
                        emoji::paint(
                            ui,
                            Rect::from_center_size(response.rect.center(), vec2(18.0, 18.0)),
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
                Button::Remind => {
                    let reminder = crate::later::Saved::of(ui.ctx(), &message.id)
                        .and_then(|saved| saved.remind_ms);
                    let label = reminder.map_or_else(
                        || "Add a reminder".to_owned(),
                        |at| {
                            format!(
                                "Change reminder · {}",
                                crate::later::local_time(ui.ctx(), at)
                            )
                        },
                    );
                    let clock = Icon::Clock.control(
                        ui,
                        bounds,
                        style(&label, self.reminder_open || reminder.is_some()),
                    );
                    let menu = egui::Popup::menu(&clock)
                        .show(|ui| reminder_menu(ui, &message.id, reminder));
                    if reminder.is_some()
                        && clock.has_focus()
                        && !clock.hovered()
                        && !egui::Popup::is_any_open(ui.ctx())
                    {
                        egui::Tooltip::for_widget(&clock).show(|ui| ui.label(&label));
                    }
                    menu.and_then(|popup| popup.inner)
                }
                Button::More => {
                    let more =
                        Icon::More.control(ui, bounds, style("More actions", self.menu_open));
                    #[cfg(test)]
                    ui.ctx().data_mut(|data| {
                        data.insert_temp(Id::unique(("message-menu-probe", &message.id)), more.id)
                    });
                    egui::Popup::menu(&more)
                        .show(|ui| {
                            let Commands { content, can, .. } = self.commands;
                            let revise = Revise::of(
                                message,
                                can,
                                crate::people::People::get(ui.ctx()).me.as_deref(),
                                airc_api::text::now_ms(),
                            );
                            menu(
                                ui,
                                message,
                                &Menu {
                                    unread: can.unread,
                                    save: content && can.unread,
                                    watch: content && can.watch,
                                    promote: can.request_task && super::can_promote(message),
                                    copy: content,
                                    watched: activity.is_some_and(Activity::watched),
                                    saved: crate::later::Saved::of(ui.ctx(), &message.id),
                                    ignores: can.ignores,
                                    revise,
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
struct Menu<'a> {
    /// Mark unread: the client is connected.
    unread: bool,
    /// Save for later and remind: a message with content.
    save: bool,
    /// Watch its thread: a message with content in a group channel.
    watch: bool,
    /// Copy its text: a message with content.
    copy: bool,
    /// Start a channel task with this chat message's text.
    promote: bool,
    /// Whether its thread is watched.
    watched: bool,
    /// Whether it is saved for later, and its reminder.
    saved: Option<crate::later::Saved>,
    /// The channel's ignore rules when the app is ready to write a rule.
    ignores: Option<crate::ignores::InChannel<'a>>,
    /// Which edits and retractions it offers.
    revise: Revise,
}

/// The edit window of a chat message: 300 seconds from the message by its
/// author's clock.
const EDIT_WINDOW_MS: u64 = 300_000;

/// The edits and retractions a message's menu offers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Revise {
    /// Edit: the reader's own chat message, within the edit window, where
    /// the channel policy allows edits.
    edit: bool,
    /// Retract: the reader's own chat message.
    retract: bool,
    /// Remove as a moderator: another member's chat message.
    moderate: bool,
    /// Show the revisions: an edited message.
    revisions: bool,
}

impl Revise {
    fn of(message: &Message, can: Permissions<'_>, me: Option<&str>, now_ms: u64) -> Self {
        let chat = message.kind == airc_api::api::MessageKind::Chat;
        let own = me == Some(message.author.as_str());
        // By this computer's clock against the author's: for a daemon over
        // SSH they can differ. The offer is a guess; the daemon judges the
        // window by its own clock and refuses with `not_editable`.
        let recent = now_ms.saturating_sub(message.timestamp_ms) < EDIT_WINDOW_MS;
        Self {
            edit: chat && own && can.write && can.revising.edit && recent,
            retract: chat && own && can.write && can.revising.retract,
            moderate: chat && !own && can.write && can.revising.moderate,
            revisions: message.edited.is_some() && message.retraction.is_none(),
        }
    }
}

/// The items of a message's menu of actions, and the one chosen.
fn menu(ui: &mut Ui, message: &Message, offer: &Menu<'_>) -> Option<Action> {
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
    if offer.unread && Icon::Unread.menu_item(ui, "Mark unread").clicked() {
        choose(ui, Action::Unread(message.id.clone()));
    }
    if offer.save {
        let already_saved = offer.saved.is_some();
        let (icon, label) = if already_saved {
            (Icon::BookmarkRemove, "Remove from saved")
        } else {
            (Icon::Bookmark, "Add to saved")
        };
        if icon.menu_item(ui, label).clicked() {
            choose(ui, save(None, already_saved));
        }
        let reminder = offer.saved.and_then(|saved| saved.remind_ms);
        let label = if reminder.is_some() {
            "Change reminder"
        } else {
            "Add a reminder"
        };
        if let Some(action) = ui
            .menu_button((Icon::Clock.menu_glyph(), label), |ui| {
                reminder_menu(ui, &message.id, reminder)
            })
            .inner
            .flatten()
        {
            choose(ui, action);
        }
    }
    if offer.watch {
        let (icon, label) = if offer.watched {
            (Icon::BellOff, "Turn off notifications for replies")
        } else {
            (Icon::Bell, "Get notified about new replies")
        };
        if icon.menu_item(ui, label).clicked() {
            choose(
                ui,
                Action::Watch {
                    id: message.id.clone(),
                    watch: !offer.watched,
                },
            );
        }
    }
    if offer.promote && Icon::NewTask.menu_item(ui, "Promote to task…").clicked() {
        choose(ui, Action::PromoteToTask(message.id.clone()));
    }
    if offer.unread || offer.save || offer.watch || offer.promote {
        ui.separator();
    }
    if offer.copy {
        if Icon::Copy.menu_item(ui, "Copy message").clicked() {
            ui.ctx().copy_text(message.text.clone());
            ui.close();
        }
        if Icon::Copy.menu_item(ui, "Copy message reference").clicked() {
            choose(ui, Action::CopyReference(message.id.clone()));
        }
        ui.separator();
    }
    if let Some(rules) = offer.ignores
        && matches!(
            message.kind,
            airc_api::api::MessageKind::Chat | airc_api::api::MessageKind::Forward
        )
    {
        let ignored = rules.participant(&message.author);
        let (icon, label) = if ignored.here() {
            (Icon::Eye, "Unignore…")
        } else {
            (Icon::EyeOff, "Ignore…")
        };
        ui.menu_button((icon.menu_glyph(), label), |ui| {
            if !message.ignored && ui.button("This thread").clicked() {
                choose(
                    ui,
                    Action::SetIgnore(
                        airc_api::api::IgnoreScope::Message {
                            channel: rules.channel.to_owned(),
                            message: message.id.clone(),
                        },
                        true,
                    ),
                );
            }
            if let Some((scope, active)) = ignored.menu(
                ui,
                crate::ignores::Subject::Author(&message.author),
                rules.channel,
            ) {
                choose(ui, Action::SetIgnore(scope, active));
            }
        });
    }
    let revise = offer.revise;
    if revise.edit && Icon::Pencil.menu_item(ui, "Edit message").clicked() {
        choose(ui, Action::Edit(message.id.clone()));
    }
    if revise.revisions && Icon::History.menu_item(ui, "Show edits").clicked() {
        choose(ui, Action::Revisions(message.id.clone()));
    }
    if revise.retract && Icon::Trash.menu_item(ui, "Retract message…").clicked() {
        choose(
            ui,
            Action::Retract {
                id: message.id.clone(),
                moderation: false,
            },
        );
    }
    if revise.moderate && Icon::Trash.menu_item(ui, "Remove message…").clicked() {
        choose(
            ui,
            Action::Retract {
                id: message.id.clone(),
                moderation: true,
            },
        );
    }
    if revise != Revise::default() {
        ui.separator();
    }
    let task = match message.kind {
        airc_api::api::MessageKind::Request => Some(&message.id),
        airc_api::api::MessageKind::Progress
        | airc_api::api::MessageKind::Result
        | airc_api::api::MessageKind::Cancel => message.refers_to.as_ref(),
        _ => None,
    };
    if let Some(task) = task
        && Icon::NewTask.menu_item(ui, "Show task").clicked()
    {
        choose(ui, Action::ShowTask(task.clone()));
    }
    if Icon::Info.menu_item(ui, "Message details").clicked() {
        choose(ui, Action::Inspect(message.id.clone()));
    }
    chosen
}

fn reminder_menu(ui: &mut Ui, id: &str, reminder: Option<u64>) -> Option<Action> {
    let save = |remind_ms| Action::Save {
        id: id.to_owned(),
        remind_ms,
        remove: false,
    };
    for (label, at) in reminder_choices(Timestamp::now(), &TimeZone::system()) {
        if ui.button(label).clicked() {
            ui.close();
            return Some(save(Some(at)));
        }
    }
    if reminder.is_some() {
        ui.separator();
        if Icon::Close.menu_item(ui, "Remove reminder").clicked() {
            ui.close();
            return Some(save(None));
        }
    }
    None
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
    fn a_modal_suspends_hidden_message_buttons_until_it_closes() {
        let ctx = egui::Context::default();
        let message = crate::message::chat_message("msg:a", "0001:me");
        let id = Id::unique("message-toolbar");
        let rect = Rect::from_min_size(pos2(100., 130.), vec2(300., 70.));
        let buttons = |modal: bool| {
            let can = Permissions {
                toolbar_blocked: modal,
                ..Permissions::writer()
            };
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                Toolbar::new(ui, id, rect, can, true, &[]).show(ui, &message, None);
                if modal {
                    egui::Modal::new(Id::unique("settings")).show(ui.ctx(), |ui| {
                        ui.label("Settings");
                    });
                }
            });
            output.textures_delta.clear();
            ctx.read_response(Button::More.id(id)).is_some()
        };
        assert!(buttons(false));
        buttons(true);
        assert!(!buttons(true));
        assert!(buttons(false));
        ctx.enable_accesskit();
        buttons(true);
        assert!(buttons(true));
    }

    #[test]
    fn only_the_row_owning_the_visible_part_of_the_strip_reveals_its_actions() {
        let ctx = egui::Context::default();
        let frame = |point| {
            let mut shown = [false; 2];
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events: vec![egui::Event::PointerMoved(point)],
                    ..Default::default()
                },
                |ui| {
                    ui.set_clip_rect(Rect::from_min_max(pos2(80., 110.), pos2(500., 300.)));
                    for (row, top) in [100., 160.].into_iter().enumerate() {
                        let rect = Rect::from_min_size(pos2(100., top), vec2(350., 60.));
                        shown[row] = Toolbar::new(
                            ui,
                            Id::unique(row),
                            rect,
                            Permissions::writer(),
                            true,
                            &[],
                        )
                        .revealed();
                    }
                },
            );
            output.textures_delta.clear();
            shown
        };
        frame(pos2(0., 0.));
        assert_eq!(frame(pos2(400., 105.)), [false, false]);
        assert_eq!(frame(pos2(120., 155.)), [true, false]);
        assert_eq!(frame(pos2(400., 155.)), [false, true]);
        assert_eq!(frame(pos2(400., 175.)), [false, true]);
        assert_eq!(frame(pos2(460., 175.)), [false, false]);
    }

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
        let writer = Permissions::writer();
        assert_eq!(
            buttons(Kind::Chat, writer),
            [
                Button::Quick(0, "👍"),
                Button::Quick(1, "👀"),
                Button::React,
                Button::Reply,
                Button::Forward,
                Button::Remind,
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
            [Button::Forward, Button::Remind, Button::More]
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

    #[test]
    fn focused_reminder_shows_its_time_and_opens_the_menu_from_the_keyboard() {
        use airc_api::api::{LaterItem, LaterList};

        let ctx = egui::Context::default();
        let message = crate::message::chat_message("msg:a", "0001:me");
        let at = 1_785_000_000_000;
        crate::later::Later::default().receive(
            &ctx,
            Ok(LaterList {
                items: vec![LaterItem {
                    channel: "ch:a".into(),
                    message: message.id.clone(),
                    saved_ms: at - 1,
                    remind_ms: Some(at),
                    due: false,
                    entry: None,
                }],
                more: false,
            }),
        );
        let id = Id::unique("message-toolbar");
        let rect = Rect::from_min_size(pos2(100.0, 130.0), vec2(300.0, 70.0));
        let frame = |events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events,
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(500.0, 500.0))),
                    ..Default::default()
                },
                |ui| {
                    Toolbar::new(ui, id, rect, Permissions::writer(), true, &[])
                        .show(ui, &message, None);
                },
            );
            output.textures_delta.clear();
            output
        };
        let has_text = |output: &egui::FullOutput, label: &str| {
            output.shapes.iter().any(
                |shape| matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text() == label),
            )
        };
        let label = format!("Change reminder · {}", crate::later::local_time(&ctx, at));
        assert!(!has_text(&frame(Vec::new()), &label));
        ctx.memory_mut(|memory| memory.request_focus(Button::Remind.id(id)));
        frame(Vec::new());
        assert!(ctx.memory(|memory| memory.has_focus(Button::Remind.id(id))));
        assert!(has_text(&frame(Vec::new()), &label));
        frame(vec![egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        let opened = frame(Vec::new());
        assert!(has_text(&opened, "Remove reminder"));
        assert!(!has_text(&opened, &label));
    }

    #[test]
    fn edits_and_retractions_follow_the_author_the_window_and_the_policy() {
        let now = 1_785_000_000_000;
        let message = |author: &str, age_ms: u64| Message {
            timestamp_ms: now - age_ms,
            text: "helo".into(),
            ..crate::message::chat_message("msg:a", author)
        };
        let can = Permissions::writer();

        let me = Some("0001:me");
        let own = Revise::of(&message("0001:me", 10_000), can, me, now);
        assert!(own.edit && own.retract && !own.moderate && !own.revisions);
        // Past the 300 s window an author still retracts and no longer edits.
        let late = Revise::of(&message("0001:me", EDIT_WINDOW_MS), can, me, now);
        assert!(!late.edit && late.retract);
        // A policy that denies edits leaves retraction.
        let denied = Permissions {
            revising: crate::message::Revising {
                edit: false,
                ..can.revising
            },
            ..can
        };
        let own = Revise::of(&message("0001:me", 10_000), denied, me, now);
        assert!(!own.edit && own.retract);
        // Another member's message: removal only for a moderator.
        let other = Revise::of(&message("0001:other", 10_000), can, me, now);
        assert_eq!(other, Revise::default());
        let moderator = Permissions {
            revising: crate::message::Revising {
                moderate: true,
                ..can.revising
            },
            ..can
        };
        let other = Revise::of(&message("0001:other", 10_000), moderator, me, now);
        assert!(other.moderate && !other.edit && !other.retract);
        // A daemon not known to support edits, as one whose policy read
        // failed, offers neither edit nor retraction.
        let unknown = Permissions {
            revising: crate::message::Revising::default(),
            ..can
        };
        let own = Revise::of(&message("0001:me", 10_000), unknown, me, now);
        assert!(!own.edit && !own.retract);
        // A task request, or a retracted message, offers neither.
        let request = Message {
            kind: airc_api::api::MessageKind::Request,
            ..message("0001:me", 10_000)
        };
        assert_eq!(Revise::of(&request, moderator, me, now), Revise::default());
        // An edited message shows its edits.
        let edited = Message {
            edited: Some(airc_api::api::Edited {
                revision: "msg:b".into(),
                timestamp_ms: now,
                edits: 1,
            }),
            ..message("0001:other", 10_000)
        };
        assert!(Revise::of(&edited, can, me, now).revisions);
    }
}
