use airc_api::api::{MessageKind, ProfileCard, Request, TimelinePage, op};

use super::{Fixture, Screen};
use crate::commands::Command;
use crate::daemon::{Anchor, PAGE_SIZE, Stream};

#[test]
fn view_task_lands_on_the_request_for_the_clicked_update() {
    let fixture = Fixture::new(1);
    let paths = fixture.state("owner");
    let daemon = fixture.start(&paths);
    let channel = daemon.create("Tasks");
    let request = |text: &str| {
        daemon
            .call_as::<airc_api::api::Written>(&Request::TaskRequest(op::TaskRequest {
                channel: channel.clone(),
                text: text.to_owned(),
                mentions: Vec::new(),
                deadline_ms: None,
                idem: None,
            }))
            .unwrap()
            .id
    };
    let other = request("Different request");
    for index in 0..12 {
        daemon
            .call(&Request::MessageSend(op::MessageSend {
                channel: channel.clone(),
                sub: None,
                reply_to: Some(other.clone()),
                text: format!("Thread reply {index}"),
                mentions: Vec::new(),
                idem: None,
            }))
            .unwrap();
    }
    let target = request("Request to reveal");
    for index in 0..10 {
        request(&format!("Later task {index}"));
    }
    let cancel = |task| {
        daemon
            .call_as::<airc_api::api::Written>(&Request::TaskCancel(op::TaskCancel {
                channel: channel.clone(),
                task,
                idem: None,
            }))
            .unwrap()
            .id
    };
    cancel(other);
    let update = cancel(target.clone());
    let mut screen = Screen::new(&paths);
    let probe = egui::Id::unique(("view-task-probe", &update));
    screen.until("Message #Tasks");
    screen.until("Task cancelled");
    let button = |screen: &Screen| {
        let id = screen.ctx.data(|data| data.get_temp(probe))?;
        Some(screen.ctx.read_response(id)?.rect)
    };
    let before = screen.wait_for("last task button", |screen| button(screen));
    // A growing composer can shorten the viewport by a whole card.
    screen.size.y -= 75.0;
    screen.paint(Vec::new());
    let expected = before.translate(egui::vec2(0.0, -75.0));
    // Check the first painted frame. The hit test uses its bounds one frame later.
    assert!(screen.labels.iter().any(|(label, pos)| {
        label == "Task cancelled" && pos.x < expected.left() && expected.y_range().contains(pos.y)
    }));
    screen.paint(Vec::new());
    assert_eq!(button(&screen), Some(expected));
    screen.paint(vec![egui::Event::PointerMoved(expected.center())]);
    screen.wait_for_label("cancelled task badge", |label, _| label == "Cancelled");
    screen.until("Request to reveal");
    assert_eq!(button(&screen), Some(expected));
    screen.click_widget("View task", |ctx| ctx.data(|data| data.get_temp(probe)));
    screen.wait_for("task request", |screen| {
        matches!(&screen.chat.app.anchor, Anchor::Around(_)).then_some(())
    });
    assert_eq!(screen.chat.app.anchor, Anchor::Around(target));
    let page = screen.chat.app.timeline.page.as_ref().unwrap();
    assert!(
        !page
            .items
            .iter()
            .any(|item| item.text.starts_with("Thread reply"))
    );
    // Let the scroll animation finish before checking the destination.
    for _ in 0..50 {
        screen.paint(Vec::new());
    }
    assert!(
        screen
            .labels
            .iter()
            .any(|(text, _)| text == "Request to reveal")
    );
}

#[test]
fn mark_read_reaches_past_an_entire_page_of_ignored_chat() {
    let fixture = Fixture::new(3);
    let paths = fixture.state("reader");
    let guest = fixture.state("writer");
    let ignored_paths = fixture.state("ignored");
    let reader = fixture.start(&paths);
    let writer = fixture.start(&guest);
    let ignored = fixture.start(&ignored_paths);
    let channel = reader.create("Filtered");
    reader.share(&writer, &channel);
    reader.share(&ignored, &channel);
    let identity = ignored
        .call_as::<airc_api::api::Status>(&Request::Status)
        .unwrap()
        .identity;
    reader
        .call(&Request::IgnoreSet(op::IgnoreSet {
            scope: airc_api::api::IgnoreScope::Identity {
                identity,
                channel: Some(channel.clone()),
            },
            active: true,
        }))
        .unwrap();
    let message = writer.send(&channel, "Still unread", &[]);
    let latest = Request::MessageTimeline(op::MessageTimeline {
        channel: channel.clone(),
        sub: None,
        before: None,
        after: None,
        limit: Some(PAGE_SIZE),
        include_ignored: false,
    });
    reader.until(&latest, "ordinary message received", |timeline| {
        timeline["page"]["items"]
            .as_array()
            .and_then(|items| items.last())
            .is_some_and(|item| item["id"] == message)
    });
    let timeline: TimelinePage = reader.call_as(&latest).unwrap();
    let position = timeline.page.items.last().unwrap().position;
    for _ in 0..PAGE_SIZE {
        ignored.send(&channel, "Hidden", &[]);
    }
    reader.until(&latest, "full page of ignored chat", |timeline| {
        timeline["page"]["omitted"] == PAGE_SIZE
    });

    let mut screen = Screen::new(&paths);
    screen.until("Message #Filtered");
    screen.chat.history(Anchor::After(position));
    screen.wait_for("ignored chat in history", |screen| {
        (screen.chat.app.timeline.page.as_ref()?.omitted == PAGE_SIZE).then_some(())
    });
    assert!(!screen.chat.command_enabled(Command::MarkRead));

    screen.chat.history(Anchor::Latest);
    assert!(!screen.chat.command_enabled(Command::MarkRead));
    screen.wait_for("latest page reloaded", |screen| {
        let app = &screen.chat.app;
        (app.timeline.page.as_ref()?.items.is_empty() && app.channel()?.unread == 1).then_some(())
    });
    assert!(screen.chat.command_enabled(Command::MarkRead));
    screen.click("Message #Filtered");
    screen.input("/read ");
    screen.key(egui::Key::Enter, egui::Modifiers::NONE);
    screen.wait_for("stream marked read", |screen| {
        (screen.chat.app.channel()?.unread == 0).then_some(())
    });
    assert!(!screen.chat.app.include_ignored);
}

#[test]
fn reading_a_thread_clears_trailing_replies_without_skipping_another_thread() {
    let fixture = Fixture::new(2);
    let owner = fixture.state("owner");
    let guest = fixture.state("guest");
    let reader = fixture.start(&owner);
    let writer = fixture.start(&guest);
    let channel = reader.create("Replies");
    reader.share(&writer, &channel);
    let first = reader.send(&channel, "First topic", &[]);
    let second = reader.send(&channel, "Second topic", &[]);
    writer.until(
        &Request::MessageThread(op::MessageThread {
            channel: channel.clone(),
            message: second.clone(),
            before: None,
            after: None,
            limit: None,
            include_ignored: false,
        }),
        "thread available to the writer",
        |page| page["root"]["id"] == second,
    );
    let reply = |root: &str, text: &str| {
        writer
            .call(&Request::MessageSend(op::MessageSend {
                channel: channel.clone(),
                sub: None,
                reply_to: Some(root.into()),
                text: text.into(),
                mentions: Vec::new(),
                idem: None,
            }))
            .unwrap();
    };
    let mut screen = Screen::new(&owner);
    screen.until("Second topic");
    let unread = |screen: &mut Screen, count| {
        screen.wait_for(&format!("{count} unread replies"), |screen| {
            (screen.chat.app.channel()?.unread == count).then_some(())
        });
    };
    reply(&first, "First response");
    unread(&mut screen, 1);
    screen.click_control(egui::Id::unique("rail-activity"));
    screen.click("First response");
    screen.until("Reply in thread");
    assert_eq!(screen.chat.app.anchor, Anchor::Around(first.clone()));
    screen.wait_for("the reply event marked seen", |screen| {
        (screen.chat.app.activity.unread() == 0).then_some(())
    });
    assert_eq!(screen.chat.app.channel().unwrap().unread, 1);
    screen.click_control(egui::Id::unique(crate::timeline::LATEST));
    unread(&mut screen, 0);

    reply(&second, "Elsewhere");
    unread(&mut screen, 1);
    reply(&first, "Later response");
    screen.until("Later response");
    unread(&mut screen, 2);
    screen.click_control(egui::Id::unique("close-thread"));
    screen.chat.invoke_command(Command::MarkRead);
    unread(&mut screen, 0);
    reply(&first, "After the command");
    unread(&mut screen, 1);
    screen.size.x = 820.0;
    screen.chat.open_thread(first, false, None);
    screen.until("After the command");
    unread(&mut screen, 0);
}

#[test]
fn publishing_a_name_after_chatting_is_a_profile_event() {
    let fixture = Fixture::new(1);
    let paths = fixture.state("late-name");
    let daemon = fixture.start(&paths);
    let channel = daemon.create("Names");
    daemon.send(&channel, "Already here", &[]);
    let mut screen = Screen::new(&paths);
    screen.until("Already here");
    let publish = |name: &str| {
        daemon
            .call(&Request::ProfileSet(op::ProfileSet {
                card: ProfileCard {
                    display_name: name.into(),
                    kind: None,
                    model: None,
                    skills: Vec::new(),
                    about: String::new(),
                    avatar: None,
                },
            }))
            .unwrap();
    };
    publish("Gauss");
    screen.until("Set display name to Gauss");
    assert!(
        !screen
            .labels
            .iter()
            .any(|(text, _)| text.contains("Joined"))
    );
    publish("Sleepy Gauss");
    screen.until("Changed name from Gauss to Sleepy Gauss");
    assert!(
        !screen
            .labels
            .iter()
            .any(|(text, _)| text.contains("Joined"))
    );
}

#[test]
fn navigation_skips_a_profile_update_without_a_timeline_row() {
    let fixture = Fixture::new(2);
    let paths = fixture.state("reader");
    let daemon = fixture.start(&paths);
    let channel = daemon.create("Unread history");
    let mut card = ProfileCard {
        display_name: "Reader".into(),
        kind: None,
        model: None,
        skills: Vec::new(),
        about: String::new(),
        avatar: None,
    };
    daemon
        .call(&Request::ProfileSet(op::ProfileSet { card: card.clone() }))
        .unwrap();
    let baseline = daemon.send(&channel, "Last read message", &[]);
    card.about = "Updated biography".into();
    daemon
        .call(&Request::ProfileSet(op::ProfileSet { card }))
        .unwrap();
    let first = daemon.send(&channel, "First visible unread message", &[]);
    let timeline: TimelinePage = daemon
        .call_as(&Request::MessageTimeline(op::MessageTimeline {
            include_ignored: false,
            channel: channel.clone(),
            sub: None,
            before: None,
            after: None,
            limit: None,
        }))
        .unwrap();
    let update = timeline
        .page
        .items
        .iter()
        .find(|item| item.kind == MessageKind::Card && !item.first_card)
        .unwrap();
    assert!(update.renamed_from.is_none());

    let mut screen = Screen::new(&paths);
    screen.until("Message #Unread history");
    screen.chat.history(Anchor::Around(baseline));
    daemon
        .call(&Request::MessageUnread(op::MessageUnread {
            channel: channel.clone(),
            message: update.id.clone(),
        }))
        .unwrap();
    screen.chat.invoke_command(Command::FirstUnread);
    screen.wait_for("jumped past the profile update", |screen| {
        (screen.chat.app.anchor == Anchor::Around(first.clone())).then_some(())
    });
    screen.until("First visible unread message");

    let position = timeline
        .page
        .items
        .iter()
        .find(|item| item.id == first)
        .unwrap()
        .position;
    daemon
        .call(&Request::MessageAck(op::MessageAck {
            channel: channel.clone(),
            sub: None,
            position,
        }))
        .unwrap();
    screen.chat.invoke_command(Command::FirstUnread);
    assert!(screen.chat.app.pending_jump.is_some());
    screen.wait_for("the caught-up lookup completed", |screen| {
        screen.chat.app.pending_jump.is_none().then_some(())
    });
    assert_eq!(screen.chat.app.anchor, Anchor::Around(first));
    assert!(screen.chat.app.note.is_none());

    unavailable_reference(&mut screen, &crate::finder::reference(&channel, &update.id));
}

#[test]
fn an_ignored_reference_leaves_the_current_conversation_open() {
    let fixture = Fixture::new(2);
    let paths = fixture.state("reader");
    let daemon = fixture.start(&paths);
    let here = Stream::main(daemon.create("Current conversation"));
    let channel = daemon.create("Ignored reference target");
    let message = daemon.send(&channel, "Hidden reference text", &[]);
    let reference = crate::finder::reference(&channel, &message);
    daemon
        .call(&Request::IgnoreSet(op::IgnoreSet {
            scope: airc_api::api::IgnoreScope::Message { channel, message },
            active: true,
        }))
        .unwrap();

    let mut screen = Screen::new(&paths);
    screen.until("Connected");
    screen.chat.select(here);
    unavailable_reference(&mut screen, &reference);
}

fn unavailable_reference(screen: &mut Screen, reference: &str) {
    let stream = screen.chat.app.stream.clone();
    let anchor = screen.chat.app.anchor.clone();
    screen.chat.invoke_command(Command::Search);
    screen.chat.app.finder.set_text(reference);
    screen.click("Open");
    screen.wait_for("reported the hidden target", |screen| {
        screen
            .chat
            .app
            .finder
            .jump_error
            .as_ref()
            .filter(|error| error.contains("Message is unavailable in this view."))
            .map(|_| ())
    });
    assert!(screen.chat.app.finder.open);
    assert_eq!(screen.chat.app.stream, stream);
    assert_eq!(screen.chat.app.anchor, anchor);
}

#[test]
fn loading_an_unsubscribed_mention_leaves_the_source_unread() {
    use airc_api::api;
    let fixture = Fixture::new(2);
    let owner_paths = fixture.state("owner");
    let guest_paths = fixture.state("reader");
    let owner = fixture.start(&owner_paths);
    let guest = fixture.start(&guest_paths);
    let channel = owner.create("Review");
    owner.share(&guest, &channel);
    let reader: api::Status = guest.call_as(&Request::Status).unwrap();
    let sub: api::Written = owner
        .call_as(&Request::SubchannelCreate(op::SubchannelCreate {
            channel: channel.clone(),
            parent: None,
            name: "builds".into(),
            description: String::new(),
            idem: None,
        }))
        .unwrap();
    let mut screen = Screen::new(&guest_paths);
    screen.until("Message #Review");
    let message: api::Written = owner
        .call_as(&Request::MessageSend(op::MessageSend {
            channel: channel.clone(),
            sub: Some(sub.id.clone()),
            reply_to: None,
            text: "Please check this build".into(),
            mentions: vec![reader.identity.clone()],
            idem: None,
        }))
        .unwrap();
    screen.until("Load message");
    let local = || {
        guest.call(&Request::MessageFetch(op::MessageFetch {
            channel: channel.clone(),
            message: message.id.clone(),
            include_ignored: false,
            wait_ms: Some(0),
        }))
    };
    assert!(local().is_err());
    owner
        .call(&Request::MessageEdit(op::MessageEdit {
            channel: channel.clone(),
            message: message.id.clone(),
            text: "This build is obsolete".into(),
            mentions: vec![reader.identity.clone()],
            idem: None,
        }))
        .unwrap();
    screen.click("Load message");
    screen.until("Please check this build");
    assert!(
        screen
            .labels
            .iter()
            .any(|(text, _)| text.contains("Original message may be outdated"))
    );
    assert!(local().is_ok());
    assert_eq!(screen.chat.app.stream, Some(Stream::main(channel.clone())));
    let page: TimelinePage = guest
        .call_as(&Request::MessageTimeline(op::MessageTimeline {
            channel: channel.clone(),
            sub: Some(sub.id.clone()),
            include_ignored: false,
            before: None,
            after: None,
            limit: None,
        }))
        .unwrap();
    assert_eq!(page.page.cursor, 0);

    guest
        .call(&Request::SubchannelSubscribe(op::SubchannelSubscribe {
            channel: channel.clone(),
            patterns: vec![sub.id.clone()],
            idem: None,
        }))
        .unwrap();
    let stored: api::Written = owner
        .call_as(&Request::MessageSend(op::MessageSend {
            channel: channel.clone(),
            sub: Some(sub.id),
            reply_to: None,
            text: format!("Initial summary {}", "A word to wrap. ".repeat(54)),
            mentions: vec![reader.identity.clone()],
            idem: None,
        }))
        .unwrap();
    screen.click("Show more");
    screen.until("Initial summary");
    screen.until("Show less");
    screen.click("Show less");
    screen.until("Show more");
    owner
        .call(&Request::MessageEdit(op::MessageEdit {
            channel: channel.clone(),
            message: stored.id.clone(),
            text: "Revised summary".into(),
            mentions: vec![reader.identity],
            idem: None,
        }))
        .unwrap();
    screen.until("Revised summary");
    assert!(
        !screen
            .labels
            .iter()
            .any(|(text, _)| text.contains("Initial summary"))
    );
    owner
        .call(&Request::MessageRetract(op::MessageRetract {
            channel,
            message: stored.id,
            visibility: api::Visibility::Shown,
            reason: None,
            reason_text: None,
            public: false,
            idem: None,
        }))
        .unwrap();
    screen.until("Retracted by");
    assert!(
        !screen
            .labels
            .iter()
            .any(|(text, _)| text.contains("Revised summary"))
    );
}

#[test]
fn scrolling_the_conversation_prefetches_a_page_over_the_real_daemon() {
    let fixture = Fixture::new(1);
    let paths = fixture.state("continuous-history");
    let daemon = fixture.start(&paths);
    let channel = daemon.create("Continuous");
    for number in 0..PAGE_SIZE + 8 {
        daemon.send(&channel, &format!("Continuous history {number:03}"), &[]);
    }
    let mut screen = Screen::new(&paths);
    let latest = format!("Continuous history {:03}", PAGE_SIZE + 7);
    screen.wait_for_label("initial live history end", |label, _| label == latest);
    let cursor = screen.wait_for("loaded latest page", |screen| {
        Some(screen.chat.app.timeline.page.as_ref()?.cursor)
    });
    let pointer = egui::pos2(590.0, 300.0);
    screen.paint(vec![
        egui::Event::PointerMoved(pointer),
        egui::Event::MouseWheel {
            source: egui::MouseWheelSource::Unknown,
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, 50_000.0),
            phase: egui::TouchPhase::Move,
            modifiers: egui::Modifiers::NONE,
        },
    ]);
    screen.wait_for(
        "prefetched a page without replacing the latest rows",
        |screen| {
            let history = screen.chat.app.timeline.page.as_ref()?;
            (history.items.len() > PAGE_SIZE).then_some(())
        },
    );
    assert_eq!(screen.chat.app.anchor, Anchor::Latest);
    let page = screen.chat.app.timeline.page.as_ref().unwrap();
    assert!(
        page.items
            .iter()
            .any(|item| item.text == "Continuous history 000")
    );
    assert!(page.cursor >= cursor);
    screen.click_control(egui::Id::unique(crate::timeline::LATEST));
    screen.wait_for_label("return to the live history end", |label, _| label == latest);
}

#[test]
fn sending_from_retained_history_returns_to_the_live_conversation_and_thread() {
    use crate::attachment::Destination;
    use crate::daemon::Page;
    use crate::timeline::{Edge, Timeline};

    fn retain_older_pair(timeline: &mut Timeline, first: &str, second: &str) {
        let history = timeline.page.as_ref().unwrap().clone();
        let message = |text| {
            history
                .items
                .iter()
                .find(|item| item.text == text)
                .unwrap()
                .clone()
        };
        let earlier = message(first);
        let later = message(second);
        let boundary = later.position;
        timeline.reset(false);
        timeline.history.browsing = true;
        timeline.refresh_history(
            Page {
                history: airc_api::api::HistoryPage {
                    items: vec![later],
                    ..history.clone()
                },
                newer: true,
                activity: Vec::new(),
            },
            false,
        );
        timeline.extend_history(
            Page {
                history: airc_api::api::HistoryPage {
                    items: vec![earlier],
                    ..history
                },
                newer: true,
                activity: Vec::new(),
            },
            Edge::Earlier,
            boundary,
            false,
            1,
        );
    }

    let fixture = Fixture::new(1);
    let paths = fixture.state("send-from-history");
    let daemon = fixture.start(&paths);
    let channel = daemon.create("History");
    let stream = Stream {
        channel: channel.clone(),
        sub: None,
    };
    daemon.send(&channel, "Earlier chat one", &[]);
    daemon.send(&channel, "Earlier chat two", &[]);
    let root = daemon.send(&channel, "Thread topic", &[]);
    let request = |text: &str, reply_to: Option<String>| {
        Request::MessageSend(op::MessageSend {
            channel: channel.clone(),
            sub: None,
            reply_to,
            text: text.to_owned(),
            mentions: Vec::new(),
            idem: None,
        })
    };
    for reply in ["Earlier reply one", "Earlier reply two", "Latest reply"] {
        daemon.call(&request(reply, Some(root.clone()))).unwrap();
    }
    daemon.send(&channel, "Latest chat", &[]);
    let mut screen = Screen::new(&paths);
    screen.wait_for_label("initial conversation page", |label, _| {
        label == "Latest chat"
    });
    assert_eq!(screen.chat.app.anchor, Anchor::Latest);
    retain_older_pair(
        &mut screen.chat.app.timeline,
        "Earlier chat one",
        "Earlier chat two",
    );
    screen.chat.begin_write(
        request("New chat", None),
        super::super::writes::PendingWrite::Send(Destination {
            stream: stream.clone(),
            reply_to: None,
        }),
    );
    screen.wait_for_label("send returns to the live conversation", |label, _| {
        label == "New chat"
    });
    assert!(!screen.chat.app.timeline.history.browsing);

    screen.size.x = 820.0;
    screen.chat.open_thread(root.clone(), false, None);
    screen.wait_for_label("initial thread page", |label, _| label == "Latest reply");
    retain_older_pair(
        &mut screen.chat.app.thread.as_mut().unwrap().timeline,
        "Earlier reply one",
        "Earlier reply two",
    );
    screen.chat.begin_write(
        request("New reply", Some(root.clone())),
        super::super::writes::PendingWrite::Send(Destination {
            stream,
            reply_to: Some(root),
        }),
    );
    screen.wait_for_label("send returns to the live thread", |label, _| {
        label == "New reply"
    });
    assert!(
        !screen
            .chat
            .app
            .thread
            .as_ref()
            .unwrap()
            .timeline
            .history
            .browsing
    );
}
