//! What the timeline derives from a page without drawing it: day dividers
//! and runs of messages by one author, and which rows of an earlier page
//! stay valid in a refreshed one.

use std::collections::HashMap;

use airc_api::api::{Message, MessageActivity, MessageKind};
use jiff::{civil::Date, tz::TimeZone};

use crate::theme;

/// Longest gap between two messages of one run, in milliseconds.
const GROUP_GAP_MS: u64 = 5 * 60 * 1000;

/// Where a message stands in its day and its author's run.
#[derive(Default)]
pub(super) struct Chronology {
    /// The day divider drawn above the message, if it starts a day.
    pub divider: Option<String>,
    /// Whether the message continues the run of the message before it.
    pub continued: bool,
    /// Whether the line that separates messages not read yet from the ones
    /// before them is drawn above the message.
    pub new: bool,
}

/// Whether a message has a row. A card has one when it is its author's
/// first in the channel, shown as the author joining, or changes their
/// display name. A card that keeps the name updates the profile in place.
pub(crate) fn has_row(item: &Message) -> bool {
    item.kind != MessageKind::Card || item.first_card || item.renamed_from.is_some()
}

/// Orders the messages of a page that have a row by timestamp, breaking
/// ties by read position. The root of a thread stays above its replies even
/// if a reply has an earlier timestamp.
pub(super) fn display_order(items: &[Message], thread_root: Option<&str>) -> Vec<usize> {
    let first = usize::from(
        items
            .first()
            .is_some_and(|item| Some(item.id.as_str()) == thread_root),
    );
    let mut order: Vec<_> = (0..items.len())
        .filter(|&index| index < first || has_row(&items[index]))
        .collect();
    order[first..]
        .sort_unstable_by_key(|&index| (items[index].timestamp_ms, items[index].position));
    order
}

/// The message the new-messages line is drawn above: the first displayed one
/// past read position `after`. None when every displayed message is past
/// it and `older` ones may be too: the line belongs to an earlier page.
pub(super) fn first_new(
    items: &[Message],
    order: &[usize],
    after: Option<u64>,
    older: bool,
) -> Option<usize> {
    let after = after?;
    let at = order
        .iter()
        .position(|&index| items[index].position > after)?;
    // Display order follows timestamps, so the first displayed unread
    // message can precede read messages later in the same page.
    let all_unread = at == 0 && order.iter().all(|&index| items[index].position > after);
    (!older || !all_unread).then(|| order[at])
}

/// Groups consecutive displayed messages by local day and author, with the
/// new-messages line above the message at `new`. The result is indexed like
/// `items` so a page refresh can look it up by read position.
pub(super) fn chronology(
    items: &[Message],
    zone: &TimeZone,
    order: &[usize],
    new: Option<usize>,
) -> Vec<Chronology> {
    let mut previous: Option<(&Message, Option<Date>)> = None;
    let mut rows = Vec::with_capacity(items.len());
    rows.resize_with(items.len(), Chronology::default);
    for &index in order {
        let item = &items[index];
        let day = theme::timestamp(item.timestamp_ms)
            .map(|time| time.to_zoned_datetime(zone.clone()).date());
        let divider = if previous.is_none_or(|(_, prior_day)| prior_day != day) {
            Some(day.map_or_else(
                || "Date unavailable".into(),
                |day| day.strftime("%A, %B %-d, %Y").to_string(),
            ))
        } else {
            None
        };
        let new = new == Some(index);
        let continued = !new
            && previous.is_some_and(|(prior, prior_day)| {
                day.is_some()
                    && day == prior_day
                    && item.author == prior.author
                    && item.owner == prior.owner
                    && item.author_kind == prior.author_kind
                    && item
                        .timestamp_ms
                        .checked_sub(prior.timestamp_ms)
                        .is_some_and(|gap| gap <= GROUP_GAP_MS)
            });
        previous = Some((item, day));
        rows[index] = Chronology {
            divider,
            continued,
            new,
        };
    }
    rows
}

/// Activity by the message it belongs to.
pub(super) fn by_message(activity: Vec<MessageActivity>) -> HashMap<String, MessageActivity> {
    activity
        .into_iter()
        .map(|item| (item.message.clone(), item))
        .collect()
}

/// A page with what the timeline derived from it.
pub(super) struct Snapshot<'a> {
    pub items: &'a [Message],
    pub chronology: &'a [Chronology],
    pub activity: &'a HashMap<String, MessageActivity>,
}

/// What became of the row at a log position when a page was refreshed.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Change {
    /// The message left the page, or it or its place in a run changed: its
    /// layout is stale.
    Gone,
    /// Nothing the row shows changed.
    Same,
    /// Only the message's activity changed.
    Activity,
}

/// What became of the row at `position` from `before` to `after`.
pub(super) fn change(before: &Snapshot<'_>, after: &Snapshot<'_>, position: u64) -> Change {
    let find = |items: &[Message]| {
        items
            .binary_search_by_key(&position, |message| message.position)
            .ok()
    };
    let (Some(old), Some(new)) = (find(before.items), find(after.items)) else {
        return Change::Gone;
    };
    if before.items[old] != after.items[new]
        || before.chronology[old].continued != after.chronology[new].continued
        || before.chronology[old].new != after.chronology[new].new
    {
        return Change::Gone;
    }
    if before.activity.get(&before.items[old].id) != after.activity.get(&after.items[new].id) {
        Change::Activity
    } else {
        Change::Same
    }
}
