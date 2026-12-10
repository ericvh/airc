//! Parser for the displayable subset of unified diffs.

pub(crate) const MAX_BYTES: usize = 4 * 1024 * 1024;
const MAX_FILES: usize = 2_000;
const MAX_LINES: usize = 100_000;

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Diff {
    pub metadata: Vec<String>,
    pub files: Vec<File>,
    pub truncated: bool,
}

impl Diff {
    /// The lines its files add and remove.
    pub(crate) fn changes(&self) -> (usize, usize) {
        self.files.iter().fold((0, 0), |(added, removed), file| {
            (added + file.added, removed + file.removed)
        })
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct File {
    pub old: String,
    pub new: String,
    pub binary: bool,
    pub lines: Vec<Line>,
    pub max_numbers: (u32, u32),
    pub added: usize,
    pub removed: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Line {
    pub kind: Kind,
    pub old: Option<u32>,
    pub new: Option<u32>,
    pub text: String,
}

impl Line {
    pub(super) fn include_numbers(&self, (old, new): (u32, u32)) -> (u32, u32) {
        (
            old.max(self.old.unwrap_or_default()),
            new.max(self.new.unwrap_or_default()),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Hunk,
    Context,
    Add,
    Remove,
    Note,
}

struct Range {
    next: u32,
    left: u32,
}

impl Range {
    fn take(&mut self) -> Option<u32> {
        self.left = self.left.checked_sub(1)?;
        let number = self.next;
        self.next = self.next.saturating_add(1);
        Some(number)
    }
}

fn range(field: &str, sign: char) -> Option<Range> {
    let field = field.strip_prefix(sign)?;
    let (start, count) = field.split_once(',').unwrap_or((field, "1"));
    let next: u32 = start.parse().ok()?;
    let left: u32 = count.parse().ok()?;
    if left > 0 {
        next.checked_add(left - 1)?;
        if next == 0 {
            return None;
        }
    }
    Some(Range { next, left })
}

fn hunk(line: &str) -> Option<(Range, Range)> {
    let mut parts = line.split_ascii_whitespace();
    if parts.next()? != "@@" {
        return None;
    }
    let old = range(parts.next()?, '-')?;
    let new = range(parts.next()?, '+')?;
    (parts.next()? == "@@").then_some((old, new))
}

fn path(header: &str) -> String {
    // GNU diff can append a timestamp after a tab. A Git C-quoted path
    // is kept as written. It is only shown to the reader.
    header.split('\t').next().unwrap_or(header).to_owned()
}

fn git_paths(names: &str) -> (&str, &str) {
    if let Some(operand) = names.strip_prefix('"') {
        let mut escaped = false;
        for (index, ch) in operand.char_indices() {
            if ch == '"' && !escaped {
                let closing = index + 2;
                if let Some(rest) = names[closing..].strip_prefix(' ') {
                    return (&names[..closing], rest);
                }
                break;
            }
            escaped = ch == '\\' && !escaped;
        }
    }
    names
        .rfind(" b/")
        .or_else(|| names.rfind(" \"b/"))
        .map_or((names, ""), |space| (&names[..space], &names[space + 1..]))
}

pub(crate) fn parse(text: &str) -> Option<Diff> {
    if text.len() > MAX_BYTES || text.contains('\0') {
        return None;
    }
    let mut input = text
        .lines()
        .skip_while(|line| line.trim().is_empty())
        .peekable();
    let first = input.peek()?;
    if !["diff --git ", "--- ", "From "]
        .iter()
        .any(|prefix| first.starts_with(prefix))
    {
        return None;
    }
    let mut diff = Diff {
        metadata: Vec::new(),
        files: Vec::new(),
        truncated: false,
    };
    let mut state: Option<(Range, Range)> = None;
    let mut line_count = 0;
    let mut recognized = false;

    while let Some(line) = input.next() {
        line_count += 1;
        if line_count > MAX_LINES {
            diff.truncated = true;
            break;
        }
        if line == "\\ No newline at end of file"
            && state.is_some()
            && let Some(file) = diff.files.last_mut()
        {
            file.lines.push(Line {
                kind: Kind::Note,
                old: None,
                new: None,
                text: line.to_owned(),
            });
            continue;
        }
        if let Some((old, new)) = &mut state
            && (old.left > 0 || new.left > 0)
            && let Some(file) = diff.files.last_mut()
        {
            let parsed = match line.as_bytes().first() {
                Some(b'+') if new.left > 0 => Some((Kind::Add, None, new.take())),
                Some(b'-') if old.left > 0 => Some((Kind::Remove, old.take(), None)),
                Some(b' ') if old.left > 0 && new.left > 0 => {
                    Some((Kind::Context, old.take(), new.take()))
                }
                _ => None,
            };
            if let Some((kind, old, new)) = parsed {
                let line = Line {
                    kind,
                    old,
                    new,
                    text: line[1..].to_owned(),
                };
                file.max_numbers = line.include_numbers(file.max_numbers);
                file.added += usize::from(kind == Kind::Add);
                file.removed += usize::from(kind == Kind::Remove);
                file.lines.push(line);
                continue;
            }
            return None;
        }
        if let Some(names) = line.strip_prefix("diff --git ") {
            if diff.files.len() == MAX_FILES {
                diff.truncated = true;
                break;
            }
            let (old, new) = git_paths(names);
            diff.files.push(File {
                old: old.to_owned(),
                new: new.to_owned(),
                ..File::default()
            });
            state = None;
            recognized = true;
        } else if let Some(old) = line.strip_prefix("--- ")
            && let Some(new) = input.peek().and_then(|line| line.strip_prefix("+++ "))
        {
            let file = if let Some(last) = diff
                .files
                .last_mut()
                .filter(|file| file.lines.is_empty() && !file.binary)
            {
                last
            } else {
                if diff.files.len() == MAX_FILES {
                    diff.truncated = true;
                    break;
                }
                diff.files.push(File::default());
                diff.files.last_mut().expect("file just added")
            };
            file.old = path(old);
            file.new = path(new);
            input.next();
            line_count += 1;
            state = None;
        } else if let Some(file) = diff.files.last_mut().filter(|file| !file.binary) {
            if let Some(ranges) = hunk(line) {
                recognized = true;
                state = Some(ranges);
                file.lines.push(Line {
                    kind: Kind::Hunk,
                    old: None,
                    new: None,
                    text: line.to_owned(),
                });
            } else if line == "GIT binary patch"
                || line.starts_with("Binary files ") && line.ends_with(" differ")
            {
                file.binary = true;
                recognized = true;
            } else if let Some(old) = line
                .strip_prefix("rename from ")
                .or_else(|| line.strip_prefix("copy from "))
            {
                old.clone_into(&mut file.old);
            } else if let Some(new) = line
                .strip_prefix("rename to ")
                .or_else(|| line.strip_prefix("copy to "))
            {
                new.clone_into(&mut file.new);
            } else if line == "-- " {
                break;
            } else if state.is_some() && matches!(line.as_bytes().first(), Some(b'+' | b'-' | b' '))
            {
                return None;
            }
        } else if diff.files.is_empty()
            && diff.metadata.len() < 3
            && ["From: ", "Date: ", "Subject: "]
                .iter()
                .any(|prefix| line.starts_with(prefix))
        {
            diff.metadata.push(line.to_owned());
        }
    }
    let complete = state.is_none_or(|(old, new)| old.left == 0 && new.left == 0);
    (recognized && !diff.files.is_empty() && (complete || diff.truncated)).then_some(diff)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_hunks_without_confusing_changed_headers_with_paths() {
        let diff = parse("From 0123456789 Mon Sep 17 00:00:00 2001\nFrom: Sender\nSubject: [PATCH] Change\n--- a/a\n+++ b/a\n@@ -2,2 +4,2 @@\n---- old\n++++ new\n keep\n\\ No newline at end of file\n").unwrap();
        let file = &diff.files[0];
        assert_eq!((&*file.old, &*file.new), ("a/a", "b/a"));
        assert_eq!((file.lines[1].old, file.lines[1].new), (Some(2), None));
        assert_eq!((file.lines[2].old, file.lines[2].new), (None, Some(4)));
        assert_eq!((file.lines[3].old, file.lines[3].new), (Some(3), Some(5)));
        assert_eq!((file.added, file.removed), (1, 1));
        let quoted = parse(
            "diff --git \"a/one\\tname\" \"b/two\\tname\"\nold mode 100644\nnew mode 100755\n",
        )
        .unwrap();
        assert_eq!(quoted.files[0].new, "\"b/two\\tname\"");
        assert!(parse("--- a/a\n+++ b/a\n@@ -1,2 +1,2 @@\n-old\n+new\n").is_none());
        assert!(parse("--- a/a\n+++ b/a\n@@ -1 +1 @@\n-old\n+new\n+extra\n").is_none());
        assert_eq!(diff.metadata.len(), 2);
        assert!(parse("--- a/a\n+++ b/a\nunchanged\n").is_none());
        assert!(
            parse("diff --git a/image b/image\nGIT binary patch\nliteral 12\n")
                .unwrap()
                .files[0]
                .binary
        );
    }
}
