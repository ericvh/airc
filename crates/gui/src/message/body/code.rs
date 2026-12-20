//! Code panels: a fence's title, text, diff bands, and copy control.

use std::sync::Arc;

use egui::{Galley, Id, Label, Rect, ScrollArea, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2};

use crate::icons::{Control, FormatIcon, Icon};
use crate::markdown;
use crate::theme::{self, BORDER, MUTED, SURFACE, TEXT};
use crate::typography::Typography;

use super::{CONTROL, HEADER, PADDING};

pub(super) struct CodePanel {
    pub(super) galley: Arc<Galley>,
    title: Arc<Galley>,
    text: String,
    diff: Option<Arc<crate::patch::Diff>>,
    /// For a diff, the rows of the lines it adds and removes: where each is
    /// in the galley, from top to bottom, and its shade.
    pub(super) bands: Vec<(egui::Rangef, egui::Color32)>,
}

impl CodePanel {
    pub(super) fn height(&self, max_fence_height: f32) -> f32 {
        let text_height = self.galley.size().y;
        // Keep one line usable when the pane is too short to fit the header
        // and text within one third of its height.
        let first_line = self
            .galley
            .rows
            .first()
            .map_or(0.0, |row| row.rect().height());
        let chrome = HEADER + PADDING;
        (chrome + text_height).min(max_fence_height.max(chrome + first_line))
    }

    /// The shade of each row of a line a diff adds or removes, for the
    /// galley of a diff's preview: its first line is the file's name, and
    /// a line that wraps has several rows.
    fn bands(galley: &Galley, diff: &crate::patch::Diff) -> Vec<(egui::Rangef, egui::Color32)> {
        let lines = crate::patch::preview(&diff.files[0]);
        let mut line = 0_usize;
        let mut bands = Vec::new();
        for row in &galley.rows {
            let fill = line
                .checked_sub(1)
                .and_then(|index| lines.get(index))
                .and_then(|line| crate::patch::row_fill(line.kind));
            if let Some(fill) = fill {
                let top = row.pos.y;
                bands.push((egui::Rangef::new(top, top + row.rect().height()), fill));
            }
            line += usize::from(row.ends_with_newline);
        }
        bands
    }

    /// Paints the bands across the panel, inside its border, for a galley
    /// whose top is at `top`.
    fn show_bands(&self, painter: &egui::Painter, panel: Rect, top: f32) {
        for (rows, fill) in &self.bands {
            let band =
                Rect::from_x_y_ranges(panel.x_range().shrink(1.0), rows.min + top..=rows.max + top);
            painter.rect_filled(band, 0.0, *fill);
        }
    }

    fn show_text(&self, ui: &mut Ui, id: Id, panel: Rect) {
        let top = panel.min + vec2(PADDING, HEADER);
        let label = Label::new(self.galley.clone()).selectable(true);
        let chrome = HEADER + PADDING;
        if panel.height() >= chrome + self.galley.size().y {
            self.show_bands(ui.painter(), panel, top.y);
            ui.push_id(id, |ui| {
                ui.put(Rect::from_min_size(top, self.galley.size()), label);
            });
            return;
        }

        // Leave the right padding available to the floating scrollbar. The
        // viewport starts at the panel's left side, so that the bands of a
        // diff reach it; the text keeps its padding.
        let text_height = panel.height() - chrome;
        let rect = Rect::from_min_max(
            pos2(panel.left() + 1.0, top.y),
            pos2(panel.right() - 1.0, top.y + text_height),
        );
        if ui.is_rect_visible(rect) {
            let mut viewport = ui.new_child(UiBuilder::new().id_salt(id).max_rect(rect));
            viewport.set_clip_rect(rect.intersect(ui.clip_rect()));
            viewport.style_mut().spacing.scroll.dormant_handle_opacity = 0.35;
            ScrollArea::vertical()
                .max_height(text_height)
                .min_scrolled_height(0.0)
                .auto_shrink([false, false])
                .show(&mut viewport, |ui| {
                    let start = ui.cursor().top();
                    self.show_bands(ui.painter(), panel, start);
                    ui.put(
                        Rect::from_min_size(pos2(top.x, start), self.galley.size()),
                        label,
                    );
                });
        }
    }

    pub(super) fn new(
        ui: &Ui,
        galley: Arc<Galley>,
        code: markdown::Code,
        width: f32,
        typography: &Typography,
    ) -> Self {
        let controls = if code.diff.is_some() { 2.0 } else { 1.0 };
        let font = egui::FontId::new(typography.label_size() + 1.0, theme::bold_family());
        let room = (width - 2.0 * PADDING - controls * CONTROL - 24.0).max(0.0);
        // A diff is titled by its changed lines, other code by its language.
        let title = match &code.diff {
            Some(diff) => {
                let mut job = crate::patch::summary(diff, font);
                job.wrap.max_width = room.max(1.0);
                job.wrap.max_rows = 1;
                job.wrap.break_anywhere = true;
                ui.painter().layout_job(job)
            }
            None => theme::single_line(ui, &code.language, font, TEXT, room),
        };
        let bands = code
            .diff
            .as_ref()
            .map_or_else(Vec::new, |diff| Self::bands(&galley, diff));
        Self {
            galley,
            title,
            text: code.text,
            diff: code.diff,
            bands,
        }
    }

    pub(super) fn show(
        &self,
        ui: &mut Ui,
        id: Id,
        rect: Rect,
        message: &str,
    ) -> Option<Arc<crate::patch::Diff>> {
        let patch = self.show_frame(ui, id, rect, message);
        self.show_text(ui, id, rect);
        patch
    }

    fn show_frame(
        &self,
        ui: &Ui,
        id: Id,
        rect: Rect,
        _message: &str,
    ) -> Option<Arc<crate::patch::Diff>> {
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
            let icon = if self.diff.is_some() {
                Icon::Diff
            } else {
                Icon::Formatting(FormatIcon::Code)
            };
            icon.paint(ui.painter(), pos2(x + 8.0, middle), 16.0, MUTED);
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
