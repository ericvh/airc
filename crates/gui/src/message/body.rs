//! Layout and interaction for ordered prose and code panels in a message.

use std::collections::HashMap;
use std::sync::Arc;

use airc_daemon::api::Message;
use egui::{Galley, Id, Pos2, Rect, Stroke, StrokeKind, Ui, pos2, vec2};

use crate::icons::{Control, FormatIcon, Icon};
use crate::theme::{self, BORDER, MUTED, SURFACE, TEXT, literal};
use crate::typography::Typography;
use crate::{identifiers, markdown, syntax};

use super::RowLayout;
use super::kind::{Kind, RowStyle};

pub(super) struct BodyLayout {
    pub(super) width: f32,
    pub(super) height: f32,
    pub(super) syntax: syntax::Plan,
    parts: Vec<Part>,
}

struct Part {
    top: f32,
    galley: Arc<Galley>,
    links: Vec<(Rect, markdown::Link)>,
    code: Option<CodePanel>,
}

struct CodePanel {
    title: Arc<Galley>,
    text: String,
    diff: Option<Arc<crate::patch::Diff>>,
}

const PADDING: f32 = 12.0;
const HEADER: f32 = 40.0;
const CONTROL: f32 = 28.0;

impl BodyLayout {
    pub(super) fn new(
        ui: &Ui,
        message: &Message,
        names: &HashMap<String, String>,
        typography: &Typography,
        layout: RowLayout<'_>,
        text_width: f32,
    ) -> Self {
        let kind = Kind::of(message);
        let (presentation, body) = kind.present(message, names);
        if !kind.uses_markdown() {
            let format = if matches!(presentation.style, RowStyle::Event) {
                typography.event(MUTED)
            } else {
                typography.body(TEXT)
            };
            let mut job = egui::text::LayoutJob::default();
            identifiers::append(&mut job, &body, &format);
            job.wrap.max_width = text_width;
            let part = markdown::Part {
                job,
                links: Vec::new(),
                code: None,
            };
            return Self::measure(ui, [part], text_width, typography, syntax::Plan::default());
        }
        let addressed = message
            .mentions
            .iter()
            .filter_map(|identity| names.get(identity))
            .map(|name| format!("@{name}"))
            .collect::<Vec<_>>();
        let forge = layout.channel.and_then(|channel| {
            crate::forge::Links::get(ui.ctx(), channel, message.sub.as_deref())
        });
        let content = markdown::layout_message(
            ui.ctx(),
            layout.prior_syntax,
            forge.as_deref(),
            &body,
            text_width,
            typography,
            &addressed,
        );
        Self::measure(ui, content.parts, text_width, typography, content.syntax)
    }

    fn measure(
        ui: &Ui,
        parts: impl IntoIterator<Item = markdown::Part>,
        width: f32,
        typography: &Typography,
        syntax: syntax::Plan,
    ) -> Self {
        let gap = (typography.leading() * typography.paragraph_gap).max(5.0);
        let mut height = 0.0;
        let parts = parts
            .into_iter()
            .enumerate()
            .map(
                |(
                    index,
                    markdown::Part {
                        mut job,
                        links,
                        code,
                    },
                )| {
                    if index != 0 {
                        height += gap;
                    }
                    if code.is_some() {
                        job.wrap.max_width = (width - 2.0 * PADDING).max(1.0);
                    }
                    let galley = ui.painter().layout_job(job);
                    let links = link_rects(&galley, links);
                    let part = Part {
                        top: height,
                        galley,
                        links,
                        code: code.map(|code| CodePanel::new(ui, code, width, typography)),
                    };
                    height += part.height();
                    part
                },
            )
            .collect();
        Self {
            width,
            height,
            syntax,
            parts,
        }
    }

    #[cfg(test)]
    pub(super) fn first_galley(&self) -> &Arc<Galley> {
        &self.parts[0].galley
    }

    pub(super) fn show(
        &self,
        ui: &mut Ui,
        id: Id,
        start: Pos2,
        message: &str,
    ) -> Option<Arc<crate::patch::Diff>> {
        let mut patch = None;
        for (index, part) in self.parts.iter().enumerate() {
            let id = id.with(index);
            let top = start + vec2(0.0, part.top);
            let rect = Rect::from_min_size(top, vec2(self.width, part.height()));
            if !ui.is_rect_visible(rect) {
                continue;
            }
            let text = if let Some(code) = &part.code {
                if let Some(opened) = code.show(ui, id, rect, message) {
                    patch = Some(opened);
                }
                top + vec2(PADDING, HEADER)
            } else {
                top
            };
            ui.push_id(id, |ui| {
                let rect = Rect::from_min_size(text, part.galley.size());
                ui.put(rect, egui::Label::new(part.galley.clone()).selectable(true));
            });
            for (index, (area, link)) in part.links.iter().enumerate() {
                let response = ui.interact(
                    area.translate(text.to_vec2()),
                    id.with(("link", index)),
                    egui::Sense::click(),
                );
                link_response(ui, response, link);
            }
        }
        patch
    }
}

impl Part {
    fn height(&self) -> f32 {
        self.galley.size().y
            + if self.code.is_some() {
                HEADER + PADDING
            } else {
                0.0
            }
    }
}

impl CodePanel {
    fn new(ui: &Ui, code: markdown::Code, width: f32, typography: &Typography) -> Self {
        let controls = if code.diff.is_some() { 2.0 } else { 1.0 };
        let title = theme::single_line(
            ui,
            &code.language,
            egui::FontId::new(typography.label_size() + 1.0, theme::bold_family()),
            TEXT,
            (width - 2.0 * PADDING - controls * CONTROL - 24.0).max(0.0),
        );
        Self {
            title,
            text: code.text,
            diff: code.diff,
        }
    }

    fn show(&self, ui: &Ui, id: Id, rect: Rect, _message: &str) -> Option<Arc<crate::patch::Diff>> {
        ui.painter().rect(
            rect,
            10.0,
            SURFACE,
            Stroke::new(1.0, BORDER),
            StrokeKind::Inside,
        );
        let middle = rect.top() + 19.0;
        if self.title.size().x > 0.0 {
            let x = rect.left() + PADDING;
            Icon::Formatting(FormatIcon::Code).paint(
                ui.painter(),
                pos2(x + 8.0, middle),
                16.0,
                MUTED,
            );
            let title = pos2(x + 24.0, middle - self.title.size().y / 2.0);
            ui.painter().galley(title, self.title.clone(), TEXT);
        }
        let copy = Rect::from_center_size(
            pos2(rect.right() - CONTROL * 0.5 - 6.0, middle),
            vec2(CONTROL, CONTROL),
        );
        if Icon::Copy
            .control(
                ui,
                copy,
                Control {
                    id: id.with("copy-code"),
                    label: "Copy code",
                    visible: true,
                    selected: false,
                },
            )
            .clicked()
        {
            ui.ctx().copy_text(self.text.clone());
        }
        let diff = self.diff.as_ref()?;
        let response = Icon::Expand.control(
            ui,
            copy.translate(vec2(-CONTROL, 0.0)),
            Control {
                id: id.with("open-patch"),
                label: "Open patch",
                visible: true,
                selected: false,
            },
        );
        #[cfg(test)]
        ui.ctx()
            .data_mut(|data| data.insert_temp(Id::unique(("patch-probe", _message)), response.id));
        response.clicked().then(|| Arc::clone(diff))
    }
}

fn link_response(ui: &Ui, response: egui::Response, link: &markdown::Link) {
    let url = literal(&link.url, false);
    let opens = link.opens();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, opens, &url));
    if opens {
        if response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(format!("Open {url}"))
            .clicked()
        {
            ui.ctx().open_url(egui::OpenUrl::new_tab(&link.url));
        }
    } else {
        response.on_hover_text(format!(
            "{url} is not opened: only http and https addresses are",
        ));
    }
}

/// The area of each link's label in `galley`, one rectangle per line the
/// label is on.
fn link_rects(
    galley: &Galley,
    links: Vec<crate::markdown::Link>,
) -> Vec<(Rect, crate::markdown::Link)> {
    use egui::text::CCursor;
    let text = galley.text();
    let mut areas = Vec::new();
    for link in links {
        let Some(before) = text.get(..link.label.start) else {
            continue;
        };
        let Some(label) = text.get(link.label.clone()) else {
            continue;
        };
        let first = before.chars().count();
        let mut line: Option<Rect> = None;
        for index in first..first + label.chars().count() {
            let from = galley.pos_from_cursor(CCursor::new(index));
            let to = galley.pos_from_cursor(CCursor::new(index + 1));
            // The cursor after a line's last character is on the next line.
            if to.top() != from.top() || to.left() <= from.left() {
                continue;
            }
            let glyph = Rect::from_min_max(from.left_top(), to.left_bottom());
            match &mut line {
                Some(area) if area.top() == glyph.top() => *area = area.union(glyph),
                _ => {
                    if let Some(area) = line.replace(glyph) {
                        areas.push((area, link.clone()));
                    }
                }
            }
        }
        if let Some(area) = line {
            areas.push((area, link));
        }
    }
    areas
}

#[cfg(test)]
mod tests {
    use egui::{Context, Event, Modifiers, OutputCommand, PointerButton, RawInput, Shape};

    use super::*;

    #[test]
    fn a_fence_draws_one_panel_and_copies_its_text() {
        let ctx = Context::default();
        theme::install(&ctx);
        let typography = Typography::default();
        let code = "\tcommand\n\nsecond line\n";
        let source = format!("Before\n\n```\n{code}```\n\nAfter");
        let width = 300.0;
        let origin = pos2(12.0, 12.0);
        let mut body = None;
        let mut draw = |events| {
            let mut output = ctx.run_ui(
                RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    let body = body.get_or_insert_with(|| {
                        let content = markdown::layout_message(
                            &ctx,
                            None,
                            None,
                            &source,
                            width,
                            &typography,
                            &[],
                        );
                        BodyLayout::measure(ui, content.parts, width, &typography, content.syntax)
                    });
                    body.show(ui, Id::unique("fence"), origin, "message");
                },
            );
            output.textures_delta.clear();
            output
        };
        let output = draw(Vec::new());
        let panels = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                Shape::Rect(rect) if rect.fill == SURFACE && rect.rect.width() == width => {
                    Some(rect.rect)
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        let [panel] = panels.as_slice() else {
            panic!("expected one full-width code panel, got {panels:?}");
        };
        assert!(panel.height() > HEADER + 2.0 * typography.leading());
        let click = pos2(panel.right() - CONTROL * 0.5 - 6.0, panel.top() + 19.0);
        let button = |pressed| Event::PointerButton {
            pos: click,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        draw(vec![Event::PointerMoved(click), button(true)]);
        let output = draw(vec![button(false)]);
        assert!(
            output.platform_output.commands.iter().any(|command| {
                matches!(command, OutputCommand::CopyText(text) if text == code)
            })
        );
    }
}
