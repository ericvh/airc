//! The quoted original displayed below a forwarded message.

use std::sync::Arc;

use egui::{FontId, Galley, Rect, Stroke, StrokeKind, Ui, pos2, vec2};
use jiff::tz::TimeZone;

use crate::theme::{self, ACCENT, BORDER, MUTED, SURFACE, TEXT, literal};
use crate::typography::Typography;

use super::Action;

/// The original a forward names, set in a box under the comment: a line
/// that says whose it is and where it was written, then its text.
pub(super) struct Quote {
    heading: Arc<Galley>,
    body: Option<Arc<Galley>>,
    /// The original, when it can be opened.
    target: Option<crate::forward::Key>,
}

impl Quote {
    /// Space between the comment and the box, inside the box, and between
    /// the heading and the text.
    const GAP: f32 = 6.0;
    const PAD: f32 = 10.0;
    const LINE: f32 = 4.0;
    /// Most lines of the original's text shown.
    const ROWS: usize = 6;

    pub(super) fn layout(
        ui: &Ui,
        original: &airc_daemon::api::Forwarded,
        width: f32,
        typography: &Typography,
    ) -> Self {
        use crate::forward::Original;
        let key = (original.channel.clone(), original.message.clone());
        let known = crate::forward::get(ui.ctx(), &key).unwrap_or(Original::Loading);
        let inner = (width - 2.0 * Self::PAD - 3.0).max(40.0);
        let size = typography.label_size();
        let muted = egui::TextFormat {
            font_id: FontId::proportional(size),
            color: MUTED,
            ..Default::default()
        };
        let mut heading = egui::text::LayoutJob::default();
        heading.wrap.max_width = inner;
        heading.wrap.max_rows = 1;
        let (body, target) = match &known {
            Original::Held {
                author,
                location,
                timestamp_ms,
                text,
            } => {
                heading.append(
                    &literal(author, false),
                    0.0,
                    egui::TextFormat {
                        font_id: FontId::new(size, theme::bold_family()),
                        color: TEXT,
                        ..Default::default()
                    },
                );
                let when = theme::timestamp(*timestamp_ms).map_or_else(String::new, |at| {
                    at.to_zoned_datetime(TimeZone::system())
                        .strftime("%b %d, %H:%M")
                        .to_string()
                });
                heading.append(
                    &format!("  {}  ·  {when}", literal(location, false)),
                    0.0,
                    muted.clone(),
                );
                let (mut job, _) = crate::markdown::layout_addressed(text, inner, typography, &[]);
                job.wrap.max_rows = Self::ROWS;
                (Some(ui.painter().layout_job(job)), Some(key))
            }
            Original::Loading => {
                heading.append("Loading the forwarded message…", 0.0, muted);
                (None, None)
            }
            Original::Unreadable => {
                heading.append("Forwarded from a conversation you cannot read", 0.0, muted);
                (None, None)
            }
        };
        Self {
            heading: ui.painter().layout_job(heading),
            body,
            target,
        }
    }

    fn content_height(&self) -> f32 {
        self.heading.size().y
            + self
                .body
                .as_ref()
                .map_or(0.0, |body| Self::LINE + body.size().y)
    }

    fn content_width(&self) -> f32 {
        self.heading
            .size()
            .x
            .max(self.body.as_ref().map_or(0.0, |body| body.size().x))
    }

    pub(super) fn height(&self) -> f32 {
        Self::GAP + self.content_height() + 2.0 * Self::PAD
    }

    /// Paints the box and returns the requested navigation to its original.
    pub(super) fn show(
        &self,
        ui: &mut Ui,
        id: egui::Id,
        at: egui::Pos2,
        width: f32,
    ) -> Option<Action> {
        let frame = Rect::from_min_size(
            pos2(at.x, at.y + Self::GAP),
            vec2(
                width.min(self.content_width() + 2.0 * Self::PAD + 3.0),
                self.content_height() + 2.0 * Self::PAD,
            ),
        );
        let response = ui.interact(frame, id, egui::Sense::click());
        let fill = if self.target.is_some() && response.hovered() {
            theme::HOVER
        } else {
            SURFACE
        };
        ui.painter().rect(
            frame,
            6.0,
            fill,
            Stroke::new(1.0_f32, BORDER),
            StrokeKind::Inside,
        );
        ui.painter().rect_filled(
            Rect::from_min_size(frame.min, vec2(3.0, frame.height())),
            egui::CornerRadius {
                nw: 6,
                sw: 6,
                ..Default::default()
            },
            ACCENT,
        );
        let text = frame.min + vec2(Self::PAD + 3.0, Self::PAD);
        ui.painter().galley(text, self.heading.clone(), TEXT);
        if let Some(body) = &self.body {
            ui.painter().galley(
                text + vec2(0.0, self.heading.size().y + Self::LINE),
                body.clone(),
                TEXT,
            );
        }
        let (channel, message) = self.target.as_ref()?;
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Link, true, "Open the forwarded message")
        });
        response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Open the forwarded message")
            .clicked()
            .then(|| Action::Original {
                channel: channel.clone(),
                message: message.clone(),
            })
    }

    #[cfg(test)]
    pub(super) fn rendered(&self) -> (String, Option<crate::forward::Key>) {
        let body = self
            .body
            .as_ref()
            .map(|body| format!("\n{}", body.text()))
            .unwrap_or_default();
        (
            format!("{}{body}", self.heading.text()),
            self.target.clone(),
        )
    }
}
