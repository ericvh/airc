//! Composer controls shared by the timeline, thread and glyph inspector.
//! They report user actions. The editor owns the draft, selection and shortcuts.
use egui::{Color32, Id, Painter, Pos2, Response, Role, Sense, Stroke, Ui, WidgetInfo, vec2};

use crate::icons::{self, Control, Duotone, FormatIcon, Icon};
use crate::theme::{self, BORDER, HOVER, MUTED, PLACEHOLDER, Palette, SURFACE};

/// Offset the cells so the glyphs line up with the text.
pub(crate) const ICON_INSET: f32 = 7.0;

/// Formatting controls in display order with their accessible names.
pub(crate) const TOOLS: [(FormatIcon, &str); 11] = [
    (FormatIcon::Bold, "Bold"),
    (FormatIcon::Italic, "Italic"),
    (FormatIcon::Underline, "Underline"),
    (FormatIcon::Strike, "Strikethrough"),
    (FormatIcon::Heading, "Heading"),
    (FormatIcon::Link, "Link"),
    (FormatIcon::Ordered, "Numbered list"),
    (FormatIcon::Bulleted, "Bulleted list"),
    (FormatIcon::Quote, "Quote"),
    (FormatIcon::Code, "Inline code"),
    (FormatIcon::CodeBlock, "Code block"),
];

/// Extra space for a divider between tools on the same line.
pub(crate) const GROUP_GAP: f32 = 12.0;

/// Separate emphasis, structure, lists and code.
pub(crate) fn starts_group(kind: FormatIcon) -> bool {
    matches!(
        kind,
        FormatIcon::Heading | FormatIcon::Ordered | FormatIcon::Code
    )
}

/// Draw a group separator relative to the first tool of the new group.
pub(crate) fn divider(p: &Painter, at: Pos2) {
    let mid = at - vec2(20., 0.);
    p.line_segment(
        [mid - vec2(0., 7.), mid + vec2(0., 7.)],
        Stroke::new(1., BORDER),
    );
}

/// Paint a formatting glyph on the composer surface or its hover plate.
pub(crate) fn paint_tool(p: &Painter, pal: Palette, kind: FormatIcon, at: Pos2, highlighted: bool) {
    let (ink, bg) = if highlighted {
        (pal.accent, HOVER)
    } else {
        (MUTED, SURFACE)
    };
    Icon::Formatting(kind).paint_duotone(p, at, 17., Duotone::of(pal, ink, bg));
}

/// A wrapping row of formatting controls, returning the edit to apply.
pub(crate) fn formatting_toolbar(ui: &mut Ui, id: Id, enabled: bool) -> Option<FormatIcon> {
    ui.add_enabled_ui(enabled, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            let mut edit = None;
            for (kind, name) in TOOLS {
                // A line break takes the place of the divider.
                let mut separate = starts_group(kind);
                if separate && ui.available_size_before_wrap().x < 25. + GROUP_GAP {
                    ui.end_row();
                    separate = false;
                }
                if separate {
                    ui.add_space(GROUP_GAP);
                }
                let (_, rect) = ui.allocate_space(vec2(25., 24.));
                let rect = rect.translate(vec2(-ICON_INSET, 0.));
                if separate {
                    divider(ui.painter(), rect.center());
                }
                let style = Control {
                    id: id.with(("format", name)),
                    label: name,
                    visible: true,
                    selected: false,
                };
                if icons::control(ui, rect, style, |ui, response, _| {
                    paint_tool(
                        ui.painter(),
                        theme::palette(),
                        kind,
                        response.rect.center(),
                        response.hovered() || response.has_focus(),
                    );
                })
                .clicked()
                {
                    edit = Some(kind);
                }
            }
            edit
        })
        .inner
    })
    .inner
}

/// The attachment picker at the start of the composer footer.
pub(crate) fn attach_button(ui: &mut Ui, id: Id, enabled: bool) -> Response {
    // The attach icon sits a point deeper in its wider cell.
    ui.add_space(-ICON_INSET - 1.0);
    ui.add_enabled_ui(enabled, |ui| {
        Icon::Attach.button(ui, id.with("attach"), "Attach file…", true, false)
    })
    .inner
}

/// Open the task request form next to Send, even with an empty draft.
pub(crate) fn task_button(ui: &mut Ui, id: Id, enabled: bool) -> Response {
    round_button(ui, id.with("new-task"), enabled, Icon::NewTask, "New task…")
}

/// The three appearances of the Send button.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum SendState {
    /// Sending is unavailable.
    Empty,
    /// A draft can be sent.
    Ready,
    /// Pointer hover or keyboard focus.
    Hover,
}

impl SendState {
    /// Both actions share a 27 pt circle and a 19 pt glyph. The action
    /// that opens a form has a quieter fill until hovered or focused.
    pub(crate) fn paint(self, p: &Painter, pal: Palette, at: Pos2, icon: Icon) {
        let (bg, ink) = match self {
            Self::Empty => (BORDER, PLACEHOLDER),
            Self::Ready if icon == Icon::NewTask => (pal.selected, pal.on_selected),
            Self::Ready => (pal.accent, pal.on_accent),
            Self::Hover => (
                pal.accent.lerp_to_gamma(Color32::WHITE, 0.22),
                pal.on_accent,
            ),
        };
        p.circle_filled(at, 13.5, bg);
        icon.paint_duotone(
            p,
            at,
            19.,
            Duotone {
                primary: ink,
                secondary: bg,
                background: bg,
            },
        );
    }
}

/// Post the current draft as a message.
pub(crate) fn send_button(ui: &mut Ui, id: Id, enabled: bool) -> Response {
    round_button(ui, id, enabled, Icon::Send, "Send message")
}

fn round_button(ui: &mut Ui, id: Id, enabled: bool, icon: Icon, label: &str) -> Response {
    let response = ui
        .add_enabled_ui(enabled, |ui| {
            let (_, rect) = ui.allocate_space(vec2(42., 27.));
            ui.interact(rect, id, Sense::click())
        })
        .inner;
    response.widget_info(|| WidgetInfo::labeled(Role::Button, response.enabled(), label));
    let state = if !response.enabled() {
        SendState::Empty
    } else if response.hovered() || response.has_focus() {
        SendState::Hover
    } else {
        SendState::Ready
    };
    // The empty state already has muted colours. Avoid dimming them a second time.
    state.paint(ui.painter(), theme::palette(), response.rect.center(), icon);
    response.on_hover_text(label)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, Event, Modifiers, PointerButton, RawInput, Shape};

    #[test]
    fn send_keeps_its_target_and_dims_only_once() {
        for enabled in [false, true] {
            let ctx = Context::default();
            let id = Id::unique("send");
            let frame = |events| {
                let mut clicked = false;
                let mut output = ctx.run_ui(
                    RawInput {
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        let button = send_button(ui, id, enabled);
                        assert_eq!(button.enabled(), enabled);
                        assert_eq!(button.rect.size(), vec2(42., 27.));
                        clicked = button.clicked();
                    },
                );
                output.textures_delta.clear();
                let rect = ctx.read_response(id).unwrap().rect;
                let circle = output
                    .shapes
                    .into_iter()
                    .find_map(|item| match item.shape {
                        Shape::Circle(c) if c.center == rect.center() => Some(c),
                        _ => None,
                    })
                    .unwrap();
                assert_eq!(circle.radius, 13.5);
                (clicked, circle.fill)
            };
            let accent = theme::palette().accent;
            assert_eq!(frame(vec![]).1, if enabled { accent } else { BORDER });
            // Inside the original hit target but outside the visible circle.
            let pos = ctx.read_response(id).unwrap().rect.left_center() + vec2(2., 0.);
            let hover = frame(vec![Event::PointerMoved(pos)]).1;
            assert_eq!(
                hover,
                if enabled {
                    accent.lerp_to_gamma(Color32::WHITE, 0.22)
                } else {
                    BORDER
                }
            );
            let press = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            frame(vec![press(true)]);
            assert_eq!(frame(vec![press(false)]).0, enabled);
        }
    }

    #[test]
    fn toolbar_wraps_in_place_of_a_group_divider() {
        let id = Id::unique("composer");
        for width in [140., 360.] {
            let ctx = Context::default();
            let mut output = ctx.run_ui(RawInput::default(), |ui| {
                ui.set_width(width);
                formatting_toolbar(ui, id, true);
            });
            output.textures_delta.clear();
            let tools =
                TOOLS.map(|(_, name)| ctx.read_response(id.with(("format", name))).unwrap().rect);
            assert_eq!(tools.len(), FormatIcon::sheet().len());
            for (i, pair) in tools.windows(2).enumerate() {
                let [a, b] = [pair[0], pair[1]];
                if a.top() == b.top() {
                    let gap = if starts_group(TOOLS[i + 1].0) {
                        GROUP_GAP
                    } else {
                        0.
                    };
                    assert_eq!(b.left() - a.right(), 3. + gap);
                } else {
                    assert!(b.top() >= a.bottom());
                    assert_eq!(b.left(), tools[0].left());
                }
            }
            assert_eq!(tools[4].top() > tools[0].top(), width == 140.);
        }
    }
}
