use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use airc_api::api::{ActivityCursor, ActivityItem, ActivityKind, ActivityPage, SearchHit};

use super::backend::escape_markup;
use super::{Alerts, Notice, Notifier, Quiet, Scene, cut, decide};
use crate::daemon::Stream;
use crate::preferences::NotificationContent;
use crate::settings::Muted;

#[derive(Clone, Default)]
struct Shown(Arc<Mutex<Log>>);

/// Shown notifications, clicks to report, and withdrawn ids.
#[derive(Default)]
struct Log {
    shown: Vec<Notice>,
    clicks: Vec<String>,
    withdrawn: Vec<String>,
}

impl Notifier for Shown {
    fn show(&mut self, notice: Notice) {
        self.0.lock().unwrap().shown.push(notice);
    }

    fn withdraw(&mut self, id: String) {
        self.0.lock().unwrap().withdrawn.push(id);
    }

    fn clicked(&mut self) -> Vec<String> {
        std::mem::take(&mut self.0.lock().unwrap().clicks)
    }
}

impl Shown {
    fn take(&self) -> Vec<Notice> {
        std::mem::take(&mut self.0.lock().unwrap().shown)
    }

    fn withdrawn(&self) -> Vec<String> {
        std::mem::take(&mut self.0.lock().unwrap().withdrawn)
    }
}

fn item(at: u64, kind: ActivityKind, channel: &str, sub: Option<&str>) -> ActivityItem {
    ActivityItem {
        cursor: ActivityCursor {
            local: true,
            timestamp_ms: at,
            event: format!("msg:event{at}"),
        },
        kind,
        target: SearchHit {
            ignored: false,
            channel: channel.to_owned(),
            sub: sub.map(str::to_owned),
            sub_path: None,
            message: format!("msg:message{at}"),
            author: "0001:author".to_owned(),
            timestamp_ms: at,
            preview: format!("text {at}"),
        },
        owner: "0001:author".to_owned(),
        author_name: Some("Ada".to_owned()),
        owner_name: None,
        avatar: None,
        participant_kind: None,
        unread: true,
        reaction: None,
    }
}

fn page(items: Vec<ActivityItem>) -> ActivityPage {
    ActivityPage {
        unread: items.len(),
        items,
        next: None,
        notification_mutes: None,
    }
}

struct World {
    muted: Muted,
    dms: HashMap<String, String>,
    names: HashMap<String, String>,
}

impl World {
    fn new() -> Self {
        Self {
            muted: Muted::default(),
            dms: HashMap::new(),
            names: HashMap::new(),
        }
    }

    fn scene<'a>(&'a self, watching: Option<&'a Stream>, do_not_disturb: bool) -> Scene<'a> {
        Scene {
            do_not_disturb,
            content: NotificationContent::Full,
            muted: &self.muted,
            watching,
            channels: &[],
            dms: &self.dms,
            names: &self.names,
        }
    }
}

fn stream(channel: &str, sub: Option<&str>) -> Stream {
    Stream {
        channel: channel.to_owned(),
        sub: sub.map(str::to_owned),
    }
}

#[test]
fn only_what_addresses_this_identity_notifies() {
    let world = World::new();
    let scene = world.scene(None, false);
    for kind in [
        ActivityKind::Direct,
        ActivityKind::Mention,
        ActivityKind::Thread,
    ] {
        assert_eq!(decide(&item(1, kind, "ch:a", None), &scene), Ok(()));
    }
    for kind in [ActivityKind::Task, ActivityKind::Reaction] {
        assert_eq!(
            decide(&item(1, kind, "ch:a", None), &scene),
            Err(Quiet::Kind)
        );
    }
    let mut read = item(1, ActivityKind::Mention, "ch:a", None);
    read.unread = false;
    assert_eq!(decide(&read, &scene), Err(Quiet::Read));
}

#[test]
fn do_not_disturb_mutes_and_the_watched_conversation_hold_notifications_back() {
    let mut world = World::new();
    let mention = |channel, sub| item(1, ActivityKind::Mention, channel, sub);
    assert_eq!(
        decide(&mention("ch:a", None), &world.scene(None, true)),
        Err(Quiet::DoNotDisturb)
    );

    // A muted channel mutes its sub-channels; a muted sub-channel only
    // itself.
    world.muted.set(&stream("ch:a", None), true);
    world.muted.set(&stream("ch:b", Some("sub:x")), true);
    let scene = world.scene(None, false);
    assert_eq!(decide(&mention("ch:a", None), &scene), Err(Quiet::Muted));
    assert_eq!(
        decide(&mention("ch:a", Some("sub:y")), &scene),
        Err(Quiet::Muted)
    );
    assert_eq!(
        decide(&mention("ch:b", Some("sub:x")), &scene),
        Err(Quiet::Muted)
    );
    assert_eq!(decide(&mention("ch:b", None), &scene), Ok(()));
    assert_eq!(decide(&mention("ch:b", Some("sub:z")), &scene), Ok(()));
    assert!(world.muted.lists(&stream("ch:a", None)));
    assert!(!world.muted.lists(&stream("ch:a", Some("sub:y"))));

    // The open conversation of a focused window: its own stream only.
    let open = stream("ch:c", None);
    let scene = world.scene(Some(&open), false);
    assert_eq!(decide(&mention("ch:c", None), &scene), Err(Quiet::Watching));
    assert_eq!(decide(&mention("ch:c", Some("sub:q")), &scene), Ok(()));

    world.muted.set(&stream("ch:a", None), false);
    assert_eq!(
        decide(&mention("ch:a", None), &world.scene(None, false)),
        Ok(())
    );
}

#[test]
fn rows_present_at_the_first_answer_raise_nothing_and_each_row_raises_once() {
    let world = World::new();
    let shown = Shown::default();
    let mut alerts = Alerts::new(Box::new(shown.clone()));
    let scene = world.scene(None, false);

    alerts.receive(
        &page(vec![item(5, ActivityKind::Mention, "ch:a", None)]),
        &scene,
    );
    assert!(shown.take().is_empty());

    let newer = item(7, ActivityKind::Direct, "ch:d", None);
    let older = item(5, ActivityKind::Mention, "ch:a", None);
    alerts.receive(&page(vec![newer.clone(), older.clone()]), &scene);
    let notices = shown.take();
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].id, newer.cursor.event);
    assert_eq!(notices[0].title, "Ada");
    assert_eq!(notices[0].body, "text 7");

    // The same rows again, and then none: nothing new.
    alerts.receive(&page(vec![newer, older]), &scene);
    alerts.receive(&page(Vec::new()), &scene);
    assert!(shown.take().is_empty());

    // A row newer than any seen, after every row was read.
    alerts.receive(
        &page(vec![item(9, ActivityKind::Thread, "ch:a", None)]),
        &scene,
    );
    let notices = shown.take();
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].title, "Ada replied in ch:a");
}

#[test]
fn an_empty_first_answer_lets_every_later_row_through() {
    let world = World::new();
    let shown = Shown::default();
    let mut alerts = Alerts::new(Box::new(shown.clone()));
    let scene = world.scene(None, false);
    alerts.receive(&page(Vec::new()), &scene);
    alerts.receive(
        &page(vec![item(1, ActivityKind::Mention, "ch:a", None)]),
        &scene,
    );
    assert_eq!(shown.take().len(), 1);
}

#[test]
fn a_burst_shows_the_newest_rows_and_sums_up_the_rest() {
    let world = World::new();
    let shown = Shown::default();
    let mut alerts = Alerts::new(Box::new(shown.clone()));
    let scene = world.scene(None, false);
    alerts.receive(&page(Vec::new()), &scene);
    let rows = (1..=6)
        .rev()
        .map(|at| item(at, ActivityKind::Mention, "ch:a", None))
        .collect();
    alerts.receive(&page(rows), &scene);
    let notices = shown.take();
    let bodies: Vec<&str> = notices.iter().map(|notice| notice.body.as_str()).collect();
    assert_eq!(
        bodies,
        ["text 4", "text 5", "text 6", "3 more items in Activity"]
    );
}

#[test]
fn a_click_opens_the_row_of_its_notification() {
    let world = World::new();
    let shown = Shown::default();
    let mut alerts = Alerts::new(Box::new(shown.clone()));
    let scene = world.scene(None, false);
    alerts.receive(&page(Vec::new()), &scene);
    let row = item(3, ActivityKind::Thread, "ch:a", Some("sub:x"));
    alerts.receive(&page(vec![row.clone()]), &scene);
    assert!(!alerts.clicked().0);

    shown.0.lock().unwrap().clicks = vec!["unknown".to_owned(), row.cursor.event.clone()];
    let (clicked, targets) = alerts.clicked();
    assert!(clicked);
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0].channel, "ch:a");
    assert_eq!(targets[0].message, row.target.message);
    assert_eq!(
        targets[0].activity.as_deref(),
        Some(row.cursor.event.as_str())
    );
}

#[test]
fn notification_previews_keep_readable_markdown_content() {
    let world = World::new();
    let scene = world.scene(None, false);
    let mut row = item(1, ActivityKind::Thread, "ch:a", None);
    for (markdown, expected) in [
        (
            "# **Review**\n\nSee [*this* change](https://example.org) and ![diagram](file.png).",
            "Review See this change and diagram.",
        ),
        (
            "> ++Next++ ~~steps~~\n\n- [x] plan\n- [~] test\n- [ ] ship",
            "Next steps ☑ plan ◐ test ☐ ship",
        ),
        (
            "\\*literal\\* `a_b **b**`\n\n```rust\n++value++\n```\nDone&#x202e;",
            "*literal* a_b **b** ++value++ Done\u{fffd}",
        ),
        ("a | b\n---|---\none | two", "a b one two"),
        ("---", "New message"),
    ] {
        row.target.preview = markdown.to_owned();
        assert_eq!(super::notice(&row, &scene).body, expected, "{markdown}");
    }
}

#[test]
fn countdown_previews_respect_the_content_setting() {
    let world = World::new();
    let mut scene = world.scene(None, false);
    let shown = Shown::default();
    let mut alerts = Alerts::new(Box::new(shown.clone()));
    alerts.countdown_ended("**Tea** time", None, &scene);
    assert_eq!(shown.take()[0].body, "Tea time");
    alerts.countdown_ended("---", None, &scene);
    assert_eq!(shown.take()[0].body, "Countdown ended");
    scene.content = NotificationContent::Generic;
    alerts.countdown_ended("**Tea** time", None, &scene);
    assert_eq!(shown.take()[0].body, "Countdown ended");
}

#[test]
fn peer_text_is_escaped_flattened_and_cut() {
    let world = World::new();
    let shown = Shown::default();
    let mut alerts = Alerts::new(Box::new(shown.clone()));
    let scene = world.scene(None, false);
    alerts.receive(&page(Vec::new()), &scene);
    let mut row = item(1, ActivityKind::Direct, "ch:d", None);
    row.author_name = Some("Eve\u{202e}gnp.exe\nX".to_owned());
    row.target.preview = format!("<b>bold</b> &\n\n{}", "word ".repeat(100));
    alerts.receive(&page(vec![row]), &scene);
    let notice = shown.take().remove(0);
    assert_eq!(notice.title, "Eve\u{fffd}gnp.exe X");
    assert!(notice.body.starts_with("<b>bold</b> & word word"));
    assert!(notice.body.ends_with('…'));
    assert!(notice.body.chars().count() <= 240);
    assert_eq!(
        escape_markup("<a href=\"x\">&amp;</a>"),
        "&lt;a href=\"x\"&gt;&amp;amp;&lt;/a&gt;"
    );
    assert_eq!(cut("a  b\tc", 10), "a b c");
    assert_eq!(cut("abcdef", 4), "abc…");
}

#[test]
fn notifications_of_rows_read_since_are_withdrawn() {
    let world = World::new();
    let shown = Shown::default();
    let mut alerts = Alerts::new(Box::new(shown.clone()));
    let scene = world.scene(None, false);
    alerts.receive(&page(Vec::new()), &scene);
    let (two, three, four) = (
        item(2, ActivityKind::Mention, "ch:a", None),
        item(3, ActivityKind::Mention, "ch:a", None),
        item(4, ActivityKind::Mention, "ch:a", None),
    );
    alerts.receive(
        &page(vec![four.clone(), three.clone(), two.clone()]),
        &scene,
    );
    assert_eq!(shown.take().len(), 3);

    // More unread rows follow the page: a row older than its oldest may
    // be unread still; one inside its range was read.
    let partial = ActivityPage {
        next: Some(three.cursor.clone()),
        ..page(vec![four.clone(), three.clone()])
    };
    alerts.receive(&partial, &scene);
    assert!(shown.withdrawn().is_empty());
    let partial = ActivityPage {
        next: Some(two.cursor.clone()),
        ..page(vec![four.clone(), two.clone()])
    };
    alerts.receive(&partial, &scene);
    assert_eq!(shown.withdrawn(), std::slice::from_ref(&three.cursor.event));

    // The whole unread list: what it lacks was read.
    alerts.receive(&page(vec![four.clone()]), &scene);
    assert_eq!(shown.withdrawn(), std::slice::from_ref(&two.cursor.event));
    alerts.receive(&page(vec![four]), &scene);
    assert!(shown.withdrawn().is_empty());
    assert!(shown.take().is_empty());
}

#[test]
fn a_summary_is_withdrawn_when_nothing_is_unread() {
    let world = World::new();
    let shown = Shown::default();
    let mut alerts = Alerts::new(Box::new(shown.clone()));
    let scene = world.scene(None, false);
    alerts.receive(&page(Vec::new()), &scene);
    let rows: Vec<ActivityItem> = (1..=5)
        .rev()
        .map(|at| item(at, ActivityKind::Mention, "ch:a", None))
        .collect();
    alerts.receive(&page(rows.clone()), &scene);
    let summary = shown.take().pop().unwrap();
    assert!(summary.id.starts_with("more:"));
    alerts.receive(&page(rows[..1].to_vec()), &scene);
    assert!(!shown.withdrawn().contains(&summary.id));
    alerts.receive(&page(Vec::new()), &scene);
    assert_eq!(
        shown.withdrawn(),
        [rows[0].cursor.event.clone(), summary.id]
    );
}

#[test]
fn generic_content_passes_no_author_location_or_text_to_the_system() {
    let mut world = World::new();
    world
        .dms
        .insert("ch:secret".to_owned(), "Direct with Ada".to_owned());
    world
        .names
        .insert("0001:author".to_owned(), "Ada Lovelace".to_owned());
    let shown = Shown::default();
    let mut alerts = Alerts::new(Box::new(shown.clone()));
    let scene = Scene {
        content: NotificationContent::Generic,
        ..world.scene(None, false)
    };
    alerts.receive(&page(Vec::new()), &scene);
    let mut rows: Vec<ActivityItem> = [
        (4, ActivityKind::Direct, None),
        (3, ActivityKind::Mention, Some("sub:plans")),
        (2, ActivityKind::Thread, Some("sub:plans")),
    ]
    .into_iter()
    .map(|(at, kind, sub)| {
        let mut row = item(at, kind, "ch:secret", sub);
        row.target.sub_path = sub.map(|_| "plans".to_owned());
        row.target.preview = format!("the launch code is {at}");
        row
    })
    .collect();
    alerts.receive(&page(rows.clone()), &scene);
    let notices = shown.take();
    assert_eq!(notices.len(), 3);
    for notice in &notices {
        assert_eq!(
            (notice.title.as_str(), notice.body.as_str()),
            ("AiRC", "New message")
        );
        let sent = format!("{}{}{}", notice.id, notice.title, notice.body);
        for private in [
            "msg:",
            "Ada",
            "0001:author",
            "ch:secret",
            "plans",
            "launch",
            "Direct",
        ] {
            assert!(!sent.contains(private), "{private} in {notice:?}");
        }
    }

    // A click still opens the row: the target stays in the client. The
    // newest row was shown last.
    shown.0.lock().unwrap().clicks = vec![notices[2].id.clone()];
    let (_, targets) = alerts.clicked();
    assert_eq!(targets[0].channel, "ch:secret");

    // The summary of a burst counts rows only.
    rows = (5..=9)
        .rev()
        .map(|at| item(at, ActivityKind::Mention, "ch:secret", None))
        .collect();
    alerts.receive(&page(rows), &scene);
    let bodies: Vec<String> = shown.take().into_iter().map(|notice| notice.body).collect();
    assert_eq!(
        bodies,
        [
            "New message",
            "New message",
            "New message",
            "2 more items in Activity"
        ]
    );
}
