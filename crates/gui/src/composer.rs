use egui::{
    Align, Color32, Id, Key, Layout, Modifiers, Role, Sense, TextEdit, Ui, WidgetInfo,
    text::{CCursor, CCursorRange},
    vec2,
};

use crate::app::Draft;
use crate::icons::{Control, FormatIcon, Icon};
use crate::theme::{BACKGROUND, BORDER, ERROR, MUTED, SURFACE, TEXT, caption, literal};

pub(crate) enum Action {
    PickImage,
    Send,
}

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
) -> Option<Action> {
    if let Some(error) = &draft.error {
        ui.label(egui::RichText::new(literal(error, true)).color(ERROR));
    }
    if !can_write && draft.text.is_empty() && draft.image.is_none() && !draft.loading_image {
        ui.label(caption(reason));
        return None;
    }
    egui::Frame::new()
        .fill(SURFACE)
        .corner_radius(8)
        .stroke(egui::Stroke::new(1.0_f32, BORDER))
        .inner_margin(egui::Margin::symmetric(10, 7))
        .show(ui, |ui| {
            let input_id = ui.make_persistent_id(id.with("message-composer"));
            let formatting = toolbar(ui, id, enabled);
            if let Some(edit) = formatting {
                apply(ui, input_id, &mut draft.text, edit);
                draft.error = None;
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
            }
            if let Some(staged) = &draft.image {
                let name = literal(&staged.image.name, false);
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
                            ui.add(egui::Label::new(caption(&name)).truncate())
                                .on_hover_text(name);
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
                            Icon::Attach.button(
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
        })
        .inner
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
