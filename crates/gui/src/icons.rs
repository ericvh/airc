use egui::{
    Align2, Color32, CursorIcon, FontId, Id, Painter, Popup, Pos2, Rect, Response, Role, Sense,
    Stroke, StrokeKind, Ui, WidgetInfo, epaint::CubicBezierShape, pos2, vec2,
};

use crate::theme::{ACCENT, BORDER, HOVER, MUTED, SELECTED, SURFACE, TEXT};

#[derive(Clone, Copy)]
pub(crate) enum Icon {
    Brand,
    Home,
    Direct,
    Unread,
    Bookmark,
    Compose,
    Join,
    Person,
    Search,
    FindInList,
    Plus,
    Channel,
    Branch,
    Lock,
    Details,
    More,
    MoreVertical,
    Close,
    Reply,
    Forward,
    React,
    Copy,
    Expand,
    Check,
    ChevronRight,
    Disclosure(bool),
    Send,
    Attach,
    Formatting(FormatIcon),
}

#[derive(Clone, Copy)]
pub(crate) enum FormatIcon {
    Bold,
    Italic,
    Underline,
    Strike,
    Heading,
    Link,
    Ordered,
    Bulleted,
    Quote,
    Code,
    CodeBlock,
}

impl Icon {
    pub fn paint(self, painter: &Painter, center: Pos2, size: f32, color: Color32) {
        let origin = center - vec2(size, size) * 0.5;
        let scale = size / 24.0;
        let p = |x, y| origin + vec2(x, y) * scale;
        let stroke = Stroke::new((1.75 * scale).max(1.1), color);
        let line = |a, b| {
            painter.line_segment([a, b], stroke);
        };
        let path = |points: &[(f32, f32)]| {
            painter.line(points.iter().map(|&(x, y)| p(x, y)).collect(), stroke);
        };
        let frame = |a, b, r| {
            painter.rect_stroke(Rect::from_min_max(a, b), r, stroke, StrokeKind::Middle);
        };
        let circle = |x, y, r| {
            painter.circle_stroke(p(x, y), r * scale, stroke);
        };
        let dot = |x, y, r| {
            painter.circle_filled(p(x, y), r * scale, color);
        };

        match self {
            Self::Brand => {
                path(&[(5., 17.), (12., 7.), (19., 17.)]);
                dot(5., 17., 2.4);
                dot(12., 7., 2.4);
                dot(19., 17., 2.4);
            }
            Self::Home => {
                path(&[(3., 11.), (12., 4.), (21., 11.)]);
                path(&[
                    (5.5, 10.),
                    (5.5, 20.),
                    (10., 20.),
                    (10., 15.),
                    (14., 15.),
                    (14., 20.),
                    (18.5, 20.),
                    (18.5, 10.),
                ]);
            }
            Self::Direct => {
                path(&[
                    (17., 7.),
                    (21., 7.),
                    (21., 17.),
                    (19., 17.),
                    (19., 20.),
                    (16., 17.),
                    (12., 17.),
                ]);
                path(&[
                    (4., 4.),
                    (16., 4.),
                    (16., 14.),
                    (10., 14.),
                    (6., 17.),
                    (6., 14.),
                    (4., 14.),
                    (4., 4.),
                ]);
            }
            Self::Unread => {
                path(&[
                    (3., 14.),
                    (6., 5.),
                    (18., 5.),
                    (21., 14.),
                    (21., 20.),
                    (3., 20.),
                    (3., 14.),
                    (8., 14.),
                    (9.5, 16.5),
                    (14.5, 16.5),
                    (16., 14.),
                    (21., 14.),
                ]);
            }
            Self::Join => {
                // A doorway with an arrow going in.
                path(&[(13., 4.), (20., 4.), (20., 20.), (13., 20.)]);
                path(&[(3., 12.), (14., 12.)]);
                path(&[(10., 8.), (14., 12.), (10., 16.)]);
            }
            Self::Compose => {
                path(&[(12., 5.), (4., 5.), (4., 20.), (19., 20.), (19., 12.)]);
                path(&[
                    (9., 15.),
                    (10., 11.),
                    (18., 3.),
                    (21., 6.),
                    (13., 14.),
                    (9., 15.),
                ]);
            }
            Self::Person => {
                circle(12., 8., 3.3);
                path(&[
                    (5., 20.),
                    (5., 17.),
                    (7., 14.5),
                    (17., 14.5),
                    (19., 17.),
                    (19., 20.),
                ]);
            }
            Self::Search => {
                circle(10., 10., 5.5);
                line(p(14., 14.), p(20., 20.));
            }
            Self::FindInList => {
                line(p(3., 5.), p(17., 5.));
                line(p(3., 10.), p(8., 10.));
                line(p(3., 15.), p(7., 15.));
                circle(14., 13.5, 4.5);
                line(p(17.5, 17.), p(21., 20.5));
            }
            Self::Plus => {
                line(p(12., 4.), p(12., 20.));
                line(p(4., 12.), p(20., 12.));
            }
            Self::Channel => {
                line(p(10., 4.), p(7., 20.));
                line(p(17., 4.), p(14., 20.));
                line(p(5., 9.), p(20., 9.));
                line(p(4., 15.), p(19., 15.));
            }
            Self::Branch => {
                path(&[(5., 5.), (5., 15.), (19., 15.)]);
                path(&[(15., 11.), (19., 15.), (15., 19.)]);
            }
            Self::Lock => {
                frame(p(5., 10.), p(19., 20.), 2.0);
                path(&[
                    (8., 10.),
                    (8., 6.5),
                    (10., 4.5),
                    (14., 4.5),
                    (16., 6.5),
                    (16., 10.),
                ]);
                dot(12., 15., 1.2);
            }
            Self::Details => {
                frame(p(3., 5.), p(21., 19.), 2.0);
                line(p(14., 5.), p(14., 19.));
                line(p(17., 9.), p(19., 9.));
                line(p(17., 13.), p(19., 13.));
            }
            Self::More => {
                for x in [5., 12., 19.] {
                    dot(x, 12., 1.65);
                }
            }
            Self::MoreVertical => {
                for y in [5., 12., 19.] {
                    dot(12., y, 1.65);
                }
            }
            Self::Close => {
                line(p(6., 6.), p(18., 18.));
                line(p(18., 6.), p(6., 18.));
            }
            Self::Reply => {
                path(&[(9., 5.), (3., 11.), (9., 17.)]);
                path(&[(3., 11.), (15., 11.), (19., 13.), (21., 17.), (21., 20.)]);
            }
            Self::React => {
                circle(11., 13., 7.7);
                dot(8.5, 12., 1.0);
                dot(13.5, 12., 1.0);
                path(&[(8.5, 15.), (10., 16.5), (12., 16.5), (13.5, 15.)]);
                line(p(16., 5.), p(22., 5.));
                line(p(19., 2.), p(19., 8.));
            }
            Self::Bookmark => {
                path(&[
                    (6.5, 3.5),
                    (17.5, 3.5),
                    (17.5, 20.5),
                    (12., 16.),
                    (6.5, 20.5),
                    (6.5, 3.5),
                ]);
            }
            Self::Forward => {
                path(&[(4., 19.), (4., 15.), (8., 11.), (19.5, 11.)]);
                path(&[(15., 6.5), (19.5, 11.), (15., 15.5)]);
            }
            Self::Copy => {
                path(&[(6., 16.), (3.5, 16.), (3.5, 3.5), (16., 3.5), (16., 6.)]);
                frame(p(8., 8.), p(20.5, 20.5), 1.6);
            }
            Self::Expand => {
                path(&[(13.5, 4.), (20., 4.), (20., 10.5)]);
                line(p(20., 4.), p(13., 11.));
                path(&[(4., 13.5), (4., 20.), (10.5, 20.)]);
                line(p(4., 20.), p(11., 13.));
            }
            Self::Check => path(&[(5., 12.), (10., 17.), (19., 7.)]),
            Self::ChevronRight => path(&[(9., 5.), (15., 12.), (9., 19.)]),
            Self::Disclosure(expanded) => {
                let points = if expanded {
                    [p(5., 8.), p(19., 8.), p(12., 17.)]
                } else {
                    [p(8., 5.), p(17., 12.), p(8., 19.)]
                };
                painter.add(egui::Shape::convex_polygon(
                    points.to_vec(),
                    color,
                    Stroke::NONE,
                ));
            }
            Self::Attach => {
                let diagonal = std::f32::consts::FRAC_1_SQRT_2;
                let point = |across: f32, down: f32| {
                    p(
                        12. + (across - down) * diagonal,
                        12. + (across + down) * diagonal,
                    )
                };
                let bend = |from, to, y, depth| {
                    CubicBezierShape::from_points_stroke(
                        [
                            point(from, y),
                            point(from, y + depth),
                            point(to, y + depth),
                            point(to, y),
                        ],
                        false,
                        Color32::TRANSPARENT,
                        Stroke::NONE,
                    )
                    .flatten(None)
                };
                let start = point(5., -4.5);
                let end = point(-2., -3.5);
                let mut points = vec![start];
                points.extend(bend(5., -5., 4.5, 6.67));
                points.extend(bend(-5., 2., -6., -4.67));
                points.extend(bend(2., -2., 4.3, 2.67));
                points.push(end);
                painter.line(points, stroke);
                painter.circle_filled(start, stroke.width * 0.5, color);
                painter.circle_filled(end, stroke.width * 0.5, color);
            }
            Self::Formatting(kind) => match kind {
                FormatIcon::Bold => {
                    path(&[
                        (7., 20.),
                        (7., 4.),
                        (13., 4.),
                        (16.5, 5.5),
                        (17., 8.5),
                        (15., 11.5),
                        (7., 11.5),
                    ]);
                    path(&[(15., 11.5), (18., 14.), (18., 17.), (15.5, 20.), (7., 20.)]);
                }
                FormatIcon::Italic => {
                    line(p(10., 4.), p(19., 4.));
                    line(p(5., 20.), p(14., 20.));
                    line(p(14., 4.), p(10., 20.));
                }
                FormatIcon::Underline => {
                    path(&[
                        (6., 4.),
                        (6., 12.),
                        (7.5, 15.),
                        (10., 16.5),
                        (14., 16.5),
                        (16.5, 15.),
                        (18., 12.),
                        (18., 4.),
                    ]);
                    line(p(5., 21.), p(19., 21.));
                }
                FormatIcon::Strike => {
                    path(&[
                        (17.5, 6.),
                        (15., 4.5),
                        (10., 4.5),
                        (7., 7.),
                        (7.5, 10.),
                        (10., 11.),
                    ]);
                    path(&[
                        (14., 13.),
                        (17., 14.),
                        (17.5, 17.),
                        (15., 20.),
                        (10., 20.),
                        (7., 18.),
                    ]);
                    line(p(4., 12.), p(20., 12.));
                }
                FormatIcon::Heading => {
                    line(p(6., 4.), p(6., 20.));
                    line(p(18., 4.), p(18., 20.));
                    line(p(6., 12.), p(18., 12.));
                }
                FormatIcon::Link => {
                    path(&[
                        (10., 7.),
                        (14., 3.5),
                        (17., 3.5),
                        (20., 6.5),
                        (20., 9.5),
                        (16.5, 13.),
                    ]);
                    path(&[
                        (13.5, 17.),
                        (10., 20.5),
                        (7., 20.5),
                        (4., 17.5),
                        (4., 14.5),
                        (7.5, 11.),
                    ]);
                    line(p(8.5, 15.5), p(15.5, 8.5));
                }
                FormatIcon::Ordered => {
                    path(&[(4., 5.), (6., 3.5), (6., 9.)]);
                    path(&[
                        (4., 15.5),
                        (5., 14.5),
                        (7.5, 15.),
                        (7.5, 17.),
                        (4., 20.),
                        (8., 20.),
                    ]);
                    line(p(11., 6.), p(21., 6.));
                    line(p(11., 17.), p(21., 17.));
                }
                FormatIcon::Bulleted => {
                    for y in [5., 12., 19.] {
                        dot(5., y, 1.35);
                        line(p(10., y), p(21., y));
                    }
                }
                FormatIcon::Quote => {
                    line(p(4., 4.), p(4., 20.));
                    for (y, right) in [(6., 20.), (12., 20.), (18., 16.)] {
                        line(p(9., y), p(right, y));
                    }
                }
                FormatIcon::Code | FormatIcon::CodeBlock => {
                    path(&[(8., 7.), (3., 12.), (8., 17.)]);
                    path(&[(16., 7.), (21., 12.), (16., 17.)]);
                    line(p(14., 5.), p(10., 19.));
                    if matches!(kind, FormatIcon::CodeBlock) {
                        line(p(3., 22.), p(21., 22.));
                    }
                }
            },
            Self::Send => {
                path(&[(4., 4.), (21., 12.), (4., 20.), (7., 12.), (4., 4.)]);
                line(p(7., 12.), p(21., 12.));
            }
        }
    }

    pub fn button(
        self,
        ui: &mut Ui,
        id: Id,
        label: &str,
        visible: bool,
        selected: bool,
    ) -> Response {
        let (_, rect) = ui.allocate_space(vec2(30.0, 28.0));
        self.control(
            ui,
            rect,
            Control {
                id,
                label,
                visible,
                selected,
            },
        )
    }

    pub fn control(self, ui: &Ui, rect: Rect, style: Control<'_>) -> Response {
        control(ui, rect, style, |ui, rect, color| {
            self.paint(ui.painter(), rect.center(), 17.0, color);
        })
    }

    pub fn menu<R>(
        self,
        ui: &mut Ui,
        id: Id,
        label: &str,
        reveal: bool,
        content: impl FnOnce(&mut Ui) -> R,
    ) -> Option<R> {
        let open = Popup::is_id_open(ui.ctx(), id.with("popup"));
        let response = self.button(ui, id, label, reveal || open, open);
        Popup::menu(&response)
            .show(content)
            .map(|response| response.inner)
    }

    pub fn destination(
        self,
        ui: &mut Ui,
        id: Id,
        label: &str,
        selected: bool,
        badge: usize,
        height: f32,
    ) -> Response {
        let (_, rect) = ui.allocate_space(vec2(52.0, height));
        let response = ui.interact(rect, id, Sense::click());
        let enabled = ui.is_enabled();
        response.widget_info(|| WidgetInfo::selected(Role::Button, enabled, selected, label));
        let icon_height = (height - 18.0).min(30.0);
        let icon = Rect::from_center_size(
            pos2(rect.center().x, rect.top() + 2.0 + icon_height / 2.0),
            vec2(33.0, icon_height),
        );
        if selected || response.hovered() {
            ui.painter()
                .rect_filled(icon, 8.0, if selected { SELECTED } else { SURFACE });
        }
        if response.has_focus() {
            ui.painter()
                .rect_stroke(icon, 8.0, Stroke::new(1.0_f32, BORDER), StrokeKind::Inside);
        }
        let color = if !enabled {
            MUTED.gamma_multiply(0.45)
        } else if selected {
            ACCENT
        } else if response.hovered() {
            TEXT
        } else {
            MUTED
        };
        self.paint(ui.painter(), icon.center(), 21.0, color);
        ui.painter().text(
            pos2(rect.center().x, rect.bottom() - 10.0),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(10.5),
            color,
        );
        if badge > 0 {
            let badge_at = pos2(icon.right() - 1.0, rect.top() + 7.0);
            let text = if badge > 9 {
                "9+".to_owned()
            } else {
                badge.to_string()
            };
            ui.painter().circle_filled(badge_at, 7.0, SELECTED);
            ui.painter().text(
                badge_at,
                Align2::CENTER_CENTER,
                text,
                FontId::proportional(8.5),
                ACCENT,
            );
        }
        response.on_hover_cursor(CursorIcon::PointingHand)
    }
}

pub(crate) struct Control<'a> {
    pub id: Id,
    pub label: &'a str,
    pub visible: bool,
    pub selected: bool,
}

/// A square control of a toolbar: hidden until `style.visible` or focused,
/// filled when hovered, focused, or selected. `glyph` paints its symbol in
/// the given color.
pub(crate) fn control(
    ui: &Ui,
    rect: Rect,
    style: Control<'_>,
    glyph: impl FnOnce(&Ui, Rect, Color32),
) -> Response {
    let focused = ui.memory(|mem| mem.has_focus(style.id));
    let exposed = style.visible || focused;
    // Focusable hidden targets stay in the tab order without taking a click
    // intended for underlying text. Pointer-driven areas reveal them first.
    let sense = if exposed {
        Sense::click()
    } else {
        Sense::focusable_noninteractive()
    };
    let response = ui.interact(rect, style.id, sense);
    response.widget_info(|| {
        WidgetInfo::selected(Role::Button, ui.is_enabled(), style.selected, style.label)
    });
    if exposed {
        if style.selected || response.hovered() || focused {
            let fill = if style.selected { SELECTED } else { HOVER };
            ui.painter().rect_filled(rect, 6.0, fill);
        }
        if focused {
            ui.painter()
                .rect_stroke(rect, 6.0, Stroke::new(1.0_f32, ACCENT), StrokeKind::Inside);
        }
        let color = if style.selected {
            ACCENT
        } else if ui.is_enabled() {
            TEXT
        } else {
            MUTED.gamma_multiply(0.45)
        };
        glyph(ui, rect, color);
    }
    response
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(style.label)
}
