use egui::{
    Align, Color32, Id, Key, Layout, Modifiers, Role, Sense, TextEdit, Ui, WidgetInfo,
    text::{CCursor, CCursorRange},
    vec2,
};

use crate::app::Draft;
use crate::icons::{Control, FormatIcon, Icon};
use crate::theme::{BACKGROUND, BORDER, ERROR, MUTED, SURFACE, TEXT, caption, literal};

/// Horizontal margin of the main composer's outer panel.
pub(crate) const PANE_INSET: i8 = 19;

pub(crate) enum Action {
    PickImage,
    Send,
}

pub(crate) fn has_thread_focus(ctx: &egui::Context) -> bool {
    let key = Id::unique("send-thread-reply").with("input-focus");
    ctx.data(|data| data.get_temp::<Id>(key))
        .is_some_and(|id| ctx.memory(|memory| memory.has_focus(id)))
}

use crate::mention::People;
use crate::slash::{self, Slash};

/// A row of the suggestion list.
enum Offer<'a> {
    /// A member to address: identity and display name.
    Member(&'a (String, String)),
    /// A slash command to run.
    Command(&'static Slash),
}

impl Offer<'_> {
    /// The row's accessible name: the member's name, or `/` and the
    /// command's.
    fn label(&self) -> String {
        match self {
            Self::Member((_, name)) => name.clone(),
            Self::Command(slash) => format!("/{}", slash.name),
        }
    }

    /// The text the row writes in place of the typed part.
    fn typed(&self) -> String {
        match self {
            Self::Member((_, name)) => format!("@{name} "),
            Self::Command(slash) => slash.typed(),
        }
    }

    /// Whether `typed` already names this row's command in full. Enter
    /// then sends the draft, which runs the command.
    fn is_typed(&self, typed: &str) -> bool {
        match self {
            Self::Member(_) => false,
            Self::Command(slash) => typed[1..].eq_ignore_ascii_case(slash.name),
        }
    }

    /// Width of the list that shows rows of this kind.
    fn width(&self) -> f32 {
        match self {
            Self::Member(_) => 240.0,
            Self::Command(_) => 400.0,
        }
    }
}

/// A name being typed: the `@` or `/` and what follows it up to the
/// cursor.
struct Completion<'a> {
    /// Bytes of the `@` or `/` and the typed part of the name.
    typed: std::ops::Range<usize>,
    /// Characters before the `@` or `/`.
    before: usize,
    /// The members or commands the typed part fits, best first.
    matches: Vec<Offer<'a>>,
}

/// What the suggestion list remembers between frames: the typed part it
/// was shown for, the row chosen with the arrow keys, and whether Escape
/// closed it for that typed part.
#[derive(Clone, Default)]
struct Suggesting {
    typed: String,
    chosen: usize,
    closed: bool,
}

const SUGGESTIONS: usize = 6;

/// Height of a row of the suggestion list.
const ROW: f32 = 30.0;

/// The name being typed at the cursor of the input `id`, with the members
/// or commands it fits. A command's `/` starts the text, and the cursor
/// ends its name. A member's `@` starts a word, and the typed part has no
/// white space.
fn completion<'a>(ui: &Ui, id: Id, text: &str, people: &'a People) -> Option<Completion<'a>> {
    let range = TextEdit::load_state(ui.ctx(), id)?.cursor.char_range()?;
    if range.primary != range.secondary {
        return None;
    }
    let cursor = text
        .char_indices()
        .nth(range.primary.index.0)
        .map_or(text.len(), |(offset, _)| offset);
    let head = &text[..cursor];
    if text[cursor..]
        .chars()
        .next()
        .is_none_or(char::is_whitespace)
    {
        let commands = slash::matching(head);
        if !commands.is_empty() {
            return Some(Completion {
                typed: 0..cursor,
                before: 0,
                matches: commands.into_iter().map(Offer::Command).collect(),
            });
        }
    }
    let at = head.rfind('@')?;
    let query = &head[at + 1..];
    if query.chars().any(char::is_whitespace)
        || head[..at]
            .chars()
            .next_back()
            .is_some_and(char::is_alphanumeric)
    {
        return None;
    }
    let lower = query.to_lowercase();
    let mut matches: Vec<_> = people
        .iter()
        .filter(|(_, name)| name.to_lowercase().contains(&lower))
        .collect();
    // Names that start with the typed part come first.
    matches.sort_by_key(|(_, name)| (!name.to_lowercase().starts_with(&lower), name.clone()));
    matches.truncate(SUGGESTIONS);
    (!matches.is_empty()).then(|| Completion {
        typed: at..cursor,
        before: head[..at].chars().count(),
        matches: matches.into_iter().map(Offer::Member).collect(),
    })
}

/// Replaces the typed part with `insert`, and puts the cursor after it.
fn complete(
    ui: &Ui,
    id: Id,
    text: &mut String,
    typed: std::ops::Range<usize>,
    before: usize,
    insert: &str,
) {
    let cursor = CCursor::new(before + insert.chars().count());
    text.replace_range(typed, insert);
    let mut state = TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
    state.cursor.set_char_range(Some(CCursorRange::one(cursor)));
    TextEdit::store_state(ui.ctx(), id, state);
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn show(
    ui: &mut egui::Ui,
    draft: &mut Draft,
    people: &People,
    enabled: bool,
    can_write: bool,
    hint: &str,
    reason: &str,
    focus: bool,
    id: Id,
) -> Option<Action> {
    if let Some(error) = &draft.error {
        ui.label(egui::RichText::new(literal(error, true)).color(ERROR));
    } else if let Some(saved) = draft.saved_at {
        let duration = std::time::Duration::from_secs(3);
        if let Some(remaining) = duration
            .checked_sub(saved.elapsed())
            .filter(|at| !at.is_zero())
        {
            ui.label(caption("Saved on this daemon"));
            ui.ctx().request_repaint_after(remaining);
        } else {
            draft.saved_at = None;
        }
    }
    if !can_write && draft.text.is_empty() && draft.image.is_none() && !draft.loading_image {
        ui.label(caption(reason));
        return None;
    }
    let shown = egui::Frame::new()
        .fill(SURFACE)
        .corner_radius(8)
        .stroke(egui::Stroke::new(1.0_f32, BORDER))
        .inner_margin(egui::Margin::symmetric(10, 7))
        // The rows of icons start left of the text (`ICON_INSET`), and the
        // box is drawn around them. The margin keeps its left edge where
        // the space given to the composer begins.
        .outer_margin(egui::Margin {
            left: ICON_INSET as i8 + 1,
            ..egui::Margin::ZERO
        })
        .show(ui, |ui| {
            let input_id = ui.make_persistent_id(id.with("message-composer"));
            ui.ctx()
                .data_mut(|data| data.insert_temp(id.with("input-focus"), input_id));
            let formatting = toolbar(ui, id, enabled);
            if let Some(edit) = formatting {
                apply(ui, input_id, &mut draft.text, edit);
                draft.error = None;
            }
            // A name being typed after `@` or `/` takes the arrow keys, Tab,
            // Enter, and Escape before the input and the send key see them.
            let memory = id.with("mention");
            let mut moved = false;
            let mut suggesting: Suggesting =
                ui.data(|data| data.get_temp(memory)).unwrap_or_default();
            let focused = ui.memory(|m| m.has_focus(input_id));
            if enabled
                && focused
                && let Some(found) = completion(ui, input_id, &draft.text, people)
            {
                let typed = &draft.text[found.typed.clone()];
                if suggesting.typed != typed {
                    suggesting = Suggesting {
                        typed: typed.to_owned(),
                        ..Suggesting::default()
                    };
                }
                if !suggesting.closed {
                    let pressed =
                        |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
                    let count = found.matches.len();
                    if pressed(Key::ArrowDown) {
                        suggesting.chosen = (suggesting.chosen + 1) % count;
                        moved = true;
                    }
                    if pressed(Key::ArrowUp) {
                        suggesting.chosen = (suggesting.chosen + count - 1) % count;
                        moved = true;
                    }
                    suggesting.chosen = suggesting.chosen.min(count - 1);
                    let offer = &found.matches[suggesting.chosen];
                    let sends = offer.is_typed(typed);
                    if pressed(Key::Escape) {
                        suggesting.closed = true;
                    } else if pressed(Key::Tab) || (!sends && pressed(Key::Enter)) {
                        let insert = offer.typed();
                        complete(
                            ui,
                            input_id,
                            &mut draft.text,
                            found.typed,
                            found.before,
                            &insert,
                        );
                        suggesting = Suggesting::default();
                    }
                }
            }
            let command_sends = crate::preferences::Preferences::get(ui.ctx()).send
                == crate::preferences::SendKey::CommandEnter;
            let enter = enabled
                && ui.memory(|m| m.has_focus(input_id))
                && ui.input_mut(|i| {
                    let mut send = false;
                    i.events.retain(|event| {
                        let submit = matches!(event, egui::Event::Key {
                                key: Key::Enter, pressed: true, modifiers, ..
                            } if (!command_sends && modifiers.matches_exact(Modifiers::NONE))
                                || modifiers.matches_exact(Modifiers::COMMAND));
                        send |= submit;
                        !submit
                    });
                    send
                });
            let response = egui::ScrollArea::vertical()
                .id_salt("composer-scroll")
                .max_height(144.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.add_enabled(
                        enabled,
                        TextEdit::multiline(&mut draft.text)
                            .id(input_id)
                            .desired_width(f32::INFINITY)
                            .desired_rows(1)
                            .return_key(egui::KeyboardShortcut::new(
                                if command_sends {
                                    Modifiers::NONE
                                } else {
                                    Modifiers::SHIFT
                                },
                                Key::Enter,
                            ))
                            .hint_text(if can_write { hint } else { reason })
                            .frame(egui::Frame::NONE),
                    )
                })
                .inner;
            if enabled && (std::mem::take(&mut draft.focus) || focus || formatting.is_some()) {
                response.request_focus();
            }
            if response.changed() {
                draft.error = None;
                draft.saved_at = None;
            }
            // The list is drawn for the text as it is after this frame's
            // typing.
            let listed = (enabled && response.has_focus())
                .then(|| completion(ui, input_id, &draft.text, people))
                .flatten()
                .filter(|found| {
                    !(suggesting.closed && suggesting.typed == draft.text[found.typed.clone()])
                });
            if let Some(found) = listed {
                // While the list shows, Tab and Escape belong to it: the
                // input keeps the focus, and the keys reach this function
                // in the next frame. Set after the input, which sets its
                // own filter each frame.
                ui.memory_mut(|memory| {
                    memory.set_focus_lock_filter(
                        input_id,
                        egui::EventFilter {
                            tab: true,
                            horizontal_arrows: true,
                            vertical_arrows: true,
                            escape: true,
                        },
                    );
                });
                let chosen = if suggesting.typed == draft.text[found.typed.clone()] {
                    suggesting.chosen.min(found.matches.len() - 1)
                } else {
                    0
                };
                let picked = egui::Area::new(id.with("mention-list"))
                    .order(egui::Order::Foreground)
                    .pivot(egui::Align2::LEFT_BOTTOM)
                    .fixed_pos(response.rect.left_top() - vec2(0.0, 44.0))
                    .show(ui.ctx(), |ui| {
                        egui::Frame::popup(ui.style())
                            .corner_radius(8)
                            .inner_margin(4)
                            .show(ui, |ui| {
                                let width = found.matches[0].width();
                                ui.set_width(width);
                                // The commands are more than the rows shown.
                                egui::ScrollArea::vertical()
                                    .id_salt("suggestions")
                                    .max_height(SUGGESTIONS as f32 * ROW)
                                    .show(ui, |ui| {
                                        ui.spacing_mut().item_spacing.y = 0.0;
                                        let mut picked = None;
                                        for (index, offer) in found.matches.iter().enumerate() {
                                            let row = suggestion(ui, offer, width, index == chosen);
                                            if moved && index == chosen {
                                                row.scroll_to_me(None);
                                            }
                                            if row.clicked() {
                                                picked = Some(offer.typed());
                                            }
                                        }
                                        picked
                                    })
                                    .inner
                            })
                            .inner
                    })
                    .inner;
                if let Some(insert) = picked {
                    complete(
                        ui,
                        input_id,
                        &mut draft.text,
                        found.typed,
                        found.before,
                        &insert,
                    );
                    suggesting = Suggesting::default();
                    response.request_focus();
                }
            }
            ui.data_mut(|data| data.insert_temp(memory, suggesting));
            if let Some(staged) = &mut draft.image {
                let name = literal(&staged.image.name, false);
                let preview = staged
                    .preview(ui.ctx())
                    .map(|texture| (texture.id(), texture.resolution_vec2()));
                ui.add_space(4.0);
                let remove = egui::Frame::new()
                    .fill(BACKGROUND)
                    .corner_radius(8)
                    .stroke(egui::Stroke::new(1.0_f32, BORDER))
                    .inner_margin(egui::Margin {
                        left: 3,
                        right: 10,
                        top: 2,
                        bottom: 2,
                    })
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            let remove = ui
                                .add_enabled_ui(enabled && !draft.loading_image, |ui| {
                                    Icon::Close.button(
                                        ui,
                                        id.with("remove-image"),
                                        "Remove attachment",
                                        true,
                                        false,
                                    )
                                })
                                .inner
                                .clicked();
                            let mut shown = Vec::new();
                            if let Some((texture, size)) = preview {
                                // The thumbnail is as tall as the row's icons.
                                let thumbnail = size * (20.0 / size.y).min(36.0 / size.x);
                                ui.add_space(2.0);
                                shown.push(
                                    ui.add(
                                        egui::Image::new((texture, thumbnail))
                                            .corner_radius(3)
                                            .sense(Sense::hover()),
                                    ),
                                );
                                ui.add_space(4.0);
                            }
                            shown.push(ui.add(egui::Label::new(caption(&name)).truncate()));
                            for response in shown {
                                response.on_hover_ui(|ui| {
                                    if let Some((texture, size)) = preview {
                                        ui.add(egui::Image::new((texture, size)).corner_radius(4));
                                    }
                                    ui.label(caption(&name));
                                });
                            }
                            remove
                        })
                        .inner
                    })
                    .inner;
                ui.add_space(4.0);
                if remove {
                    draft.image = None;
                    draft.error = None;
                    response.request_focus();
                }
            }
            if draft.loading_image {
                ui.label(caption("Loading image…"));
            }
            let valid =
                !draft.loading_image && (draft.image.is_some() || !draft.text.trim().is_empty());
            ui.horizontal(|ui| {
                // The attach icon sits a point deeper in its wider cell.
                ui.add_space(-ICON_INSET - 1.0);
                let pick = ui
                    .add_enabled_ui(
                        enabled && !draft.loading_image && cfg!(feature = "native"),
                        |ui| {
                            Icon::Picture.button(
                                ui,
                                id.with("attach"),
                                "Attach an image",
                                true,
                                false,
                            )
                        },
                    )
                    .inner
                    .clicked();
                let hovered = response.hovered() || response.has_focus();
                let hint = if can_write {
                    "Shift + Enter for a new line"
                } else {
                    reason
                };
                if hovered || !can_write {
                    ui.label(caption(hint));
                } else {
                    ui.allocate_space(egui::vec2(0.0, 17.0));
                }
                let send = ui
                    .with_layout(Layout::right_to_left(Align::Center), |ui| {
                        send(ui, id, enabled && valid) || (enter && valid)
                    })
                    .inner;
                if pick {
                    Some(Action::PickImage)
                } else {
                    send.then_some(Action::Send)
                }
            })
            .inner
        });
    let pass = ui.ctx().cumulative_pass_nr();
    ui.ctx().data_mut(|data| {
        data.insert_temp(id.with("drop-area"), (pass, shown.response.rect));
    });
    shown.inner
}

/// Draws a row of the suggestion list.
fn suggestion(ui: &mut Ui, offer: &Offer<'_>, width: f32, chosen: bool) -> egui::Response {
    let (rect, row) = ui.allocate_exact_size(vec2(width, ROW), Sense::click());
    row.widget_info(|| WidgetInfo::selected(Role::Button, true, chosen, offer.label()));
    if chosen || row.hovered() {
        ui.painter()
            .rect_filled(rect, 6.0, crate::theme::selected_fill());
    }
    let middle = rect.center().y;
    let text = |x: f32, text: &str, size: f32, color: Color32| {
        ui.painter().text(
            egui::pos2(x, middle),
            egui::Align2::LEFT_CENTER,
            text,
            egui::FontId::proportional(size),
            color,
        )
    };
    match offer {
        Offer::Member((identity, name)) => {
            let face =
                egui::Rect::from_min_size(rect.left_top() + vec2(5.0, 4.0), vec2(22.0, 22.0));
            crate::people::avatar(ui, face, identity, Some(name));
            text(face.right() + 8.0, name, 14.0, TEXT);
        }
        Offer::Command(slash) => {
            // The glyph takes the place a member's avatar has.
            slash.icon.paint(
                ui.painter(),
                egui::pos2(rect.left() + 16.0, middle),
                17.0,
                MUTED,
            );
            let name = text(rect.left() + 35.0, &offer.label(), 14.0, TEXT);
            let title_right = slash.argument.map_or(name.right(), |argument| {
                text(name.right() + 6.0, argument, 14.0, MUTED).right()
            });
            let summary_left = (rect.left() + 130.0).max(title_right + 10.0);
            let summary = crate::theme::single_line(
                ui,
                slash.summary,
                egui::FontId::proportional(13.0),
                MUTED,
                rect.right() - summary_left - 10.0,
            );
            let position = egui::pos2(summary_left, middle - summary.size().y / 2.0);
            ui.painter().galley(position, summary, MUTED);
        }
    }
    row
}

/// Where the composer `id` was drawn in the current pass, if it was.
pub(crate) fn drop_area(ctx: &egui::Context, id: Id) -> Option<egui::Rect> {
    let pass = ctx.cumulative_pass_nr();
    ctx.data(|data| data.get_temp::<(u64, egui::Rect)>(id.with("drop-area")))
        .filter(|(drawn, _)| *drawn == pass)
        .map(|(_, rect)| rect)
}

#[derive(Clone, Copy)]
struct Format {
    icon: FormatIcon,
    name: &'static str,
    before: &'static str,
    after: &'static str,
}

const FORMATS: [Format; 11] = [
    Format {
        icon: FormatIcon::Bold,
        name: "Bold",
        before: "**",
        after: "**",
    },
    Format {
        icon: FormatIcon::Italic,
        name: "Italic",
        before: "*",
        after: "*",
    },
    Format {
        icon: FormatIcon::Underline,
        name: "Underline",
        before: "++",
        after: "++",
    },
    Format {
        icon: FormatIcon::Strike,
        name: "Strikethrough",
        before: "~~",
        after: "~~",
    },
    Format {
        icon: FormatIcon::Heading,
        name: "Heading",
        before: "## ",
        after: "",
    },
    Format {
        icon: FormatIcon::Link,
        name: "Link",
        before: "[",
        after: "](https://)",
    },
    Format {
        icon: FormatIcon::Ordered,
        name: "Numbered list",
        before: "1. ",
        after: "",
    },
    Format {
        icon: FormatIcon::Bulleted,
        name: "Bulleted list",
        before: "- ",
        after: "",
    },
    Format {
        icon: FormatIcon::Quote,
        name: "Quote",
        before: "> ",
        after: "",
    },
    Format {
        icon: FormatIcon::Code,
        name: "Inline code",
        before: "`",
        after: "`",
    },
    Format {
        icon: FormatIcon::CodeBlock,
        name: "Code block",
        before: "```\n",
        after: "\n```",
    },
];

/// Space between the left edge of an icon's cell and its glyph. The rows of
/// icons start that far left of the text, so that glyphs and text share an
/// edge.
const ICON_INSET: f32 = 7.0;

fn toolbar(ui: &mut Ui, id: Id, enabled: bool) -> Option<Format> {
    ui.add_enabled_ui(enabled, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            let mut edit = None;
            for format in FORMATS {
                // A wrapping row takes no negative space, so each cell moves.
                let (_, rect) = ui.allocate_space(vec2(25.0, 24.0));
                let rect = rect.translate(vec2(-ICON_INSET, 0.0));
                if Icon::Formatting(format.icon)
                    .control(
                        ui,
                        rect,
                        Control {
                            id: id.with(("format", format.name)),
                            label: format.name,
                            visible: true,
                            selected: false,
                        },
                    )
                    .clicked()
                {
                    edit = Some(format);
                }
            }
            edit
        })
        .inner
    })
    .inner
}

fn apply(ui: &Ui, id: Id, text: &mut String, format: Format) {
    let mut state = TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
    let len = text.chars().count();
    let end = CCursor::new(len);
    let [from, to] = state
        .cursor
        .char_range()
        .map_or([end; 2], |range| range.sorted_cursors());
    let (from, to) = (from.index.0.min(len), to.index.0.min(len));
    let byte = |index| {
        text.char_indices()
            .nth(index)
            .map_or(text.len(), |(offset, _)| offset)
    };
    let (start, finish) = (byte(from), byte(to));
    let selection = &text[start..finish];
    let (replacement, anchor, cursor) = if format.after.is_empty() {
        let prefix = if start > 0 && !text[..start].ends_with('\n') {
            "\n"
        } else {
            ""
        };
        let replacement = selection
            .split('\n')
            .map(|line| format!("{}{line}", format.before))
            .collect::<Vec<_>>()
            .join("\n");
        let replacement = format!("{prefix}{replacement}");
        let cursor = from + replacement.chars().count();
        (replacement, cursor, cursor)
    } else {
        let needs_line = format.name == "Code block" && start > 0 && !text[..start].ends_with('\n');
        let prefix = if needs_line { "\n" } else { "" };
        let replacement = format!("{prefix}{}{selection}{}", format.before, format.after);
        let anchor = from + prefix.len() + format.before.chars().count();
        let cursor = anchor + to - from;
        if format.name == "Link" && !selection.is_empty() {
            let url = cursor + 2;
            (replacement, url, url + "https://".len())
        } else {
            (replacement, anchor, cursor)
        }
    };
    text.replace_range(start..finish, &replacement);
    state.cursor.set_char_range(Some(CCursorRange::two(
        CCursor::new(anchor),
        CCursor::new(cursor),
    )));
    TextEdit::store_state(ui.ctx(), id, state);
}

fn send(ui: &mut Ui, id: Id, enabled: bool) -> bool {
    ui.add_enabled_ui(enabled, |ui| {
        let (_, rect) = ui.allocate_space(vec2(42.0, 27.0));
        let response = ui.interact(rect, id, Sense::click());
        response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, "Send message"));
        let green = Color32::from_rgb(22, 106, 72);
        let fill = if !enabled {
            SURFACE
        } else if response.hovered() || response.has_focus() {
            green.gamma_multiply(1.24)
        } else {
            green
        };
        ui.painter().rect_filled(rect, 6.0, fill);
        Icon::Send.paint(
            ui.painter(),
            rect.center(),
            19.0,
            if enabled { TEXT } else { MUTED },
        );
        response.on_hover_text("Send message").clicked()
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;

    fn people() -> Vec<(String, String)> {
        [("id:a", "Ann"), ("id:b", "Ann Lee"), ("id:c", "Bo")]
            .map(|(identity, name)| (identity.to_owned(), name.to_owned()))
            .into()
    }

    #[test]
    fn a_name_typed_at_the_cursor_is_completed() {
        let people = people();
        let ctx = egui::Context::default();
        let id = Id::unique("input");
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let at = |text: &str, cursor: usize| {
                let mut state = TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
                state
                    .cursor
                    .set_char_range(Some(CCursorRange::one(CCursor::new(cursor))));
                TextEdit::store_state(ui.ctx(), id, state);
                completion(ui, id, text, &people)
                    .map(|found| found.matches.iter().map(Offer::label).collect::<Vec<_>>())
            };
            assert_eq!(
                at("Hi @an", 6),
                Some(vec!["Ann".to_owned(), "Ann Lee".to_owned()])
            );
            assert_eq!(at("Hi @", 4).map(|names| names.len()), Some(3));
            assert_eq!(at("Hi @le", 6), Some(vec!["Ann Lee".to_owned()]));
            // Not at the name, a name nobody has, and an address inside a
            // word.
            assert_eq!(at("Hi @an", 2), None);
            assert_eq!(at("Hi @zz", 6), None);
            assert_eq!(at("a@an", 4), None);
            assert_eq!(at("Hi @an then", 11), None);

            let mut text = "Hi @an, there".to_owned();
            at(&text, 6);
            let found = completion(ui, id, &text, &people).unwrap();
            let insert = found.matches[1].typed();
            complete(ui, id, &mut text, found.typed, found.before, &insert);
            assert_eq!(text, "Hi @Ann Lee , there");
            let cursor = TextEdit::load_state(ui.ctx(), id)
                .and_then(|state| state.cursor.char_range())
                .unwrap();
            assert_eq!(cursor.primary.index.0, "Hi @Ann Lee ".chars().count());

            // A command is listed while the cursor ends the draft's first
            // word, and is written with the space its argument follows.
            assert_eq!(at("/jo", 3), Some(vec!["/join".to_owned()]));
            assert_eq!(at("/jo", 2), None);
            assert_eq!(at("/jo in", 3), Some(vec!["/join".to_owned()]));
            assert_eq!(at("say /jo", 7), None);
            let mut text = "/jo".to_owned();
            at(&text, 3);
            let found = completion(ui, id, &text, &people).unwrap();
            assert!(!found.matches[0].is_typed(&text));
            assert!(found.matches[0].is_typed("/JOIN"));
            let insert = found.matches[0].typed();
            complete(ui, id, &mut text, found.typed, found.before, &insert);
            assert_eq!(text, "/join ");
        });
        output.textures_delta.clear();
    }
}
