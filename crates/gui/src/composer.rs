use egui::{
    Align, Color32, Id, Key, Layout, Modifiers, RichText, Sense, TextEdit, Ui, WidgetInfo,
    WidgetType,
    text::{CCursor, CCursorRange},
    vec2,
};

use crate::app::Draft;
use crate::icons::Icon;
use crate::theme::{BORDER, MUTED, SURFACE, TEXT, caption};

#[allow(clippy::too_many_arguments)]
pub(crate) fn show(
    ui: &mut egui::Ui,
    draft: &mut Draft,
    enabled: bool,
    can_write: bool,
    hint: &str,
    reason: &str,
    focus: bool,
    id: Id,
) -> bool {
    if !can_write && draft.text.is_empty() {
        ui.label(caption(reason));
        return false;
    }
    egui::Frame::new()
        .fill(SURFACE)
        .corner_radius(8)
        .stroke(egui::Stroke::new(1.0_f32, BORDER))
        .inner_margin(egui::Margin::symmetric(10, 7))
        .show(ui, |ui| {
            let input_id = ui.make_persistent_id(id.with("message-composer"));
            let formatting = toolbar(ui, enabled);
            if let Some(edit) = formatting {
                apply(ui, input_id, &mut draft.text, edit);
                draft.error = None;
            }
            let enter = enabled
                && ui.memory(|m| m.has_focus(input_id))
                && ui.input_mut(|i| {
                    let mut send = false;
                    i.events.retain(|event| {
                        let submit = matches!(event, egui::Event::Key {
                                key: Key::Enter, pressed: true, modifiers, ..
                            } if modifiers.matches_exact(Modifiers::NONE)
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
                            .return_key(egui::KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter))
                            .hint_text(if can_write { hint } else { reason })
                            .frame(false),
                    )
                })
                .inner;
            if focus && enabled {
                response.request_focus();
            }
            if response.changed() {
                draft.error = None;
            }
            let valid = !draft.text.trim().is_empty();
            ui.horizontal(|ui| {
                ui.add_enabled_ui(false, |ui| {
                    Icon::Attach.button(ui, id.with("attach"), "Attach a file", true, false)
                })
                .inner
                .on_disabled_hover_text("File attachment workflow is coming later");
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
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    send(ui, id, enabled && valid) || (enter && valid)
                })
                .inner
            })
            .inner
        })
        .inner
}

#[derive(Clone, Copy)]
struct Format {
    label: &'static str,
    name: &'static str,
    before: &'static str,
    after: &'static str,
}

const FORMATS: [Format; 11] = [
    Format {
        label: "B",
        name: "Bold",
        before: "**",
        after: "**",
    },
    Format {
        label: "𝘐",
        name: "Italic",
        before: "*",
        after: "*",
    },
    Format {
        label: "U",
        name: "Underline",
        before: "++",
        after: "++",
    },
    Format {
        label: "S",
        name: "Strikethrough",
        before: "~~",
        after: "~~",
    },
    Format {
        label: "¶",
        name: "Heading",
        before: "## ",
        after: "",
    },
    Format {
        label: "↗",
        name: "Link",
        before: "[",
        after: "](https://)",
    },
    Format {
        label: "1.",
        name: "Numbered list",
        before: "1. ",
        after: "",
    },
    Format {
        label: "•",
        name: "Bulleted list",
        before: "- ",
        after: "",
    },
    Format {
        label: "❯",
        name: "Quote",
        before: "> ",
        after: "",
    },
    Format {
        label: "</>",
        name: "Inline code",
        before: "`",
        after: "`",
    },
    Format {
        label: "{ }",
        name: "Code block",
        before: "```\n",
        after: "\n```",
    },
];

fn toolbar(ui: &mut Ui, enabled: bool) -> Option<Format> {
    ui.add_enabled_ui(enabled, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            let mut edit = None;
            for format in FORMATS {
                let mut label = RichText::new(format.label).size(13.0);
                match format.name {
                    "Bold" => label = label.strong(),
                    "Underline" => label = label.underline(),
                    "Strikethrough" => label = label.strikethrough(),
                    _ => {}
                }
                let response = ui.add(
                    egui::Button::new(label)
                        .frame(false)
                        .min_size(vec2(24.0, 22.0)),
                );
                response
                    .widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, format.name));
                if response.on_hover_text(format.name).clicked() {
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
    let (from, to) = (from.index.min(len), to.index.min(len));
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
    ui.memory_mut(|memory| memory.request_focus(id));
}

fn send(ui: &mut Ui, id: Id, enabled: bool) -> bool {
    ui.add_enabled_ui(enabled, |ui| {
        let (_, rect) = ui.allocate_space(vec2(42.0, 27.0));
        let response = ui.interact(rect, id, Sense::click());
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, "Send message"));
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
