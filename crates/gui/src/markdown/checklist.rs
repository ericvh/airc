//! Checklist states and the progress of each list's own items.

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

use super::ChecklistProgress;

/// How far a checklist item is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CheckState {
    /// `[ ]`: not started.
    Open,
    /// `[~]` or `[/]`: in progress.
    Active,
    /// `[x]`: done.
    Done,
}

/// The literal text after an item marker for a task in progress.
const ACTIVE_MARKS: [&str; 2] = ["[~] ", "[/] "];

pub(super) fn active_mark(source: &str, first_text: usize) -> Option<&'static str> {
    // The parser's text range starts after an escape's backslash.
    if source[..first_text].ends_with('\\') {
        return None;
    }
    ACTIVE_MARKS
        .into_iter()
        .find(|mark| source[first_text..].starts_with(mark))
}

#[derive(Default)]
pub(super) struct Checklists {
    /// Counts of each list's own checklist items, in opening order.
    pub(super) lists: Vec<ChecklistProgress>,
    /// The source offset and spelling of each recognized progress mark.
    pub(super) progress: Vec<(usize, &'static str)>,
}

pub(super) fn checklists(text: &str, options: Options) -> Checklists {
    let mut found = Checklists::default();
    let mut open = Vec::<usize>::new();
    let mut item_start = false;
    for (event, range) in Parser::new_ext(text, options).into_offset_iter() {
        let state = match event {
            Event::Start(Tag::Paragraph) if item_start => continue,
            Event::TaskListMarker(true) => Some(CheckState::Done),
            Event::TaskListMarker(false) => Some(CheckState::Open),
            Event::Text(_) if item_start => active_mark(text, range.start).map(|mark| {
                found.progress.push((range.start, mark));
                CheckState::Active
            }),
            _ => None,
        };
        if let Some(state) = state
            && let Some(&list) = open.last()
        {
            let counts = &mut found.lists[list];
            counts.total += 1;
            counts.done += usize::from(state == CheckState::Done);
            counts.active += usize::from(state == CheckState::Active);
        }
        item_start = matches!(event, Event::Start(Tag::Item));
        match event {
            Event::Start(Tag::List(_)) => {
                open.push(found.lists.len());
                found.lists.push(ChecklistProgress::default());
            }
            Event::End(TagEnd::List(_)) => {
                open.pop();
            }
            _ => {}
        }
    }
    found
}
