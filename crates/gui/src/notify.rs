//! Desktop notifications of activity that addresses this identity.
//!
//! The daemon decides what addresses an identity: a direct message, an
//! explicit mention, or a reply in a watched thread (see `message wait`).
//! The client reads the unread Activity of those kinds and decides only
//! whether to show each new item: not under Do Not Disturb, not in a muted
//! conversation, and not in the conversation open in a focused window.
//! The notification content preference decides whether the system receives
//! the author, the conversation, and the text, or only "New message".

use std::collections::{HashMap, VecDeque};

use airc_api::api::{ActivityCursor, ActivityItem, ActivityKind, ActivityPage, Channel};

use crate::daemon::{Stream, Target};
use crate::finder::location;
use crate::preferences::NotificationContent;
use crate::settings::Muted;
use crate::theme::{display_name, literal};

mod backend;

#[cfg(test)]
pub(crate) use backend::Recording;
pub(crate) use backend::{Notifier, platform};

/// Longest title, in characters, before it is cut with an ellipsis.
const TITLE_CHARS: usize = 80;
/// Longest body, in characters, before it is cut with an ellipsis.
const BODY_CHARS: usize = 240;
/// Most notifications shown for one answer; the rest are summed up in one.
const BURST: usize = 3;
/// Most shown notifications whose click can still open their target.
const REMEMBERED: usize = 64;
/// Title of a notification that names no author or conversation.
const GENERIC_TITLE: &str = "AiRC";
/// Body of a notification that holds no text of the item.
const GENERIC_BODY: &str = "New message";
/// What the notification of a countdown that ended says.
const ENDED: &str = "Countdown ended";
/// Unread Activity rows read for each answer, newest first.
pub(crate) const PAGE: usize = 20;

/// One notification as the system shows it: plain text, never markup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Notice {
    /// Names the notification in a click.
    pub id: String,
    /// The author and where the item was written.
    pub title: String,
    /// The start of the item's text.
    pub body: String,
}

/// What the window shows when an answer arrives.
pub(crate) struct Scene<'a> {
    /// The Do Not Disturb preference.
    pub do_not_disturb: bool,
    /// What a notification passes to the system.
    pub content: NotificationContent,
    /// Muted conversations.
    pub muted: &'a Muted,
    /// The conversation open in the window, when the window has keyboard
    /// focus and can be seen.
    pub watching: Option<&'a Stream>,
    /// Channels of the workspace, for their names.
    pub channels: &'a [Channel],
    /// Names of direct channels, by channel.
    pub dms: &'a HashMap<String, String>,
    /// Display names, by identity.
    pub names: &'a HashMap<String, String>,
}

/// Why an item raises no notification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Quiet {
    /// The daemon does not count it as addressing this identity.
    Kind,
    /// It was seen already.
    Read,
    /// Do Not Disturb is on.
    DoNotDisturb,
    /// Its conversation is muted.
    Muted,
    /// Its conversation is open in a focused window.
    Watching,
}

/// Whether `item` raises a notification in `scene`.
pub(crate) fn decide(item: &ActivityItem, scene: &Scene<'_>) -> Result<(), Quiet> {
    if !matches!(
        item.kind,
        ActivityKind::Direct | ActivityKind::Mention | ActivityKind::Thread
    ) {
        return Err(Quiet::Kind);
    }
    if !item.unread {
        return Err(Quiet::Read);
    }
    if scene.do_not_disturb {
        return Err(Quiet::DoNotDisturb);
    }
    let stream = stream(item);
    if scene.muted.mutes(&stream) {
        return Err(Quiet::Muted);
    }
    if scene.watching == Some(&stream) {
        return Err(Quiet::Watching);
    }
    Ok(())
}

fn stream(item: &ActivityItem) -> Stream {
    Stream {
        channel: item.target.channel.clone(),
        sub: item.target.sub.clone(),
    }
}

/// Order of Activity rows: earlier entries without a local arrival time
/// come first, then local arrival, then the event token.
fn key(cursor: &ActivityCursor) -> (bool, u64, &str) {
    (cursor.local, cursor.timestamp_ms, &cursor.event)
}

/// The notifications of one workspace: which Activity was seen, and what
/// each shown notification opens.
pub(crate) struct Alerts {
    notifier: Box<dyn Notifier>,
    /// The newest row of the answers read so far; `None` until the first
    /// answer, whose rows were there before the window and raise nothing.
    newest: Option<Option<ActivityCursor>>,
    /// Shown notifications, oldest first.
    shown: VecDeque<Shown>,
    /// The number of the next notification shown with generic content.
    next_generic: u64,
    /// Shown notifications of countdowns that ended, oldest first: the
    /// identifier of each and what a click on it opens.
    ended: VecDeque<(String, Option<Target>)>,
    /// The number of the next notification of a countdown.
    next_ended: u64,
}

/// A notification on screen or in the system's list.
struct Shown {
    /// Its identifier at the system: the Activity event, or with generic
    /// content an opaque number.
    id: String,
    /// The Activity event of the row it shows, or of the newest row a
    /// summary counts.
    event: String,
    /// What a click opens; `None` for a summary of several rows.
    target: Option<Target>,
    /// The row it shows, or for a summary the newest row it counts.
    cursor: ActivityCursor,
}

impl Alerts {
    /// Alerts shown through `notifier`.
    pub(crate) fn new(notifier: Box<dyn Notifier>) -> Self {
        Self {
            notifier,
            newest: None,
            shown: VecDeque::new(),
            next_generic: 0,
            ended: VecDeque::new(),
            next_ended: 0,
        }
    }

    pub(crate) fn reset_identity(&mut self) {
        self.newest = None;
        for shown in self.shown.drain(..) {
            self.notifier.withdraw(shown.id);
        }
    }

    /// Shows that a countdown ended, unless Do Not Disturb is on or its
    /// conversation is muted. `text` is the countdown's, and `target` its
    /// message, which a click opens. With generic content the system
    /// receives neither the text nor the conversation.
    pub(crate) fn countdown_ended(
        &mut self,
        text: &str,
        target: Option<Target>,
        scene: &Scene<'_>,
    ) {
        let muted = target
            .as_ref()
            .is_some_and(|target| scene.muted.mutes(&Stream::main(target.channel.clone())));
        if scene.do_not_disturb || muted {
            return;
        }
        self.next_ended += 1;
        let id = format!("airc-countdown-{}", self.next_ended);
        let generic = scene.content == NotificationContent::Generic;
        let (title, body) = if generic {
            (GENERIC_TITLE.to_owned(), ENDED.to_owned())
        } else {
            let place = target.as_ref().map_or_else(String::new, |target| {
                format!(
                    " in {}",
                    location(scene.channels, scene.dms, &target.channel, None)
                )
            });
            (format!("{ENDED}{place}"), preview(text, ENDED))
        };
        if self.ended.len() == REMEMBERED {
            self.ended.pop_front();
        }
        self.ended.push_back((id.clone(), target));
        self.notifier.show(Notice {
            id,
            title: cut(&literal(&title, false), TITLE_CHARS),
            body,
        });
    }

    /// Shows the rows of `page` that arrived since the previous answer and
    /// that `scene` lets through. The first answer only marks where new
    /// rows start.
    pub(crate) fn receive(&mut self, page: &ActivityPage, scene: &Scene<'_>) {
        self.withdraw_read(page);
        let newest = page
            .items
            .iter()
            .map(|item| &item.cursor)
            .max_by(|a, b| key(a).cmp(&key(b)));
        let Some(seen) = self.newest.replace(newest.cloned()) else {
            return;
        };
        if newest.is_none() {
            // Every row was read: the next new row is newer than the last.
            self.newest = Some(seen);
            return;
        }
        if let (Some(seen), Some(newest)) = (&seen, newest)
            && key(newest) < key(seen)
        {
            self.newest = Some(Some(seen.clone()));
        }
        let mut fresh: Vec<&ActivityItem> = page
            .items
            .iter()
            .filter(|item| {
                seen.as_ref()
                    .is_none_or(|seen| key(&item.cursor) > key(seen))
            })
            .filter(|item| decide(item, scene).is_ok())
            .collect();
        fresh.sort_by(|a, b| key(&a.cursor).cmp(&key(&b.cursor)));
        let more = fresh.len().saturating_sub(BURST);
        for item in fresh.into_iter().skip(more) {
            let mut notice = notice(item, scene);
            if let Some(id) = self.generic_id(scene) {
                notice.id = id;
            }
            self.remember(Shown {
                id: notice.id.clone(),
                event: item.cursor.event.clone(),
                target: Some(Target {
                    channel: item.target.channel.clone(),
                    message: item.target.message.clone(),
                    fetch: true,
                    activity: Some(item.cursor.event.clone()),
                }),
                cursor: item.cursor.clone(),
            });
            self.notifier.show(notice);
        }
        if more > 0
            && let Some(newest) = newest
        {
            let id = self
                .generic_id(scene)
                .unwrap_or_else(|| format!("more:{}", newest.event));
            self.remember(Shown {
                id: id.clone(),
                event: newest.event.clone(),
                target: None,
                cursor: newest.clone(),
            });
            self.notifier.show(Notice {
                id,
                title: GENERIC_TITLE.to_owned(),
                body: format!(
                    "{more} more {} in Activity",
                    if more == 1 { "item" } else { "items" }
                ),
            });
        }
    }

    /// With generic content, an opaque identifier for the next
    /// notification: the system's list then holds no envelope or event ID.
    fn generic_id(&mut self, scene: &Scene<'_>) -> Option<String> {
        if scene.content != NotificationContent::Generic {
            return None;
        }
        self.next_generic += 1;
        Some(format!("airc-{}", self.next_generic))
    }

    fn remember(&mut self, shown: Shown) {
        self.shown.retain(|known| known.id != shown.id);
        if self.shown.len() == REMEMBERED {
            self.shown.pop_front();
        }
        self.shown.push_back(shown);
    }

    /// Takes back the notifications of rows that are no longer unread,
    /// read here or by another client of the identity. `page` lists the
    /// newest unread rows: a row older than its oldest may be unread still
    /// when more rows follow. A summary goes when nothing is unread.
    fn withdraw_read(&mut self, page: &ActivityPage) {
        let oldest = page
            .items
            .iter()
            .map(|item| &item.cursor)
            .min_by(|a, b| key(a).cmp(&key(b)));
        let complete = page.next.is_none();
        let read = |shown: &Shown| {
            if shown.target.is_none() {
                return page.items.is_empty();
            }
            let listed = page
                .items
                .iter()
                .any(|item| item.cursor.event == shown.event);
            let covered =
                complete || oldest.is_some_and(|oldest| key(&shown.cursor) >= key(oldest));
            !listed && covered
        };
        let mut kept = VecDeque::with_capacity(self.shown.len());
        for shown in std::mem::take(&mut self.shown) {
            if read(&shown) {
                self.notifier.withdraw(shown.id);
            } else {
                kept.push_back(shown);
            }
        }
        self.shown = kept;
    }

    /// What the notifications clicked since the last call open, oldest
    /// click first. A click on a summary opens nothing but the window.
    pub(crate) fn clicked(&mut self) -> (bool, Vec<Target>) {
        let clicks = self.notifier.clicked();
        let targets = clicks
            .iter()
            .filter_map(|id| {
                self.shown
                    .iter()
                    .find(|shown| shown.id == *id)
                    .and_then(|shown| shown.target.clone())
                    .or_else(|| {
                        let (_, target) = self.ended.iter().find(|(ended, _)| ended == id)?;
                        target.clone()
                    })
            })
            .collect();
        (!clicks.is_empty(), targets)
    }

    /// Whether the first Activity answer, which only marks where new rows
    /// start, has been read.
    #[cfg(test)]
    pub(crate) fn answered(&self) -> bool {
        self.newest.is_some()
    }

    /// The event of the newest Activity row read so far.
    #[cfg(test)]
    pub(crate) fn newest(&self) -> Option<&str> {
        self.newest.as_ref()?.as_ref().map(|at| at.event.as_str())
    }

    /// Asks the system, without waiting, for leave to show notifications.
    pub(crate) fn authorize(&mut self) {
        self.notifier.authorize();
    }
}

/// The notification of `item`: who wrote it and where, and its text. Text
/// of other participants is escaped and cut short. With generic content,
/// only "New message": the author's name and key, the conversation, and
/// the text stay in the client.
fn notice(item: &ActivityItem, scene: &Scene<'_>) -> Notice {
    if scene.content == NotificationContent::Generic {
        return Notice {
            id: item.cursor.event.clone(),
            title: GENERIC_TITLE.to_owned(),
            body: GENERIC_BODY.to_owned(),
        };
    }
    let author = item
        .author_name
        .as_deref()
        .or_else(|| scene.names.get(&item.target.author).map(String::as_str));
    let author = display_name(author, &item.target.author);
    let sub = item
        .target
        .sub_path
        .as_deref()
        .or(item.target.sub.as_deref());
    let place = location(scene.channels, scene.dms, &item.target.channel, sub);
    let title = match item.kind {
        ActivityKind::Direct => author,
        ActivityKind::Thread => format!("{author} replied in {place}"),
        _ => format!("{author} in {place}"),
    };
    Notice {
        id: item.cursor.event.clone(),
        title: cut(&literal(&title, false), TITLE_CHARS),
        body: preview(&item.target.preview, GENERIC_BODY),
    }
}

fn preview(markdown: &str, fallback: &str) -> String {
    let text = crate::markdown::plain_text(markdown);
    let body = cut(&literal(&text, false), BODY_CHARS);
    if body.is_empty() {
        fallback.to_owned()
    } else {
        body
    }
}

/// `text` with runs of white space made one space, and cut to `limit`
/// characters with an ellipsis.
fn cut(text: &str, limit: usize) -> String {
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if words.chars().count() <= limit {
        return words;
    }
    let mut cut: String = words.chars().take(limit - 1).collect();
    cut.truncate(cut.trim_end().len());
    cut.push('…');
    cut
}

#[cfg(test)]
mod tests;
