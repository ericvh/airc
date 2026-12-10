//! Read-only unified diff preview for fenced blocks and verified attachments.

use egui::Color32;

mod pane;
mod parse;
pub(crate) use pane::Pane;
pub(crate) use parse::{Diff, Kind, MAX_BYTES, parse};

pub(crate) fn color(kind: Kind) -> Color32 {
    use crate::theme::{ERROR, MUTED, TEXT, WARNING, accent};
    match kind {
        Kind::Add => accent(),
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

    /// Columns wide enough for every line number of `file`.
    pub(crate) fn for_file(file: &parse::File) -> Self {
        Self::new(file.max_numbers)
    }

    /// Columns wide enough for the line numbers of `lines`.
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
