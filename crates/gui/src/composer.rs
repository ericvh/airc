use egui::{
    Align, Color32, Id, Key, Layout, Modifiers, Role, Sense, TextEdit, Ui, WidgetInfo,
    text::{CCursor, CCursorRange},
    vec2,
};

use crate::app::Draft;
use crate::icons::{FormatIcon, Icon};
use crate::theme::{BACKGROUND, BORDER, ERROR, MUTED, SURFACE, TEXT, caption, literal};
use crate::typography::Typography;
use crate::widgets::compose::{
    ICON_INSET, attach_button, formatting_toolbar, send_button, task_button,
};

/// Horizontal margin of the main composer's outer panel.
pub(crate) const PANE_INSET: i8 = 19;

pub(crate) enum Action {
    PickFile,
    NewTask,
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

    /// Preferred list width in multiples of the message font size.
    fn width(&self, size: f32) -> f32 {
        match self {
            Self::Member(_) => 20.0 * size,
            Self::Command(_) => 35.0 * size,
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

/// The pointer and arrow keys share one selection for the current prefix.
#[derive(Clone, Default)]
struct Suggesting {
    typed: String,
    chosen: usize,
    /// Ignore a stationary pointer while the keyboard scrolls the list under it.
    keyboard_at: Option<egui::Pos2>,
    closed: bool,
}

impl Suggesting {
    fn update_prefix(&mut self, typed: &str) -> bool {
        if self.typed == typed {
            return false;
        }
        *self = Self {
            typed: typed.to_owned(),
            ..Self::default()
        };
        true
    }

    /// Resolve hover before painting any row, so only one gets the highlight.
    fn select(&mut self, ui: &Ui, rows: &[egui::Response], keyboard: bool) {
        let (pointer, scrolling) = ui.input(|i| (i.pointer.hover_pos(), i.is_scrolling()));
        if keyboard {
            self.keyboard_at = pointer;
        } else if pointer != self.keyboard_at || scrolling {
            self.keyboard_at = None;
            if let Some(index) = rows.iter().position(egui::Response::hovered) {
                self.chosen = index;
            }
        }
    }
}

const SUGGESTIONS: usize = 10;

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
    // Fold each name once. Sorting compares borrowed original names and
    // keeps the roster order for participants with identical names.
    let mut matches: Vec<_> = people
        .iter()
        .filter_map(|member| {
            let offset = member.1.to_lowercase().find(&lower)?;
            Some((offset != 0, member))
        })
        .collect();
    matches.sort_by_key(|&(partial, member)| (partial, &member.1));
    matches.truncate(SUGGESTIONS);
    (!matches.is_empty()).then(|| Completion {
        typed: at..cursor,
        before: head[..at].chars().count(),
        matches: matches
            .into_iter()
            .map(|(_, member)| Offer::Member(member))
            .collect(),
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

/// Whether a composer accepts input, and what it says when it does not.
#[derive(Clone, Copy)]
pub(crate) struct Writing<'a> {
    /// Whether the reader may write in the conversation.
    pub can_write: bool,
    /// Whether a write is in progress: the input stays visible but disabled.
    pub pending: bool,
    /// Whether the composer offers channel-wide task requests.
    pub channel_tasks: bool,
    /// The input's placeholder while writing is allowed.
    pub hint: &'a str,
    /// Why writing is not allowed.
    pub reason: &'a str,
}

pub(crate) fn show(
    ui: &mut egui::Ui,
    draft: &mut Draft,
    people: &People,
    writing: Writing<'_>,
    focus: bool,
    id: Id,
) -> Option<Action> {
    let Writing {
        can_write,
        pending,
        channel_tasks,
        hint,
        reason,
    } = writing;
    let enabled = can_write && !pending;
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
            let popup_bottom = ui.cursor().top() - 14.0;
            let formatting = formatting_toolbar(ui, id, enabled);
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
                suggesting.update_prefix(typed);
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
            let enter = airc_conversation::submit(ui, input_id, enabled, command_sends);
            let response = egui::ScrollArea::vertical()
                .id_salt("composer-scroll")
                .max_height(144.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    let typography = Typography::get(ui.ctx());
                    let body = typography.body(TEXT);
                    // TextEdit adds this spacing to the font's own row height.
                    let height = ui.fonts_mut(|fonts| fonts.row_height(&body.font_id));
                    ui.spacing_mut().extra_text_line_spacing = typography.leading() - height;
                    let hint = egui::RichText::new(if can_write { hint } else { reason })
                        .font(body.font_id.clone())
                        .line_height(body.line_height);
                    ui.add_enabled(
                        enabled,
                        TextEdit::multiline(&mut draft.text)
                            .id(input_id)
                            .font(body.font_id)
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
                            .hint_text(hint)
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
                let filtered = suggesting.update_prefix(&draft.text[found.typed.clone()]);
                let anchor = egui::pos2(response.rect.left(), popup_bottom);
                let picked = found.popup(ui, id, anchor, &mut suggesting, filtered, moved);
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
                let name = literal(&staged.file.name, false);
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
                ui.label(caption("Loading attachment…"));
            }
            let valid =
                !draft.loading_image && (draft.image.is_some() || !draft.text.trim().is_empty());
            ui.horizontal(|ui| {
                let pick = attach_button(
                    ui,
                    id,
                    enabled && !draft.loading_image && cfg!(feature = "native"),
                )
                .clicked();
                let hovered = response.hovered() || response.has_focus();
                let hint = if can_write {
                    "Shift + Enter for a new line"
                } else {
                    reason
                };
                // Reserve the buttons first so the hint yields on narrow panes.
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let send = send_button(ui, id, enabled && valid).clicked() || (enter && valid);
                    let task = channel_tasks
                        && task_button(
                            ui,
                            id,
                            enabled && !draft.loading_image && draft.image.is_none(),
                        )
                        .clicked();
                    if hovered || !can_write {
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            ui.add(egui::Label::new(caption(hint)).truncate());
                        });
                    }
                    if pick {
                        Some(Action::PickFile)
                    } else if task {
                        Some(Action::NewTask)
                    } else {
                        send.then_some(Action::Send)
                    }
                })
                .inner
            })
            .inner
        });
    let pass = ui.ctx().cumulative_pass_nr();
    ui.ctx().data_mut(|data| {
        data.insert_temp(id.with("drop-area"), (pass, shown.response.rect));
    });
    shown.inner
}

impl Completion<'_> {
    /// Fit whole rows above the formatting toolbar and keep the list on screen.
    fn popup(
        &self,
        ui: &Ui,
        id: Id,
        anchor: egui::Pos2,
        suggesting: &mut Suggesting,
        filtered: bool,
        moved: bool,
    ) -> Option<String> {
        let typography = Typography::get(ui.ctx());
        let row_height = (typography.leading() + 14.0).max(34.0);
        let frame = egui::Frame::popup(ui.style())
            .corner_radius(8)
            .inner_margin(5);
        let margin = frame.total_margin().sum();
        let screen = ui.ctx().content_rect().shrink(8.0);
        let width = self.matches[0]
            .width(typography.size)
            .min(screen.width() - margin.x)
            .max(1.0);
        let room = (anchor.y - screen.top() - margin.y) / row_height;
        let rows = self
            .matches
            .len()
            .min(SUGGESTIONS)
            .min((room.floor() as usize).max(1));
        let height = rows as f32 * row_height;
        let size = vec2(width, height) + margin;
        let left = anchor.x.min(screen.right() - size.x).max(screen.left());
        egui::Area::new(id.with("mention-list"))
            .order(egui::Order::Foreground)
            .fixed_pos(egui::pos2(left, (anchor.y - size.y).max(screen.top())))
            .constrain(false)
            .show(ui.ctx(), |ui| {
                // Area remembers its last size. A short filtered list
                // must be able to grow again when the prefix shrinks.
                ui.set_width(size.x);
                ui.set_height(size.y);
                frame
                    .show(ui, |ui| {
                        let mut scroll = egui::ScrollArea::vertical()
                            .id_salt("suggestions")
                            .min_scrolled_height(row_height)
                            .max_height(height);
                        if filtered {
                            scroll = scroll.vertical_scroll_offset(0.0);
                        }
                        scroll
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 0.0;
                                let size = vec2(width, row_height);
                                let rows: Vec<_> = self
                                    .matches
                                    .iter()
                                    .map(|_| ui.allocate_response(size, Sense::click()))
                                    .collect();
                                suggesting.select(ui, &rows, moved || filtered);
                                let mut picked = None;
                                for (index, (offer, row)) in
                                    self.matches.iter().zip(rows).enumerate()
                                {
                                    let chosen = index == suggesting.chosen;
                                    suggestion(ui, offer, &row, &typography, chosen);
                                    if moved && chosen {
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
            .inner
    }
}

/// Draws a row of the suggestion list.
fn suggestion(
    ui: &Ui,
    offer: &Offer<'_>,
    row: &egui::Response,
    typography: &Typography,
    chosen: bool,
) {
    let rect = row.rect;
    row.widget_info(|| WidgetInfo::selected(Role::Button, true, chosen, offer.label()));
    let background = if chosen {
        let fill = crate::theme::selected_fill();
        ui.painter().rect_filled(rect, 6.0, fill);
        fill
    } else {
        ui.visuals().window_fill
    };
    let middle = rect.center().y;
    let text = |x: f32, text: &str, size: f32, color: Color32| {
        let width = rect.right() - x - 12.0;
        if width < size {
            return x;
        }
        let galley =
            crate::theme::single_line(ui, text, egui::FontId::proportional(size), color, width);
        let right = x + galley.size().x;
        let pos = egui::pos2(x, middle - galley.size().y / 2.0);
        ui.painter().galley(pos, galley, color);
        right
    };
    let center = egui::pos2(rect.left() + 20.0, middle);
    let start = rect.left() + 42.0;
    match offer {
        Offer::Member((identity, name)) => {
            let face = egui::Rect::from_center_size(center, vec2(26.0, 26.0));
            crate::people::avatar(ui, face, identity, Some(name));
            text(start, name, typography.size, TEXT);
        }
        Offer::Command(slash) => {
            // The glyph takes the place a member's avatar has.
            slash.icon.paint_duotone(
                ui.painter(),
                center,
                19.0,
                crate::icons::Duotone::on(MUTED, background),
            );
            let name = text(start, &offer.label(), typography.size, TEXT);
            let title_right = slash.argument.map_or(name, |argument| {
                text(name + 6.0, argument, typography.size, MUTED)
            });
            let summary_left = (start + 8.0 * typography.size).max(title_right + 14.0);
            text(
                summary_left,
                slash.summary,
                typography.interface()[0],
                MUTED,
            );
        }
    }
}

/// Where the composer `id` was drawn in the current pass, if it was.
pub(crate) fn drop_area(ctx: &egui::Context, id: Id) -> Option<egui::Rect> {
    let pass = ctx.cumulative_pass_nr();
    ctx.data(|data| data.get_temp::<(u64, egui::Rect)>(id.with("drop-area")))
        .filter(|(drawn, _)| *drawn == pass)
        .map(|(_, rect)| rect)
}

fn apply(ui: &Ui, id: Id, text: &mut String, format: FormatIcon) {
    let (before, after) = match format {
        FormatIcon::Bold => ("**", "**"),
        FormatIcon::Italic => ("*", "*"),
        FormatIcon::Underline => ("++", "++"),
        FormatIcon::Strike => ("~~", "~~"),
        FormatIcon::Heading => ("## ", ""),
        FormatIcon::Link => ("[", "](https://)"),
        FormatIcon::Ordered => ("1. ", ""),
        FormatIcon::Bulleted => ("- ", ""),
        FormatIcon::Quote => ("> ", ""),
        FormatIcon::Code => ("`", "`"),
        FormatIcon::CodeBlock => ("```\n", "\n```"),
    };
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
    let (replacement, anchor, cursor) = if after.is_empty() {
        let prefix = if start > 0 && !text[..start].ends_with('\n') {
            "\n"
        } else {
            ""
        };
        let replacement = selection
            .split('\n')
            .map(|line| format!("{before}{line}"))
            .collect::<Vec<_>>()
            .join("\n");
        let replacement = format!("{prefix}{replacement}");
        let cursor = from + replacement.chars().count();
        (replacement, cursor, cursor)
    } else {
        let needs_line =
            format == FormatIcon::CodeBlock && start > 0 && !text[..start].ends_with('\n');
        let prefix = if needs_line { "\n" } else { "" };
        let replacement = format!("{prefix}{before}{selection}{after}");
        let anchor = from + prefix.len() + before.chars().count();
        let cursor = anchor + to - from;
        if format == FormatIcon::Link && !selection.is_empty() {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "release composer input through CPU tessellation"]
    fn profile_composer_input() {
        use egui::Event;
        use std::time::Instant;
        // Permute names so that a roster already sorted by identity does
        // not give the name comparator an already sorted input.
        let people: Vec<_> = (0..512)
            .map(|i| (format!("id:{i}"), format!("Member {:03}", i * 137 % 512)))
            .collect();
        for mode in ["typing", "paste", "mention"] {
            let ctx = egui::Context::default();
            crate::theme::install(&ctx);
            ctx.global_style_mut(|style| style.animation_time = 0.0);
            let mut draft = Draft::default();
            let mut samples = Vec::new();
            let prefix = "Long draft with café and code. ".repeat(128);
            for i in 0..130 {
                draft.text = format!("{prefix}{i}");
                let mut frame = |events| {
                    let output = ctx.run_ui(
                        egui::RawInput {
                            events,
                            ..Default::default()
                        },
                        |ui| {
                            ui.set_width(600.0);
                            ui.add_space(420.0);
                            show(
                                ui,
                                &mut draft,
                                &people,
                                Writing {
                                    can_write: true,
                                    pending: false,
                                    channel_tasks: false,
                                    hint: "Message",
                                    reason: "",
                                },
                                true,
                                Id::unique("draft"),
                            );
                        },
                    );
                    std::hint::black_box(ctx.tessellate(output.shapes, output.pixels_per_point));
                };
                // Focus and position the caret at the end of this draft.
                frame(vec![Event::Key {
                    key: Key::End,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::COMMAND,
                }]);
                let (event, suffix) = match mode {
                    "typing" => (Event::Text("x".into()), "x"),
                    "paste" => (Event::Paste("paragraph ".repeat(128)), "paragraph "),
                    _ => (Event::Text(" @me".into()), " @me"),
                };
                let start = Instant::now();
                frame(vec![event]);
                if i >= 30 {
                    samples.push(start.elapsed().as_micros());
                }
                assert!(draft.text.ends_with(suffix));
            }
            samples.sort_unstable();
            println!(
                "composer={mode} bytes={} p50_us={} p95_us={}",
                draft.text.len(),
                samples[49],
                samples[94]
            );
        }
    }

    #[test]
    fn hover_and_arrows_share_one_completion() {
        use egui::{Event, Pos2, Shape};

        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        ctx.global_style_mut(|style| style.animation_time = 0.0);
        let mut draft = Draft::default();
        let mut frame = |events| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    ui.set_width(600.0);
                    ui.add_space(420.0);
                    show(
                        ui,
                        &mut draft,
                        &[],
                        Writing {
                            can_write: true,
                            pending: false,
                            channel_tasks: false,
                            hint: "Message",
                            reason: "",
                        },
                        true,
                        Id::unique("draft"),
                    );
                },
            );
            out.textures_delta.clear();
            out.shapes
        };
        let key = |key| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        frame(vec![]);
        frame(vec![Event::Text("/".into())]);
        let menu = frame(vec![]);
        let position = |name: &str| {
            menu.iter()
                .find_map(|shape| match &shape.shape {
                    Shape::Text(text) if text.galley.text() == name => {
                        Some(text.pos + text.galley.size() / 2.0)
                    }
                    _ => None,
                })
                .unwrap()
        };
        let selected = |shapes: &[egui::epaint::ClippedShape], at: Pos2| {
            let highlights: Vec<_> = shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    Shape::Rect(rect) if rect.fill == crate::theme::selected_fill() => {
                        Some(rect.rect)
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(highlights.len(), 1, "{highlights:?}");
            assert!(highlights[0].contains(at));
        };
        let daemon = position("/daemon");
        let details = position("/details");
        selected(&frame(vec![Event::PointerMoved(details)]), details);
        selected(&frame(vec![key(Key::ArrowUp)]), daemon);
        selected(&frame(vec![]), daemon);
        selected(
            &frame(vec![Event::PointerMoved(details + vec2(1.0, 0.0))]),
            details,
        );
        frame(vec![key(Key::Tab)]);
        assert_eq!(draft.text, "/details");
    }

    #[test]
    fn draft_lines_follow_message_typography() {
        use crate::typography::Face;

        for typography in [
            Typography::default(),
            Typography {
                font: Face::Ubuntu,
                size: 18.0,
                line_height: 1.75,
                ..Typography::default()
            },
        ] {
            let ctx = egui::Context::default();
            typography.store(&ctx);
            crate::theme::install(&ctx);
            let mut draft = Draft::default();
            draft.text = "A line long enough to wrap in a narrow composer.\nNext line.".to_owned();
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                ui.set_width(310.0);
                show(
                    ui,
                    &mut draft,
                    &[],
                    Writing {
                        can_write: true,
                        pending: false,
                        channel_tasks: true,
                        hint: "Message",
                        reason: "",
                    },
                    false,
                    Id::unique("draft"),
                );
            });
            output.textures_delta.clear();
            let id = Id::unique("draft");
            let task = ctx.read_response(id.with("new-task")).unwrap().rect;
            let send = ctx.read_response(id).unwrap().rect;
            assert_eq!(task.size(), send.size());
            assert_eq!(task.center().y, send.center().y);
            assert!(task.right() <= send.left() && send.right() <= 310.0);
            let galley = output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.text() == draft.text => {
                        Some(&text.galley)
                    }
                    _ => None,
                })
                .expect("painted draft");
            assert!(galley.rows.len() >= 3);
            for lines in galley.rows.windows(2) {
                assert_eq!(lines[1].pos.y - lines[0].pos.y, typography.leading());
            }
            assert_eq!(
                galley.job.sections[0].format.font_id,
                typography.body(TEXT).font_id
            );
        }
    }

    fn people() -> Vec<(String, String)> {
        [("id:a", "Ann"), ("id:b", "Ann Lee"), ("id:c", "Bo")]
            .map(|(identity, name)| (identity.to_owned(), name.to_owned()))
            .into()
    }

    #[test]
    fn member_completion_prioritises_prefixes_and_keeps_equal_names_in_order() {
        let roster = [("c", "Año"), ("b", "Ñora"), ("a", "Ñora")]
            .map(|(id, name)| (id.to_owned(), name.to_owned()));
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let id = Id::unique("mention-order");
            let mut state = TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
            state
                .cursor
                .set_char_range(Some(CCursorRange::one(CCursor::new(2))));
            TextEdit::store_state(ui.ctx(), id, state);
            let found = completion(ui, id, "@ñ", &roster).unwrap();
            let ids = found
                .matches
                .iter()
                .map(|offer| match offer {
                    Offer::Member((id, _)) => id.as_str(),
                    Offer::Command(_) => panic!("expected a member"),
                })
                .collect::<Vec<_>>();
            assert_eq!(ids, ["b", "a", "c"]);
        });
        output.textures_delta.clear();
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
