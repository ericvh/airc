//! Select one-based rows before doing any highlighting or wrapping.

use crate::{syntax, theme, typography::Typography};
use egui::{RichText, Ui, text::LayoutJob};

struct Lines {
    text: String,
    rows: Vec<(usize, std::ops::Range<usize>)>,
    truncated: bool,
}

fn select(file: &str, first: usize, last: usize, expanded: bool) -> Result<Lines, &'static str> {
    if file.len() > 512 * 1024 || file.contains('\0') {
        return Err("Binary or oversized file.");
    }
    let mut lines = Lines {
        text: String::new(),
        rows: vec![],
        truncated: false,
    };
    let mut count = 0;
    let mut budget = 16 * 1024;
    let limit = if expanded { 194 } else { 12 };
    let long = last - first + 1 > limit;
    for (index, raw) in file.lines().enumerate().take(last + 3) {
        count = index + 1;
        if count + 3 < first || (long && count >= first + limit / 2 && count <= last - limit / 2) {
            continue;
        }
        let mut text = theme::literal(&raw[..raw.floor_char_boundary(1024.min(raw.len()))], true);
        if text.len() > 1024 || raw.len() > 1024 {
            text.truncate(text.floor_char_boundary(1021.min(text.len())));
            text.push('…');
        }
        if text.len() + 1 > budget {
            lines.truncated = true;
            continue;
        }
        budget -= text.len() + 1;
        let start = lines.text.len();
        lines.text.push_str(&text);
        lines.rows.push((count, start..lines.text.len()));
        lines.text.push('\n');
    }
    if last > count {
        return Err("The cited range is outside this file.");
    }
    Ok(lines)
}

pub(super) fn show(
    ui: &mut Ui,
    path: &str,
    file: &str,
    first: usize,
    last: usize,
) -> Result<(), &'static str> {
    let id = ui.scope_id().with((path, first, last));
    let expanded = ui.ctx().data(|d| d.get_temp(id)).unwrap_or(false);
    let lines = select(file, first, last, expanded)?;
    let language = path.rsplit_once('.').map_or("", |(_, ext)| ext);
    let ticket = syntax::request(ui.ctx(), language, &lines.text);
    let spans = ticket
        .as_ref()
        .and_then(syntax::Ticket::result)
        .and_then(Option::as_deref);
    let typography = Typography::get(ui.ctx());
    let mut previous = 0;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.;
        for (number, range) in lines.rows {
            if previous != 0 && number > previous + 1 {
                ui.label(theme::caption(format!(
                    "… {} lines omitted",
                    number - previous - 1
                )));
            }
            previous = number;
            let selected = (first..=last).contains(&number);
            let mut job = LayoutJob::default();
            if let Some(spans) = spans {
                let from = spans.partition_point(|s| s.bytes.end <= range.start);
                for span in spans[from..]
                    .iter()
                    .take_while(|s| s.bytes.start < range.end)
                {
                    let overlap = span.bytes.start.max(range.start)..span.bytes.end.min(range.end);
                    job.append(&lines.text[overlap], 0., typography.code(span.color));
                }
            } else {
                job.append(&lines.text[range], 0., typography.code(theme::TEXT));
            }
            let fill = if selected {
                theme::selected_fill()
            } else {
                theme::BACKGROUND
            };
            egui::Frame::new().fill(fill).show(ui, |ui| {
                let width = ui.available_width();
                ui.set_min_width(width);
                ui.horizontal_top(|ui| {
                    let color = if selected {
                        theme::accent()
                    } else {
                        theme::MUTED
                    };
                    ui.add_sized(
                        [54., typography.leading()],
                        egui::Label::new(
                            RichText::new(number.to_string()).monospace().color(color),
                        )
                        .selectable(false),
                    );
                    ui.add(egui::Label::new(job).selectable(true).wrap());
                });
                if selected {
                    let rect = ui.min_rect();
                    ui.painter().rect_filled(
                        rect.with_max_x(rect.left() + 2.),
                        0.,
                        theme::accent(),
                    );
                }
            });
        }
    });
    if lines.truncated {
        ui.label(theme::caption("Excerpt truncated at 16 KiB"));
    }
    if last - first >= 12
        && ui
            .link(if expanded {
                "Show less"
            } else {
                "Show more lines"
            })
            .clicked()
    {
        ui.ctx().data_mut(|d| d.insert_temp(id, !expanded));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_cited_rows_and_context_are_selected() {
        let file = (1..=250)
            .map(|n| n.to_string())
            .collect::<Vec<_>>()
            .join("\n");
        let rows = |first, last, expanded| {
            select(&file, first, last, expanded)
                .unwrap()
                .rows
                .into_iter()
                .map(|(n, _)| n)
                .collect::<Vec<_>>()
        };
        assert_eq!(rows(1, 1, false), [1, 2, 3, 4]);
        assert_eq!(rows(250, 250, false), [247, 248, 249, 250]);
        assert_eq!(
            rows(40, 60, false),
            (37..46).chain(55..64).collect::<Vec<_>>()
        );
        assert_eq!(rows(40, 60, true), (37..64).collect::<Vec<_>>());
        assert_eq!(rows(4, 247, true).len(), 200);
        assert!(select(&file, 250, 251, false).is_err());
        assert!(select("binary\0", 1, 1, false).is_err());
        let long = select(&"🐈".repeat(500), 1, 1, false).unwrap();
        assert!(long.text.ends_with("…\n") && long.text.len() <= 1025);
    }
}
