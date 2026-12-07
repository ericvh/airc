//! Read-only unified diff preview for fenced blocks and verified attachments.

use std::sync::Arc;

use egui::{Color32, Context, Id, Modal, ScrollArea, TextStyle, Ui};

mod parse;
pub(crate) use parse::{Diff, Kind, MAX_BYTES, parse};

pub(crate) struct Pane {
    pub serial: Option<u64>,
    pub result: Option<Result<Arc<Diff>, String>>,
    shown: usize,
}

impl Pane {
    pub fn new(serial: Option<u64>, result: Option<Result<Arc<Diff>, String>>) -> Self {
        Self {
            serial,
            result,
            shown: 6,
        }
    }

    pub fn show(&mut self, ctx: &Context) -> bool {
        let result = Modal::new(Id::unique("unified-diff")).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 92.0).clamp(310.0, 940.0));
            ui.horizontal(|ui| {
                ui.heading("Patch");
                if ui.button("Close").clicked() {
                    ui.close();
                }
            });
            match &self.result {
                None => {
                    ui.spinner();
                }
                Some(Err(error)) => {
                    ui.colored_label(crate::theme::ERROR, error);
                }
                Some(Ok(diff)) => {
                    let diff = Arc::clone(diff);
                    self.show_diff(ui, &diff);
                }
            }
        });
        result.should_close()
    }

    fn show_diff(&mut self, ui: &mut Ui, diff: &Diff) {
        let limit = (ui.ctx().content_rect().height() * 0.68).max(150.0);
        ScrollArea::vertical().max_height(limit).show(ui, |ui| {
            if !diff.metadata.is_empty() {
                ui.label(crate::theme::caption("Metadata claimed by the patch"));
            }
            for value in &diff.metadata {
                ui.label(crate::theme::caption(display(value)));
            }
            for (index, file) in diff.files.iter().take(self.shown).enumerate() {
                egui::CollapsingHeader::new(path(file))
                    .id_salt(index)
                    .default_open(index == 0)
                    .show(ui, |ui| {
                        if file.binary {
                            ui.label("Binary patch");
                        } else {
                            let height = ui.text_style_height(&TextStyle::Monospace);
                            let numbers = LineNumbers::new(file.max_numbers);
                            ScrollArea::both()
                                .id_salt(index)
                                .max_height(370.0)
                                .show_rows(ui, height, file.lines.len(), |ui, range| {
                                    for line in &file.lines[range] {
                                        show_line(ui, line, language(file), numbers);
                                    }
                                });
                        }
                    });
            }
            if self.shown < diff.files.len() && ui.button("Show more files").clicked() {
                self.shown += 6;
            }
            if diff.truncated {
                ui.label(crate::theme::caption(
                    "The patch exceeds the preview limit.",
                ));
            }
        });
    }
}

fn language(file: &parse::File) -> &str {
    let path = if file.new == "/dev/null" || file.new.is_empty() {
        &file.old
    } else {
        &file.new
    };
    path.rsplit_once('.')
        .map_or("", |(_, extension)| extension.trim_end_matches('"'))
}

fn show_line(ui: &mut Ui, line: &parse::Line, language: &str, numbers: LineNumbers) {
    let text = display(&line.text);
    let foreground = color(line.kind);
    let font = TextStyle::Monospace.resolve(ui.style());
    let mut job = egui::text::LayoutJob::default();
    let style = egui::TextFormat::simple(font, foreground);
    job.append(&numbers.prefix(line), 0.0, style.clone());
    let spans = matches!(line.kind, Kind::Add | Kind::Remove | Kind::Context)
        .then(|| crate::syntax::request(ui.ctx(), language, &text))
        .flatten()
        .and_then(|ticket| ticket.result()?.as_ref().cloned());
    if let Some(spans) = spans {
        for span in spans.iter() {
            job.append(
                &text[span.bytes.clone()],
                0.0,
                egui::TextFormat {
                    color: if span.color == crate::theme::TEXT {
                        foreground
                    } else {
                        span.color
                    },
                    ..style.clone()
                },
            );
        }
    } else {
        job.append(&text, 0.0, style);
    }
    ui.add(egui::Label::new(job).extend());
}

pub(crate) fn color(kind: Kind) -> Color32 {
    use crate::theme::{ACCENT, ERROR, MUTED, TEXT, WARNING};
    match kind {
        Kind::Add => ACCENT,
        Kind::Remove => ERROR,
        Kind::Hunk => WARNING,
        Kind::Context => TEXT,
        Kind::Note => MUTED,
    }
}

#[derive(Clone, Copy)]
pub(crate) struct LineNumbers {
    old_width: usize,
    new_width: usize,
}

impl LineNumbers {
    fn new((old, new): (u32, u32)) -> Self {
        let width = |number: u32| number.checked_ilog10().unwrap_or_default() as usize + 1;
        Self {
            old_width: width(old),
            new_width: width(new),
        }
    }

    pub(crate) fn for_preview(lines: &[parse::Line]) -> Self {
        Self::new(
            lines
                .iter()
                .fold((0, 0), |numbers, line| line.include_numbers(numbers)),
        )
    }

    pub(crate) fn prefix(self, line: &parse::Line) -> String {
        let old_width = self.old_width;
        let new_width = self.new_width;
        let old = line.old.map_or_else(String::new, |line| line.to_string());
        let new = line.new.map_or_else(String::new, |line| line.to_string());
        let sign = match line.kind {
            Kind::Add => '+',
            Kind::Remove => '-',
            _ => ' ',
        };
        format!("{old:>old_width$} {new:>new_width$} {sign} ")
    }
}

pub(crate) fn display(text: &str) -> String {
    const DISPLAY_CHARS: usize = 1_024;
    let end = text
        .char_indices()
        .nth(DISPLAY_CHARS)
        .map_or(text.len(), |(index, _)| index);
    let mut excerpt = crate::theme::literal(&text[..end].replace('\t', "␉"), false);
    if end < text.len() {
        excerpt.push('…');
    }
    excerpt
}

pub(crate) fn path(file: &parse::File) -> String {
    if file.old.is_empty() || file.old == file.new {
        display(&file.new)
    } else if file.new.is_empty() {
        display(&file.old)
    } else {
        format!("{} → {}", display(&file.old), display(&file.new))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn number_columns_fit_the_visible_range_and_align_the_signs() {
        let diff = parse(
            "--- a/file\n+++ b/file\n@@ -2,2 +4,2 @@\n-old\n+new\n keep\n\
             @@ -4294967295 +123456 @@\n-late old\n+late new\n",
        )
        .unwrap();
        let file = &diff.files[0];
        let preview = LineNumbers::for_preview(&file.lines[..4]);
        assert_eq!(preview.prefix(&file.lines[1]), "2   - ");
        assert_eq!(preview.prefix(&file.lines[2]), "  4 + ");
        assert_eq!(preview.prefix(&file.lines[3]), "3 5   ");
        assert_eq!(file.max_numbers, (u32::MAX, 123_456));

        let full = LineNumbers::new(file.max_numbers);
        let old = full.prefix(&file.lines[5]);
        let new = full.prefix(&file.lines[6]);
        assert!(old.starts_with("4294967295 "));
        assert_eq!(&new[11..17], "123456");
        assert_eq!((old.find('-'), new.find('+')), (Some(18), Some(18)));
    }
}
