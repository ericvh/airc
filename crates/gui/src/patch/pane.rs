//! The patch review modal and its selected file.

use std::sync::Arc;

use egui::{
    Align, ComboBox, Context, FontId, Frame, Id, Label, Layout, Margin, Modal, Rect, RichText,
    ScrollArea, Sense, Stroke, TextStyle, Ui, pos2, vec2,
};

use crate::icons::{Control, Icon};
use crate::theme::{self, BACKGROUND, BORDER, ERROR, MUTED, SIDEBAR, TEXT, TOOLBAR, accent};

use super::parse::{File, Line};
use super::{Diff, Kind, LineNumbers, color, display, path, row_fill, summary};

pub(crate) struct Pane {
    pub serial: Option<u64>,
    pub result: Option<Result<Arc<Diff>, String>>,
    file: usize,
}

impl Pane {
    pub fn new(serial: Option<u64>, result: Option<Result<Arc<Diff>, String>>) -> Self {
        Self {
            serial,
            result,
            file: 0,
        }
    }

    pub fn show(&mut self, ctx: &Context) -> bool {
        let bounds = ctx.content_rect();
        let width = (bounds.width() - 58.0).clamp(170.0, 920.0);
        let frame = Frame::popup(&ctx.global_style())
            .fill(SIDEBAR)
            .stroke(Stroke::new(1.0, BORDER))
            .corner_radius(14)
            .inner_margin(Margin::same(16));

        Modal::new(Id::unique("unified-diff"))
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_width(width);
                let top = ui.cursor().top();
                let diff = self.result.as_ref().and_then(|result| result.as_ref().ok());
                header(ui, diff.map(|diff| diff.as_ref()), width);
                match self.result.as_ref() {
                    None => {
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("Loading patch…");
                        });
                    }
                    Some(Err(error)) => {
                        ui.add_space(8.0);
                        ui.colored_label(ERROR, error);
                    }
                    Some(Ok(diff)) => {
                        let diff = Arc::clone(diff);
                        ui.add_space(8.0);
                        let remaining = bounds.height() - (ui.cursor().top() - top) - 60.0;
                        self.files(ui, &diff, width, remaining.max(64.0));
                        if diff.truncated {
                            ui.label(theme::caption("The patch exceeds the preview limit."));
                        }
                    }
                }
            })
            .should_close()
    }

    fn files(&mut self, ui: &mut Ui, diff: &Diff, width: f32, available_height: f32) {
        let rows = diff
            .files
            .iter()
            .map(|file| file.lines.len())
            .max()
            .unwrap_or(0);
        let line_height = RowMetrics::height(ui);
        let wanted = (rows as f32 * line_height + 50.0).clamp(176.0, 460.0);
        let height = wanted.min(available_height);
        if width >= 600.0 && diff.files.len() > 1 {
            ui.horizontal_top(|ui| {
                let files_width = (width * 0.27).clamp(172.0, 238.0);
                ui.spacing_mut().item_spacing.x = 10.0;
                ui.allocate_ui_with_layout(
                    vec2(files_width, height),
                    Layout::top_down(Align::Min),
                    |ui| self.file_list(ui, diff, files_width, height),
                );
                let main_width = width - files_width - 10.0;
                ui.allocate_ui_with_layout(
                    vec2(main_width, height),
                    Layout::top_down(Align::Min),
                    |ui| file_panel(ui, &diff.files[self.file], self.file, main_width, height),
                );
            });
        } else {
            let top = ui.cursor().top();
            if diff.files.len() > 1 {
                self.file_picker(ui, diff);
            }
            let picker_height = ui.cursor().top() - top;
            file_panel(
                ui,
                &diff.files[self.file],
                self.file,
                width,
                (height - picker_height).max(52.0),
            );
        }
    }

    fn file_list(&mut self, ui: &mut Ui, diff: &Diff, width: f32, height: f32) {
        const MARGIN: i8 = 8;
        card(SIDEBAR)
            .inner_margin(Margin::same(MARGIN))
            .show(ui, |ui| {
                let inner = width - 2.0 * f32::from(MARGIN) - 2.0;
                ui.set_width(inner);
                ui.set_min_height(height - 2.0 * f32::from(MARGIN) - 2.0);
                ui.label(
                    RichText::new(format!("Files · {}", diff.files.len()))
                        .small()
                        .strong()
                        .color(MUTED),
                );
                ScrollArea::vertical()
                    .id_salt("patch-files")
                    .max_height((height - 45.0).max(25.0))
                    .auto_shrink([false, false])
                    .show_rows(ui, 30.0, diff.files.len(), |ui, visible| {
                        for index in visible {
                            let file = &diff.files[index];
                            let title = path(file);
                            if file_button(ui, &title, inner, self.file == index) {
                                self.file = index;
                            }
                        }
                    });
            });
    }

    fn file_picker(&mut self, ui: &mut Ui, diff: &Diff) {
        ComboBox::from_id_salt("patch-file-picker")
            .selected_text(path(&diff.files[self.file]))
            .width(ui.available_width())
            .truncate()
            .show_ui(ui, |ui| {
                for (index, file) in diff.files.iter().enumerate() {
                    ui.selectable_value(&mut self.file, index, path(file));
                }
            });
    }
}

fn header(ui: &mut Ui, diff: Option<&Diff>, width: f32) {
    let subject = diff.and_then(|diff| meta(diff, "Subject: "));
    let name = subject
        .as_deref()
        .map(|subject| subject.strip_prefix("[PATCH] ").unwrap_or(subject));
    let name = name.filter(|name| !name.is_empty()).unwrap_or("Patch");

    let (_, rect) = ui.allocate_space(vec2(width, 31.0));
    let close =
        Rect::from_center_size(pos2(rect.right() - 14.0, rect.center().y), vec2(28.0, 28.0));
    // The changed lines of the whole patch, before the close control.
    let mut title_width = (width - 40.0).max(0.0);
    if let Some(diff) = diff {
        let changes = ui
            .painter()
            .layout_job(summary(diff, FontId::proportional(14.0)));
        let size = changes.size();
        let left = close.left() - 12.0 - size.x;
        let middle = rect.center().y;
        Icon::Diff.paint(ui.painter(), pos2(left - 14.0, middle), 16.0, MUTED);
        ui.painter()
            .galley(pos2(left, middle - size.y * 0.5), changes, TEXT);
        title_width = (left - 34.0 - rect.left()).max(0.0);
    }
    let title = theme::single_line(
        ui,
        name,
        FontId::new(21.0, theme::bold_family()),
        TEXT,
        title_width,
    );
    ui.painter().galley(
        pos2(rect.left(), rect.center().y - title.size().y * 0.5),
        title,
        TEXT,
    );
    if Icon::Close
        .control(
            ui,
            close,
            Control {
                id: Id::unique("close-patch"),
                label: "Close patch",
                visible: true,
                selected: false,
            },
        )
        .clicked()
    {
        ui.close();
    }

    let Some(diff) = diff else { return };
    if !diff.metadata.is_empty() {
        let fields = [meta(diff, "From: "), meta(diff, "Date: ")];
        let detail = fields
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join("  ·  ");
        let line = if detail.is_empty() {
            "Patch metadata".to_owned()
        } else {
            format!("Patch metadata  ·  {detail}")
        };
        ui.add(Label::new(theme::caption(&line)).truncate())
            .on_hover_text(line);
    }
}

fn meta(diff: &Diff, prefix: &str) -> Option<String> {
    diff.metadata
        .iter()
        .find_map(|value| value.strip_prefix(prefix))
        .map(display)
}

fn card(fill: egui::Color32) -> Frame {
    Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(9)
}

fn file_button(ui: &mut Ui, title: &str, width: f32, selected: bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(width, 30.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, title));
    if selected || response.hovered() || response.has_focus() {
        let fill = if selected {
            theme::selected_fill()
        } else {
            theme::HOVER
        };
        ui.painter().rect_filled(rect, 6.0, fill);
    }
    if selected {
        let indicator = Rect::from_min_size(rect.left_top() + vec2(0.0, 6.0), vec2(2.0, 18.0));
        ui.painter()
            .rect_filled(indicator, 1.0, theme::on_selected());
    }
    let label = theme::single_line(ui, title, FontId::monospace(12.0), TEXT, width - 22.0);
    ui.painter().galley(
        pos2(rect.left() + 11.0, rect.center().y - label.size().y * 0.5),
        label,
        TEXT,
    );
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(title)
        .clicked()
}

fn file_panel(ui: &mut Ui, file: &File, index: usize, width: f32, height: f32) {
    card(BACKGROUND).show(ui, |ui| {
        let width = (width - 2.0).max(1.0);
        ui.set_width(width);
        ui.set_min_height(height - 2.0);
        ui.spacing_mut().item_spacing.y = 0.0;
        file_header(ui, file, width);
        if file.binary || file.lines.is_empty() {
            let label = if file.binary {
                "Binary patch"
            } else {
                "No line changes"
            };
            theme::panel(BACKGROUND, 12, 12).show(ui, |ui| ui.label(theme::caption(label)));
            return;
        }
        let rows = RowMetrics::new(ui);
        let numbers = LineNumbers::for_file(file);
        ScrollArea::both()
            .id_salt(("patch-lines", index))
            .max_height((height - 42.0).max(28.0))
            .auto_shrink([false, true])
            .show_rows(ui, rows.height, file.lines.len(), |ui, range| {
                for line in &file.lines[range] {
                    show_line(ui, line, language(file), numbers, &rows, width);
                }
            });
    });
}

fn file_header(ui: &mut Ui, file: &File, width: f32) {
    let (rect, response) = ui.allocate_exact_size(vec2(width, 39.0), Sense::hover());
    let radius = egui::CornerRadius {
        nw: 8,
        ne: 8,
        sw: 0,
        se: 0,
    };
    ui.painter().rect_filled(rect, radius, TOOLBAR);
    let middle = rect.center().y;
    let mut right = rect.right() - 12.0;
    for (count, sign, color) in [(file.removed, '−', ERROR), (file.added, '+', accent())] {
        let label =
            ui.painter()
                .layout_no_wrap(format!("{sign}{count}"), FontId::monospace(12.0), color);
        let size = label.size();
        ui.painter()
            .galley(pos2(right - size.x, middle - size.y * 0.5), label, color);
        right -= size.x + 10.0;
    }
    let left = rect.left() + 12.0;
    let title = path(file);
    let label = theme::single_line(
        ui,
        &title,
        FontId::monospace(14.0),
        TEXT,
        (right - left).max(0.0),
    );
    ui.painter()
        .galley(pos2(left, middle - label.size().y * 0.5), label, TEXT);
    response.on_hover_text(title);
}

fn language(file: &File) -> &str {
    let path = if file.new == "/dev/null" || file.new.is_empty() {
        &file.old
    } else {
        &file.new
    };
    path.rsplit_once('.')
        .map_or("", |(_, extension)| extension.trim_end_matches('"'))
}

struct RowMetrics {
    font: FontId,
    height: f32,
    baseline_from_center: f32,
}

impl RowMetrics {
    fn height(ui: &Ui) -> f32 {
        ui.text_style_height(&TextStyle::Monospace).ceil() + 8.0
    }

    fn new(ui: &Ui) -> Self {
        let font = TextStyle::Monospace.resolve(ui.style());
        let sample = ui.painter().layout_no_wrap("Hg".into(), font.clone(), TEXT);
        Self {
            font,
            height: Self::height(ui),
            // Use a single reference with an ascender and a descender so the
            // baseline stays fixed even when individual lines have different ink.
            baseline_from_center: baseline(&sample) - sample.mesh_bounds.center().y,
        }
    }
}

fn baseline(galley: &egui::Galley) -> f32 {
    galley
        .rows
        .first()
        .and_then(|row| row.glyphs.first().map(|glyph| row.pos.y + glyph.pos.y))
        .unwrap_or_else(|| galley.size().y * 0.5)
}

fn show_line(
    ui: &mut Ui,
    line: &Line,
    language: &str,
    numbers: LineNumbers,
    rows: &RowMetrics,
    width: f32,
) {
    let text = display(&line.text);
    let mut job = egui::text::LayoutJob::default();
    let style = egui::TextFormat::simple(rows.font.clone(), TEXT);
    job.append(
        &numbers.prefix(line),
        0.0,
        egui::TextFormat {
            color: color(line.kind),
            ..style.clone()
        },
    );
    let spans = matches!(line.kind, Kind::Add | Kind::Remove | Kind::Context)
        .then(|| crate::syntax::request(ui.ctx(), language, &text))
        .flatten()
        .and_then(|ticket| ticket.result()?.clone());
    if let Some(spans) = spans {
        for span in spans.iter() {
            job.append(
                &text[span.bytes.clone()],
                0.0,
                egui::TextFormat {
                    color: span.color,
                    ..style.clone()
                },
            );
        }
    } else {
        let baseline = if matches!(line.kind, Kind::Hunk | Kind::Note) {
            color(line.kind)
        } else {
            TEXT
        };
        job.append(
            &text,
            0.0,
            egui::TextFormat {
                color: baseline,
                ..style
            },
        );
    }
    let galley = ui.painter().layout_job(job);
    let size = galley.size();
    let (rect, _) =
        ui.allocate_exact_size(vec2(width.max(size.x + 24.0), rows.height), Sense::hover());
    let fill = row_fill(line.kind).unwrap_or(match line.kind {
        Kind::Hunk => SIDEBAR,
        _ => BACKGROUND,
    });
    ui.painter().rect_filled(rect, 0.0, fill);
    let start = pos2(
        rect.left() + 12.0,
        rect.center().y + rows.baseline_from_center - baseline(&galley),
    );
    ui.place(
        Rect::from_min_size(start, size),
        Label::new(galley).selectable(true),
    );
}

#[cfg(test)]
mod tests {
    use egui::{RawInput, Shape};

    use super::*;

    /// Writes the review dialog of a patch to a PNG: `AIRC_PATCH` names the
    /// file (default `airc-patch.png` in the temporary directory).
    ///
    /// ```sh
    /// cargo test -p airc-gui --lib patch_sample -- --ignored --nocapture
    /// ```
    #[test]
    #[ignore = "writes a PNG for visual inspection"]
    fn patch_sample() {
        let diff = super::super::parse(
            "From 0123456789 Mon Sep 17 00:00:00 2001\nFrom: Sender\n\
             Subject: [PATCH] Count the changed lines\n\
             --- a/src/one.rs\n+++ b/src/one.rs\n@@ -1,2 +1,3 @@\n\
             -let old = 1;\n+let new = 1;\n+let more = 2;\n keep();\n\
             --- a/src/two.rs\n+++ b/src/two.rs\n@@ -7 +7 @@\n-gone\n+here\n",
        )
        .unwrap();
        let diff = Arc::new(diff);
        let size = vec2(760.0, 360.0);
        let sheet = crate::icons::inspector::render(size, None, |ui| {
            // Capture the modal after its opening transition.
            ui.ctx().all_styles_mut(|style| style.animation_time = 0.0);
            ui.painter()
                .rect_filled(Rect::from_min_size(egui::Pos2::ZERO, size), 0., BACKGROUND);
            Pane::new(None, Some(Ok(Arc::clone(&diff)))).show(ui.ctx());
        });
        crate::visual_study::reference(
            &sheet,
            "AIRC_PATCH",
            "airc-patch.png",
            15,
            "Patch review",
            "Patch pane    /    File selection and line changes",
            "LAVENDER",
        );
    }

    #[test]
    fn diff_text_is_centered_and_uses_the_same_baseline_in_each_band() {
        let ctx = Context::default();
        theme::install(&ctx);
        let mut output = ctx.run_ui(RawInput::default(), |ui| {
            let rows = RowMetrics::new(ui);
            ui.spacing_mut().item_spacing.y = 0.0;
            let numbers = LineNumbers::new((9, 9));
            for (kind, old, new, text) in [
                (Kind::Remove, Some(1), None, "Hg"),
                (Kind::Add, None, Some(1), "HH"),
            ] {
                let line = Line {
                    kind,
                    old,
                    new,
                    text: text.into(),
                };
                show_line(ui, &line, "", numbers, &rows, 320.0);
            }
        });
        output.textures_delta.clear();
        let bands: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                Shape::Rect(shape)
                    if [Kind::Add, Kind::Remove]
                        .map(row_fill)
                        .contains(&Some(shape.fill)) =>
                {
                    Some(shape.rect)
                }
                _ => None,
            })
            .collect();
        let text: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                Shape::Text(shape)
                    if ["Hg", "HH"]
                        .iter()
                        .any(|sample| shape.galley.text().ends_with(sample)) =>
                {
                    Some(shape)
                }
                _ => None,
            })
            .collect();
        assert_eq!(bands.len(), 2);
        assert_eq!(text.len(), 2);
        assert_eq!(bands[0].bottom(), bands[1].top());
        let mut baselines = Vec::new();
        for (band, shape) in bands.iter().zip(text) {
            let ink = shape.galley.mesh_bounds.translate(shape.pos.to_vec2());
            assert!(ink.top() > band.top() && ink.bottom() < band.bottom());
            if shape.galley.text().ends_with("Hg") {
                assert!((ink.center().y - band.center().y).abs() <= 1.0);
            }
            baselines.push(shape.pos.y + baseline(&shape.galley) - band.center().y);
        }
        assert!((baselines[0] - baselines[1]).abs() <= 1.0);
    }
}
