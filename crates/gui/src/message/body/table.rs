//! Measures tables before their message rows are positioned in the timeline.

use egui::{Align, Id, Pos2, Rect, ScrollArea, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2};
use pulldown_cmark::Alignment;

use super::Text;
use crate::markdown;
use crate::theme::{BORDER, MESSAGE_HOVER, SURFACE};

const HORIZONTAL_PADDING: f32 = 10.0;
const VERTICAL_PADDING: f32 = 5.0;

pub(super) struct Table {
    columns: Vec<f32>,
    rows: Vec<Row>,
    width: f32,
    height: f32,
    scrollbar: f32,
}

struct Row {
    cells: Vec<Text>,
    top: f32,
    height: f32,
}

impl Table {
    pub(super) fn new(ui: &Ui, table: markdown::Table, width: f32, leading: f32) -> Self {
        let min_column = leading * 2.0 + 2.0 * HORIZONTAL_PADDING;
        let mut columns = vec![min_column; table.alignments.len()];
        for row in &table.rows {
            for (cell, column) in row.iter().zip(&mut columns) {
                if !cell.job.text.is_empty() {
                    let mut job = cell.job.clone();
                    job.wrap.max_width = f32::INFINITY;
                    let natural_width = ui.painter().layout_job(job).size().x;
                    *column = column.max(natural_width.ceil() + 2.0 * HORIZONTAL_PADDING);
                }
            }
        }

        // Shrink the columns toward a legible minimum before scrolling.
        let minimum = min_column * columns.len() as f32;
        let natural = columns.iter().sum::<f32>();
        if natural > width && natural > minimum {
            let fraction = (width - minimum).max(0.0) / (natural - minimum);
            for column in &mut columns {
                *column = min_column + (*column - min_column) * fraction;
            }
        }
        let table_width = columns.iter().sum::<f32>();
        let scrollbar = if table_width > width + 0.5 {
            let style = &ui.spacing().scroll;
            style.bar_width + style.bar_inner_margin + style.bar_outer_margin
        } else {
            0.0
        };

        let mut height = 0.0;
        let rows = table
            .rows
            .into_iter()
            .map(|row| {
                let mut row_height = leading;
                let cells = row
                    .into_iter()
                    .zip(columns.iter().zip(&table.alignments))
                    .map(|(mut cell, (&width, alignment))| {
                        cell.job.wrap.max_width = width - 2.0 * HORIZONTAL_PADDING;
                        cell.job.halign = match alignment {
                            Alignment::None | Alignment::Left => Align::LEFT,
                            Alignment::Center => Align::Center,
                            Alignment::Right => Align::RIGHT,
                        };
                        let cell = Text::new(ui, cell);
                        row_height = row_height.max(cell.galley.size().y);
                        cell
                    })
                    .collect();
                row_height += 2.0 * VERTICAL_PADDING;
                let row = Row {
                    cells,
                    top: height,
                    height: row_height,
                };
                height += row_height;
                row
            })
            .collect();
        Self {
            columns,
            rows,
            width: table_width,
            height,
            scrollbar,
        }
    }

    pub(super) fn height(&self) -> f32 {
        self.height + self.scrollbar
    }

    pub(super) fn show(&self, ui: &mut Ui, id: Id, rect: Rect) {
        if self.scrollbar == 0.0 {
            self.paint(ui, id, rect.min);
            return;
        }
        let mut viewport = ui.new_child(UiBuilder::new().id_salt(id).max_rect(rect));
        viewport.set_clip_rect(rect.intersect(ui.clip_rect()));
        ScrollArea::horizontal()
            .max_width(rect.width())
            .min_scrolled_width(0.0)
            .auto_shrink([false, false])
            .show(&mut viewport, |ui| {
                let top = ui.cursor().min;
                ui.set_min_size(vec2(self.width, self.height));
                self.paint(ui, id, top);
            });
    }

    fn paint(&self, ui: &mut Ui, id: Id, top: Pos2) {
        let bounds = Rect::from_min_size(top, vec2(self.width, self.height));
        let stroke = Stroke::new(1.0, BORDER);
        for (index, row) in self.rows.iter().enumerate() {
            let row_top = top + vec2(0.0, row.top);
            let rect = Rect::from_min_size(row_top, vec2(self.width, row.height));
            if !ui.is_rect_visible(rect) {
                continue;
            }
            if index == 0 {
                ui.painter().rect_filled(rect, 0, SURFACE);
            } else if index % 2 == 0 {
                ui.painter().rect_filled(rect, 0, MESSAGE_HOVER);
            }
            if index > 0 {
                ui.painter().hline(rect.x_range(), rect.top(), stroke);
            }
            let mut left = rect.left();
            for (column, (cell, &width)) in row.cells.iter().zip(&self.columns).enumerate() {
                let area = Rect::from_min_size(pos2(left, rect.top()), vec2(width, row.height));
                if !cell.galley.is_empty() && ui.is_rect_visible(area) {
                    let inner = area.shrink2(vec2(HORIZONTAL_PADDING, VERTICAL_PADDING));
                    let x = cell
                        .galley
                        .job
                        .halign
                        .align_size_within_range(cell.galley.size().x, inner.x_range());
                    cell.show(ui, id.with((index, column)), pos2(x.min, inner.top()));
                }
                left += width;
            }
        }
        let mut left = bounds.left();
        for width in self
            .columns
            .iter()
            .take(self.columns.len().saturating_sub(1))
        {
            left += width;
            ui.painter().vline(left, bounds.y_range(), stroke);
        }
        ui.painter()
            .rect_stroke(bounds, 0, stroke, StrokeKind::Inside);
    }
}

#[cfg(test)]
mod tests {
    use egui::{
        Context, Event, Modifiers, MouseWheelSource, MouseWheelUnit, RawInput, Shape, TouchPhase,
    };

    use super::*;
    use crate::typography::Typography;

    #[test]
    fn a_wide_table_scrolls_to_the_last_column() {
        let ctx = Context::default();
        crate::theme::install(&ctx);
        let typography = Typography::default();
        let source = "| One | Two | Three | Four | Last |\n| --- | --- | --- | --- | --- |\n";
        let width = 140.0;
        let mut table = None;
        let mut draw = |events| {
            let mut output = ctx.run_ui(
                RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    let table = table.get_or_insert_with(|| {
                        let mut layout = markdown::layout_message(
                            &ctx,
                            None,
                            None,
                            source,
                            width,
                            &typography,
                            &[],
                        );
                        let Some(markdown::Part::Table(table)) = layout.parts.pop() else {
                            panic!("expected a Markdown table");
                        };
                        Table::new(ui, table, width, typography.leading())
                    });
                    let rect = Rect::from_min_size(pos2(12.0, 12.0), vec2(width, table.height()));
                    table.show(ui, Id::unique("wide-table"), rect);
                },
            );
            output.textures_delta.clear();
            output.shapes.iter().any(
                |shape| matches!(&shape.shape, Shape::Text(text) if text.galley.text() == "Last"),
            )
        };
        assert!(!draw(Vec::new()));
        draw(vec![
            Event::PointerMoved(pos2(45.0, 20.0)),
            Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta: vec2(-400.0, 0.0),
                phase: TouchPhase::Move,
                source: MouseWheelSource::Trackpad,
                modifiers: Modifiers::NONE,
            },
        ]);
        assert!((0..12).any(|_| draw(Vec::new())));
    }
}
