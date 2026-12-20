//! The progress bar of a checklist.

use std::sync::Arc;

use egui::{Galley, Rect, Ui, pos2, vec2};

use crate::markdown;
use crate::theme::{self, BORDER, MUTED};
use crate::typography::Typography;

pub(super) struct Progress {
    pub(super) label: Arc<Galley>,
    counts: markdown::ChecklistProgress,
    indent: f32,
    pub(super) height: f32,
}

impl Progress {
    pub(super) fn new(
        ui: &Ui,
        counts: markdown::ChecklistProgress,
        depth: usize,
        width: f32,
        typography: &Typography,
    ) -> Self {
        let mut label = format!("{} / {}", counts.done, counts.total);
        if counts.active != 0 {
            label.push_str(&format!(" · {} in progress", counts.active));
        }
        let font = typography.event(MUTED).font_id;
        let indent = (depth as f32 * font.size / 2.0).min(width * 0.25);
        Self {
            label: theme::single_line(ui, &label, font, MUTED, width - indent),
            counts,
            indent,
            height: typography.leading(),
        }
    }

    pub(super) fn show(&self, ui: &Ui, rect: Rect) {
        let left = rect.left() + self.indent;
        let label_size = self.label.size();
        let span = (rect.right() - left - label_size.x - 8.0).clamp(0.0, 90.0);
        if span > 0.0 {
            let bar = Rect::from_min_size(pos2(left, rect.center().y - 1.5), vec2(span, 3.0));
            let position = |items: usize| left + span * (items as f32 / self.counts.total as f32);
            let done = position(self.counts.done);
            let active = position(self.counts.done + self.counts.active);
            ui.painter().rect_filled(bar, 0.0, BORDER);
            ui.painter().rect_filled(bar.with_max_x(done), 0.0, MUTED);
            ui.painter().rect_filled(
                bar.with_min_x(done).with_max_x(active),
                0.0,
                theme::accent(),
            );
        }
        let label_left = left + if span > 0.0 { span + 8.0 } else { 0.0 };
        ui.painter().galley(
            pos2(label_left, rect.center().y - label_size.y / 2.0),
            self.label.clone(),
            MUTED,
        );
    }
}
