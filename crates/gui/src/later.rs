//! Messages saved for later: the list in the left pane, and what the
//! timeline marks.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use airc_api::api::{Channel, LaterItem, LaterList};
use egui::{
    Color32, Context, FontId, Id, Rect, RichText, Role, ScrollArea, Sense, Ui, WidgetInfo, pos2,
    vec2,
};

use crate::daemon::Target;
use crate::icons::{Control, Icon};
use crate::theme::{self, ERROR, HOVER, MUTED, TEXT, WARNING, accent, caption, literal};

/// Whether a message is saved for later, and its reminder, as the last
/// answer of the daemon told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Saved {
    /// When it reminds this identity, Unix milliseconds.
    pub remind_ms: Option<u64>,
    /// Whether the reminder time has passed.
    pub due: bool,
}

impl Saved {
    fn id() -> Id {
        Id::unique("saved-for-later")
    }

    /// Releases the previous connection's saved marks.
    pub(crate) fn clear(ctx: &Context) {
        ctx.data_mut(|data| data.remove::<Arc<HashMap<String, Self>>>(Self::id()));
    }

    /// The saved state of `message`, if it is saved.
    pub(crate) fn of(ctx: &Context, message: &str) -> Option<Self> {
        ctx.data(|data| {
            data.get_temp::<Arc<HashMap<String, Self>>>(Self::id())?
                .get(message)
                .copied()
        })
    }

    fn store(ctx: &Context, list: &LaterList) -> HashSet<String> {
        let saved: HashMap<String, Self> = list
            .items
            .iter()
            .map(|item| {
                (
                    item.message.clone(),
                    Self {
                        remind_ms: item.remind_ms,
                        due: item.due,
                    },
                )
            })
            .collect();
        ctx.data_mut(|data| {
            let previous = data
                .get_temp::<Arc<HashMap<String, Self>>>(Self::id())
                .unwrap_or_default();
            let changed = saved
                .iter()
                .filter(|(id, value)| previous.get(*id) != Some(*value))
                .map(|(id, _)| id.clone())
                .chain(
                    previous
                        .keys()
                        .filter(|id| !saved.contains_key(*id))
                        .cloned(),
                )
                .collect();
            data.insert_temp(Self::id(), Arc::new(saved));
            changed
        })
    }
}

/// The Later list, shown in the left pane in place of the conversations.
#[derive(Default)]
pub(crate) struct Later {
    /// Whether the left pane shows it.
    pub open: bool,
    list: Option<LaterList>,
    error: Option<String>,
}

pub(crate) enum LaterAction {
    /// Open the message in its conversation.
    Open(Target),
    /// Take the message off the list.
    Done(Target),
}

/// What the rows name: conversation titles and display names.
pub(crate) struct Labels<'a> {
    pub channels: &'a [Channel],
    pub dms: &'a HashMap<String, String>,
    pub names: &'a HashMap<String, String>,
}

impl Later {
    /// Takes the list from the daemon and returns the messages whose marks changed.
    pub fn receive(&mut self, ctx: &Context, result: Result<LaterList, String>) -> HashSet<String> {
        match result {
            Ok(list) => {
                self.error = None;
                if self.list.as_ref() == Some(&list) {
                    return HashSet::new();
                }
                let changed = Saved::store(ctx, &list);
                self.list = Some(list);
                changed
            }
            Err(error) => {
                self.error = Some(error);
                HashSet::new()
            }
        }
    }

    /// Reminders that are due.
    pub fn due(&self) -> usize {
        self.list
            .as_ref()
            .map_or(0, |list| list.items.iter().filter(|item| item.due).count())
    }

    /// Draws the list: due reminders first, as the daemon orders it.
    pub fn show(&self, ui: &mut Ui, labels: &Labels<'_>) -> Option<LaterAction> {
        if let Some(error) = &self.error {
            ui.label(RichText::new(error).color(ERROR));
        }
        let Some(list) = &self.list else {
            if self.error.is_none() {
                ui.spinner();
            }
            return None;
        };
        if list.items.is_empty() {
            ui.label(caption(
                "Nothing saved. Save a message or set a reminder from its More actions menu.",
            ));
            return None;
        }
        let mut action = None;
        ScrollArea::vertical()
            .id_salt("later-list")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for item in &list.items {
                    if let Some(chosen) = row(ui, item, labels) {
                        action = Some(chosen);
                    }
                }
                if list.more {
                    ui.add_space(6.0);
                    ui.label(caption("More are saved than are listed."));
                }
            });
        action
    }
}

/// One saved message: its conversation and reminder, its author, and the
/// first lines of its text. Done appears while the pointer is on the row.
fn row(ui: &mut Ui, item: &LaterItem, labels: &Labels<'_>) -> Option<LaterAction> {
    const PAD: f32 = 8.0;
    const DONE: f32 = 26.0;
    let width = ui.available_width();
    let inner = (width - 2.0 * PAD).max(40.0);
    let target = Target {
        channel: item.channel.clone(),
        message: item.message.clone(),
        fetch: false,
        activity: None,
    };
    let (status, tone) = status(item);
    let status = ui
        .painter()
        .layout_no_wrap(status, FontId::proportional(11.5), tone);
    let location = theme::single_line(
        ui,
        &crate::finder::location(labels.channels, labels.dms, &item.channel, None),
        FontId::proportional(12.0),
        MUTED,
        (inner - status.size().x - 8.0).max(30.0),
    );
    let author = item.entry.as_ref().map_or_else(
        || "Not held".to_owned(),
        |entry| {
            let people = crate::people::People::get(ui.ctx());
            people
                .glances
                .get(&entry.author)
                .and_then(|glance| glance.name.clone())
                .or_else(|| labels.names.get(&entry.author).cloned())
                .unwrap_or_else(|| theme::short(&entry.author).to_owned())
        },
    );
    let author = theme::single_line(
        ui,
        &literal(&author, false),
        FontId::new(14.0, theme::bold_family()),
        TEXT,
        inner - DONE,
    );
    let preview = {
        let text = item.entry.as_ref().map_or_else(
            || "The channel was left, or retention removed the message.".to_owned(),
            |entry| literal(&entry.text, false).replace('\n', " "),
        );
        let mut job = egui::text::LayoutJob::single_section(
            text,
            egui::TextFormat {
                font_id: FontId::proportional(13.0),
                color: theme::TEXT.gamma_multiply(0.8),
                ..Default::default()
            },
        );
        job.wrap.max_width = inner;
        job.wrap.max_rows = 2;
        ui.painter().layout_job(job)
    };
    let height = 2.0 * PAD + location.size().y + 3.0 + author.size().y + 2.0 + preview.size().y;
    let (_, rect) = ui.allocate_space(vec2(width, height));
    let id = Id::unique(("later", item.message.as_str()));
    let done_rect = Rect::from_min_size(
        pos2(
            rect.right() - PAD - DONE,
            rect.top() + PAD + location.size().y,
        ),
        vec2(DONE, author.size().y + 4.0),
    );
    // Done is a target of its own, outside the row's.
    let opens = ui.interact(rect, id, Sense::click());
    let hovered = ui.rect_contains_pointer(rect);
    opens.widget_info(|| WidgetInfo::labeled(Role::Button, true, &item.message));
    if hovered || opens.has_focus() {
        ui.painter().rect_filled(rect, 6.0, HOVER);
    } else if item.due {
        ui.painter()
            .rect_filled(rect, 6.0, WARNING.gamma_multiply(0.06));
    }
    let mut at = rect.min + vec2(PAD, PAD);
    ui.painter().galley(at, location.clone(), MUTED);
    ui.painter().galley(
        pos2(rect.right() - PAD - status.size().x, at.y + 1.0),
        status,
        tone,
    );
    at.y += location.size().y + 3.0;
    ui.painter().galley(at, author.clone(), TEXT);
    at.y += author.size().y + 2.0;
    ui.painter().galley(at, preview, TEXT);
    let done = Icon::Check.control(
        ui,
        done_rect,
        Control {
            id: id.with("done"),
            label: "Done: take off the list",
            visible: hovered,
            selected: false,
        },
    );
    if done.clicked() {
        return Some(LaterAction::Done(target));
    }
    opens
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
        .then_some(LaterAction::Open(target))
}

/// What a row says of its reminder, and in which colour.
fn status(item: &LaterItem) -> (String, Color32) {
    match item.remind_ms {
        Some(_) if item.due => ("Reminder due".to_owned(), WARNING),
        Some(at) => (format!("Remind {}", local_time(at)), accent()),
        None => (format!("Saved {}", local_time(item.saved_ms)), MUTED),
    }
}

/// A time by the local clock, as a reminder is chosen.
pub(crate) fn local_time(ms: u64) -> String {
    theme::timestamp(ms).map_or_else(
        || format!("{ms} ms"),
        |at| {
            at.to_zoned_datetime(jiff::tz::TimeZone::system())
                .strftime("%b %d, %H:%M")
                .to_string()
        },
    )
}

#[cfg(test)]
mod tests {
    use egui::{Event, Modifiers, PointerButton, Pos2, RawInput};

    use super::*;

    fn item(message: &str) -> LaterItem {
        LaterItem {
            channel: "ch:a".into(),
            message: message.into(),
            saved_ms: 1,
            remind_ms: None,
            due: false,
            entry: None,
        }
    }

    /// Draws the list in a pane of the left pane's width and returns what
    /// was chosen.
    fn frame(ctx: &Context, later: &Later, events: Vec<Event>) -> Option<LaterAction> {
        let names = HashMap::new();
        let labels = Labels {
            channels: &[],
            dms: &names,
            names: &names,
        };
        let mut action = None;
        let mut output = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(237.0, 600.0))),
                events,
                ..Default::default()
            },
            |ui| action = later.show(ui, &labels),
        );
        output.textures_delta.clear();
        action
    }

    fn click(ctx: &Context, later: &Later, at: Pos2) -> Option<LaterAction> {
        let press = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(ctx, later, vec![Event::PointerMoved(at)]);
        frame(ctx, later, vec![press(true)]).or(frame(ctx, later, vec![press(false)]))
    }

    #[test]
    fn a_row_opens_its_message_and_done_takes_it_off_the_list() {
        let ctx = Context::default();
        crate::theme::install(&ctx);
        let mut later = Later::default();
        let changed = later.receive(
            &ctx,
            Ok(LaterList {
                items: vec![item("msg:one"), item("msg:two")],
                more: false,
            }),
        );
        assert_eq!(changed.len(), 2);
        frame(&ctx, &later, Vec::new());
        let row = ctx
            .read_response(Id::unique(("later", "msg:two")))
            .unwrap()
            .rect;
        assert!(matches!(
            click(&ctx, &later, row.left_center() + vec2(20.0, 0.0)),
            Some(LaterAction::Open(target)) if target.message == "msg:two"
        ));
        let done = ctx
            .read_response(Id::unique(("later", "msg:two")).with("done"))
            .unwrap()
            .rect
            .center();
        assert!(matches!(
            click(&ctx, &later, done),
            Some(LaterAction::Done(target)) if target.message == "msg:two"
        ));
    }
}
