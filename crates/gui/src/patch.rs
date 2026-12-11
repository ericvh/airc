//! Read-only unified diff preview for fenced blocks and verified attachments.

use egui::{Color32, FontId, TextFormat, text::LayoutJob};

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

const ADDED_ROW: Color32 = Color32::from_rgb(27, 45, 39);
const REMOVED_ROW: Color32 = Color32::from_rgb(54, 32, 39);

/// The shade behind a line the diff adds or removes.
pub(crate) fn row_fill(kind: Kind) -> Option<Color32> {
    match kind {
        Kind::Add => Some(ADDED_ROW),
        Kind::Remove => Some(REMOVED_ROW),
        _ => None,
    }
}

/// The lines of a file that the preview in a code panel shows.
pub(crate) fn preview(file: &parse::File) -> &[parse::Line] {
    const LINES: usize = 18;
    &file.lines[..file.lines.len().min(LINES)]
}

/// A diff on one line: the lines it adds, then the lines it removes, each
/// in the colour of such a line. Then the number of files when it changes
/// several, and whether the counts stop at the preview limit.
pub(crate) fn summary(diff: &Diff, font: FontId) -> LayoutJob {
    let (added, removed) = diff.changes();
    let mut job = LayoutJob::default();
    let mut write = |text: String, kind| {
        job.append(&text, 0.0, TextFormat::simple(font.clone(), color(kind)));
    };
    write(format!("+{added}"), Kind::Add);
    // A no-break space: the counts stay together where the line is cut.
    write(format!("\u{a0}−{removed}"), Kind::Remove);
    if diff.files.len() > 1 {
        write(format!("  ·  {} files", diff.files.len()), Kind::Note);
    }
    if diff.truncated {
        write("  ·  truncated".to_owned(), Kind::Note);
    }
    job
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

/// The path of a file of a diff: one path where both sides name the same
/// file, without the `a/` and `b/` that `git` puts before the two sides.
pub(crate) fn path(file: &parse::File) -> String {
    // Git quotes both operands for filenames that need escaping. Keep
    // that spelling while removing the synthetic prefixes.
    fn unquote(path: &str) -> (&str, bool) {
        path.strip_prefix('"')
            .and_then(|path| path.strip_suffix('"'))
            .map_or((path, false), |path| (path, true))
    }
    let (old, old_quoted) = unquote(&file.old);
    let (new, new_quoted) = unquote(&file.new);
    if old_quoted == new_quoted
        && let (Some(old), Some(new)) = (old.strip_prefix("a/"), new.strip_prefix("b/"))
        && old == new
    {
        let name = display(new);
        return if new_quoted {
            format!("\"{name}\"")
        } else {
            name
        };
    }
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
    fn unchanged_git_paths_are_shown_once_even_when_quoted() {
        let diff = parse(concat!(
            "diff --git \"a/a\\tb\" \"b/a\\tb\"\n",
            "--- \"a/a\\tb\"\n+++ \"b/a\\tb\"\n@@ -1 +1 @@\n-old\n+new\n",
        ))
        .unwrap();
        assert_eq!(path(&diff.files[0]), "\"a\\tb\"");
    }

    #[test]
    fn a_summary_counts_the_changed_lines_of_every_file() {
        let diff = parse(
            "--- a/one\n+++ b/one\n@@ -1,2 +1,3 @@\n-old\n+new\n+more\n keep\n\
             --- a/two\n+++ b/two\n@@ -1 +1 @@\n-gone\n+here\n",
        )
        .unwrap();
        assert_eq!(diff.changes(), (3, 2));
        let job = summary(&diff, FontId::monospace(12.0));
        assert_eq!(job.text, "+3\u{a0}−2  ·  2 files");
        let colors = job
            .sections
            .iter()
            .map(|section| section.format.color)
            .collect::<Vec<_>>();
        assert_eq!(
            colors,
            [color(Kind::Add), color(Kind::Remove), color(Kind::Note)]
        );

        let one = parse("--- a/one\n+++ b/one\n@@ -1 +1 @@\n-old\n+new\n").unwrap();
        assert_eq!(summary(&one, FontId::monospace(12.0)).text, "+1\u{a0}−1");
    }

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
