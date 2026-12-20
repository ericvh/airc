//! Notifications of mentions: Do Not Disturb, muted conversations, the
//! watched conversation, a hidden window, and clicks.

use std::time::{Duration, Instant};

use airc_api::api::{self, Request};
use airc_daemon::state::Keys;
use egui::RawInput;

use super::Fixture;
use super::fixture::{FixtureApi, Screen};
use crate::app::actions::Action;
use crate::attachment::Destination;
use crate::daemon::{Event, Stream, WriteResult};
use crate::notify::{Notice, Recording};
use crate::panels::{NavAction, RailAction};
use crate::settings::Settings;
use airc_state::settings::SettingsFile;

/// Sends a message from `friend` in `channel` that mentions `owner`, and
/// waits until the owner's daemon lists it in Activity. Returns its
/// Activity event.
fn mention(
    friend: &FixtureApi<'_>,
    owner: &FixtureApi<'_>,
    owner_key: &str,
    channel: &str,
    text: &str,
) -> String {
    owner.mention_event(&friend.send(channel, text, &[owner_key]))
}

/// Paints until the window has read `event` from Activity, and returns
/// the notifications it showed since the last call.
fn shown_after(screen: &mut Screen, event: &str, focused: bool) -> Vec<Notice> {
    let deadline = Instant::now() + Duration::from_secs(15);
    while screen.chat.alerts.newest() != Some(event) {
        assert!(Instant::now() < deadline, "the window did not read {event}");
        screen.paint_input(RawInput {
            focused,
            ..RawInput::default()
        });
        std::thread::sleep(Duration::from_millis(20));
    }
    std::mem::take(&mut Recording::of(&screen.ctx).lock().unwrap().shown)
}

#[test]
fn an_activity_read_failure_is_visible_in_the_compact_pane() {
    let fixture = Fixture::new(2);
    let owner = fixture.state("owner");
    let api = fixture.start(&owner);
    let channel = api.create("Current conversation");
    let missing_event = api.send(&channel, "A message with no Activity event", &[]);
    let stream = Stream::main(channel);

    let mut screen = Screen::new(&owner);
    screen.size.x = 560.0;
    screen.until("Connected");
    screen.chat.select(stream.clone());
    screen.chat.act(Action::Rail(RailAction::Activity));
    screen.until("No matching activity.");
    screen.chat.act(Action::MarkActivityRead(missing_event));
    screen.until("no visible activity with that token");
    assert!(screen.chat.app.activity.open);
    assert_eq!(screen.chat.app.stream, Some(stream));
}

#[test]
fn mentions_notify_unless_held_back_and_a_click_opens_them() {
    let fixture = Fixture::new(2);
    let owner = fixture.state("owner");
    let friend = fixture.state("friend");
    let owner_api = fixture.start(&owner);
    let friend_api = fixture.start(&friend);
    let owner_key = Keys::public(&owner).unwrap().identity.to_string();
    let shared = owner_api.create("Shared");
    let quiet = owner_api.create("Quiet");
    owner_api.share(&friend_api, &shared);
    let shared_stream = Stream::main(shared.clone());
    let quiet_stream = Stream::main(quiet);

    let mut screen = Screen::new(&owner);
    screen.until("Connected");
    screen.chat.select(quiet_stream.clone());
    assert_eq!(Recording::of(&screen.ctx).lock().unwrap().authorized, 1);

    // The first answer marks where new Activity starts: a mention that
    // arrives before it is part of the baseline and raises nothing.
    let deadline = Instant::now() + Duration::from_secs(15);
    while !screen.chat.alerts.answered() {
        assert!(Instant::now() < deadline, "the window read no Activity");
        screen.paint_input(RawInput {
            focused: true,
            ..RawInput::default()
        });
        std::thread::sleep(Duration::from_millis(20));
    }
    let first = mention(&friend_api, &owner_api, &owner_key, &shared, "**first**");
    let shown = shown_after(&mut screen, &first, true);
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert_eq!(shown[0].id, first);
    assert!(shown[0].title.ends_with(" in #Shared"), "{shown:?}");
    assert_eq!(shown[0].body, "first");

    // Read by another client of the identity: the notification goes.
    owner_api
        .call(&Request::ActivityRead(api::op::ActivityRead {
            event: Some(first.clone()),
            through: None,
        }))
        .unwrap();
    screen.wait_for("the read row's notification withdrawn", |screen| {
        Recording::of(&screen.ctx)
            .lock()
            .unwrap()
            .withdrawn
            .contains(&first)
            .then_some(())
    });

    // A muted channel stays unread and raises nothing.
    screen.chat.act(Action::Navigation(NavAction::Mute(
        shared_stream.clone(),
        true,
    )));
    screen.wait_for("the daemon-backed mute", |screen| {
        screen.chat.app.muted.lists(&shared_stream).then_some(())
    });
    let mutes: api::Mutes = owner_api.call_as(&Request::MuteList).unwrap();
    assert_eq!(
        mutes.items,
        [api::Mute {
            channel: shared.clone(),
            sub: None
        }]
    );
    assert!(Settings::load(&owner).unwrap().muted.is_empty());
    let muted = mention(&friend_api, &owner_api, &owner_key, &shared, "muted");
    assert!(shown_after(&mut screen, &muted, true).is_empty());
    screen.chat.act(Action::Navigation(NavAction::Mute(
        shared_stream.clone(),
        false,
    )));
    screen.wait_for("the daemon-backed mute cleared", |screen| {
        (!screen.chat.app.muted.lists(&shared_stream)).then_some(())
    });
    let mutes: api::Mutes = owner_api.call_as(&Request::MuteList).unwrap();
    assert!(mutes.items.is_empty());

    // Do Not Disturb holds every notification back.
    let mut preferences = screen.chat.preferences.clone();
    preferences.do_not_disturb = true;
    screen.chat.set_preferences(preferences.clone());
    assert!(
        std::fs::read_to_string(owner.gui_settings())
            .unwrap()
            .contains("do_not_disturb: true")
    );
    let quiet_time = mention(&friend_api, &owner_api, &owner_key, &shared, "dnd");
    assert!(shown_after(&mut screen, &quiet_time, true).is_empty());
    preferences.do_not_disturb = false;
    screen.chat.set_preferences(preferences);

    // The conversation open in a focused window raises nothing; in a
    // window without focus it does.
    screen.chat.select(shared_stream.clone());
    let watched = mention(&friend_api, &owner_api, &owner_key, &shared, "watched");
    assert!(shown_after(&mut screen, &watched, true).is_empty());
    let unfocused = mention(&friend_api, &owner_api, &owner_key, &shared, "unfocused");
    assert_eq!(shown_after(&mut screen, &unfocused, false).len(), 1);

    // A hidden window runs no frames and still notifies.
    screen.chat.set_visible(false);
    let external_mute = |active| {
        owner_api
            .call(&Request::MuteSet(api::op::MuteSet {
                channel: shared.clone(),
                sub: None,
                active,
            }))
            .unwrap();
    };
    external_mute(true);
    let muted_hidden = mention(
        &friend_api,
        &owner_api,
        &owner_key,
        &shared,
        "hidden and muted",
    );
    let deadline = Instant::now() + Duration::from_secs(15);
    while screen.chat.alerts.newest() != Some(muted_hidden.as_str()) {
        assert!(
            Instant::now() < deadline,
            "a hidden window read no Activity while muted"
        );
        screen.chat.logic();
        std::thread::sleep(Duration::from_millis(30));
    }
    assert!(Recording::of(&screen.ctx).lock().unwrap().shown.is_empty());
    assert!(screen.chat.app.muted.lists(&shared_stream));
    external_mute(false);
    let deadline = Instant::now() + Duration::from_secs(15);
    while screen.chat.app.muted.lists(&shared_stream) {
        assert!(
            Instant::now() < deadline,
            "a hidden window kept stale mute rules"
        );
        screen.chat.logic();
        std::thread::sleep(Duration::from_millis(30));
    }
    assert!(Recording::of(&screen.ctx).lock().unwrap().shown.is_empty());
    let hidden = mention(&friend_api, &owner_api, &owner_key, &shared, "hidden");
    let deadline = Instant::now() + Duration::from_secs(15);
    while screen.chat.alerts.newest() != Some(hidden.as_str()) {
        assert!(
            Instant::now() < deadline,
            "a hidden window read no Activity"
        );
        screen.chat.logic();
        std::thread::sleep(Duration::from_millis(30));
    }
    let shown = std::mem::take(&mut Recording::of(&screen.ctx).lock().unwrap().shown);
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert_eq!(shown[0].body, "hidden");
    screen.chat.set_visible(true);

    // A click opens the conversation of its notification.
    screen.chat.select(quiet_stream);
    screen.paint(Vec::new());
    Recording::of(&screen.ctx)
        .lock()
        .unwrap()
        .clicks
        .push(hidden);
    screen.wait_for("the clicked conversation", |screen| {
        (screen.chat.app.stream.as_ref() == Some(&shared_stream)).then_some(())
    });
    for api in [&owner_api, &friend_api] {
        api.call(&Request::Stop).unwrap();
    }
}

#[test]
fn an_import_reply_after_identity_replacement_records_only_its_original_target() {
    let fixture = Fixture::new(2);
    let owner = fixture.state("mute-target");
    let owner_api = fixture.start(&owner);
    let stream = Stream::main(owner_api.create("Shared"));
    Settings::update(&owner, |settings| settings.muted.set(&stream, true)).unwrap();
    let mut screen = Screen::new(&owner);
    screen.until("Connected");
    let now: api::Status = owner_api.call_as(&Request::Status).unwrap();
    let current_target = crate::settings::MuteTarget {
        location: screen.chat.location(),
        identity: now.identity,
    };
    let original_target = crate::settings::MuteTarget {
        identity: "previous daemon identity".to_owned(),
        ..current_target.clone()
    };
    let rule = api::Mute {
        channel: stream.channel.clone(),
        sub: None,
    };
    screen.chat.handle(Event::MutesChanged(
        1,
        original_target.clone(),
        Ok(crate::daemon::MuteChanges {
            accepted: vec![rule.clone()],
            mutes: Some(api::Mutes { items: vec![rule] }),
            ..crate::daemon::MuteChanges::default()
        }),
    ));
    let saved = Settings::load(&owner).unwrap();
    assert!(
        saved
            .mute_imports
            .pending(&saved.muted, &original_target)
            .is_empty()
    );
    assert!(
        saved
            .mute_imports
            .pending(&saved.muted, &current_target)
            .lists(&stream)
    );
    assert!(screen.chat.app.muted.lists(&stream));
}

/// Paints until the window has shown a notification of a countdown that
/// ended, and returns it.
fn countdown_notice(screen: &mut Screen) -> Notice {
    screen.wait_for("notification of a countdown that ended", |screen| {
        let recording = Recording::of(&screen.ctx);
        let shown = std::mem::take(&mut recording.lock().unwrap().shown);
        shown
            .into_iter()
            .find(|notice| notice.title.starts_with("Countdown ended"))
    })
}

#[test]
fn an_addressed_countdown_reuses_its_write_when_the_answer_is_lost() {
    let fixture = Fixture::new(2);
    let owner = fixture.state("countdown-retry-owner");
    let friend = fixture.state("countdown-retry-friend");
    let owner_api = fixture.start(&owner);
    let friend_api = fixture.start(&friend);
    let channel = owner_api.create("Countdown retries");
    owner_api.share(&friend_api, &channel);
    let mut screen = Screen::new(&owner);
    screen.click("Message #Countdown retries");
    screen.input("/countdown 10m @channel tea");
    let destination = Destination {
        stream: Stream::main(channel.clone()),
        reply_to: None,
    };
    screen
        .chat
        .compose(destination.clone(), crate::composer::Action::Send);
    let deadline = Instant::now() + Duration::from_secs(15);
    let first = loop {
        let event = screen
            .chat
            .worker
            .as_ref()
            .unwrap()
            .events
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .expect("the daemon did not answer the countdown write");
        match event {
            Event::Write(result) => match result.unwrap() {
                WriteResult::Written(written) => break written.id,
                _ => panic!("unexpected countdown write result"),
            },
            event => screen.chat.handle(event),
        }
    };
    // The daemon accepted the write, but the composer sees a lost response.
    screen.chat.handle(Event::Write(Err(std::io::Error::from(
        std::io::ErrorKind::ConnectionReset,
    )
    .into())));
    // A fresh relative countdown would now encode a different second.
    std::thread::sleep(Duration::from_secs(1));
    screen
        .chat
        .compose(destination, crate::composer::Action::Send);
    screen.wait_for("the countdown retry", |_| {
        Settings::load(&owner).unwrap().countdowns.pop()
    });
    let page: api::HistoryPage = owner_api
        .call_as(&Request::MessageHistory(api::op::MessageHistory {
            include_ignored: false,
            channel,
            sub: None,
            before: None,
            limit: None,
        }))
        .unwrap();
    let countdowns: Vec<_> = page
        .items
        .iter()
        .filter(|message| crate::countdown::read(&message.text).is_some())
        .map(|message| message.id.as_str())
        .collect();
    assert_eq!(countdowns, [first]);
}

#[test]
fn a_channel_countdown_without_other_members_stays_local() {
    let fixture = Fixture::new(1);
    let owner = fixture.state("countdown-alone");
    let daemon = fixture.start(&owner);
    let channel = daemon.create("One participant");
    let mut screen = Screen::new(&owner);
    screen.click("Message #One participant");
    screen.input("/countdown 10m @channel tea");
    screen.key(egui::Key::Enter, egui::Modifiers::NONE);
    let countdown = screen.wait_for("kept countdown", |_| {
        Settings::load(&owner).unwrap().countdowns.pop()
    });
    assert_eq!(countdown.text, "@channel tea");
    assert_eq!(countdown.channel, None);
    assert_eq!(countdown.message, None);
    let history: api::HistoryPage = daemon
        .call_as(&Request::MessageHistory(api::op::MessageHistory {
            include_ignored: false,
            channel,
            sub: None,
            before: None,
            limit: None,
        }))
        .unwrap();
    assert!(
        history
            .items
            .iter()
            .all(|item| crate::countdown::read(&item.text).is_none())
    );
}

#[test]
fn an_out_of_view_countdown_ends_according_to_its_revised_message() {
    use crate::countdown::{Countdown, message};

    let fixture = Fixture::new(1);
    let owner = fixture.state("countdown-revision");
    let daemon = fixture.start(&owner);
    let channel = daemon.create("Revised countdowns");
    let quiet = daemon.create("Other conversation");
    let now = airc_api::text::now_ms();
    let due = (now / 1_000 - 1) * 1_000;
    let later = (now / 1_000 + 600) * 1_000;
    let retracted = daemon.send(&channel, &message(due, "retract me"), &[]);
    let edited = daemon.send(&channel, &message(due, "edit me"), &[]);
    daemon
        .call(&Request::MessageRetract(api::op::MessageRetract {
            channel: channel.clone(),
            message: retracted.clone(),
            visibility: api::Visibility::default(),
            reason: None,
            reason_text: None,
            public: false,
            idem: None,
        }))
        .unwrap();
    daemon
        .call(&Request::MessageEdit(api::op::MessageEdit {
            channel: channel.clone(),
            message: edited.clone(),
            text: message(later, "new text and deadline"),
            mentions: Vec::new(),
            idem: None,
        }))
        .unwrap();

    let mut screen = Screen::new(&owner);
    screen.until("Connected");
    screen.chat.select(Stream::main(quiet));
    screen.until("Message #Other conversation");
    for (id, text) in [(retracted, "retract me"), (edited.clone(), "edit me")] {
        // The client still holds the original countdowns, whose due
        // messages are only read when the countdowns end.
        screen
            .chat
            .keep_countdown(Countdown {
                at_ms: due,
                text: text.into(),
                channel: Some(channel.clone()),
                message: Some(id),
            })
            .unwrap();
    }
    let kept = screen.wait_for("both end-time reads", |_| {
        let kept = Settings::load(&owner).unwrap().countdowns;
        kept.iter().all(|timer| timer.at_ms != due).then_some(kept)
    });
    assert_eq!(
        kept,
        [Countdown {
            at_ms: later,
            text: "new text and deadline".into(),
            channel: Some(channel),
            message: Some(edited),
        }]
    );
    let recording = Recording::of(&screen.ctx);
    assert!(recording.lock().unwrap().shown.is_empty());
}

#[test]
fn a_deleted_countdown_rejects_an_older_activity_page_before_settings_are_updated() {
    let fixture = Fixture::new(2);
    let owner = fixture.state("owner");
    let friend = fixture.state("friend");
    let owner_api = fixture.start(&owner);
    let friend_api = fixture.start(&friend);
    let shared = owner_api.create("Shared");
    owner_api.share(&friend_api, &shared);
    let identity = Keys::public(&owner).unwrap().identity.to_string();
    let text = crate::countdown::message(airc_api::text::now_ms() + 60_000, "shared countdown");
    mention(&friend_api, &owner_api, &identity, &shared, &text);
    let page: api::ActivityPage = owner_api
        .call_as(&Request::ActivityList(api::op::ActivityList {
            include_mutes: true,
            kind: None,
            unread_only: true,
            query: None,
            before: None,
            limit: None,
        }))
        .unwrap();
    let mut screen = Screen::new(&owner);
    screen.until("Connected");
    screen.chat.select_mute_target(&identity);
    screen
        .chat
        .handle(Event::Alerts(identity.clone(), Ok(page.clone())));
    assert_eq!(screen.chat.countdowns.running().len(), 1);

    let alternate_spelling = format!(
        "ch:{}",
        shared.strip_prefix("ch:").unwrap().to_ascii_uppercase()
    );
    screen
        .chat
        .handle(Event::CountdownDeleted(alternate_spelling));
    assert!(screen.chat.channel_deleted(&shared));
    assert!(screen.chat.countdowns.running().is_empty());
    screen.chat.handle(Event::Alerts(identity, Ok(page)));
    assert!(screen.chat.channel_deleted(&shared));
    assert!(screen.chat.countdowns.running().is_empty());
    assert!(
        Settings::load(&owner)
            .unwrap()
            .deleted_local_channels
            .is_empty()
    );
}

#[test]
fn a_countdown_notifies_its_author_and_the_members_it_addresses_when_it_ends() {
    let fixture = Fixture::new(2);
    let owner = fixture.state("owner");
    let friend = fixture.state("friend");
    let owner_api = fixture.start(&owner);
    let friend_api = fixture.start(&friend);
    let shared = owner_api.create("Shared");
    owner_api.share(&friend_api, &shared);
    let kept = || Settings::load(&owner).unwrap().countdowns;

    let mut author = Screen::new(&owner);
    let mut reader = Screen::new(&friend);
    reader.until("Connected");
    author.click("Message #Shared");
    author.input("/countdown 4s @channel tea");
    author.key(egui::Key::Enter, egui::Modifiers::NONE);

    // The countdown is one message that states when it ends. The author's
    // client keeps it, and the reader's counts it from Activity.
    let message = author.wait_for("kept countdown", |_| kept().pop()?.message);
    let sent: airc_api::api::Message = owner_api
        .call_as(&Request::MessageFetch(api::op::MessageFetch {
            include_ignored: false,
            channel: shared.clone(),
            message: message.clone(),
            wait_ms: None,
        }))
        .unwrap();
    let (at_ms, text) = crate::countdown::read(&sent.text).unwrap();
    assert_eq!(text, "@channel tea");
    assert_eq!(kept()[0].at_ms / 1000, at_ms / 1000);
    assert_eq!(
        sent.mentions,
        [Keys::public(&friend).unwrap().identity.to_string()]
    );
    author.wait_for_label("line under the message", |label, _| {
        label.starts_with("in ") && label.contains(" · ")
    });
    reader.wait_for("counted countdown", |screen| {
        screen.chat.countdowns.next_ms()
    });

    let notice = countdown_notice(&mut reader);
    assert_eq!(notice.body, "@channel tea");
    let notice = countdown_notice(&mut author);
    assert_eq!(notice.body, "@channel tea");
    assert!(kept().is_empty());
    author.until("Countdown ended: @channel tea");
    author.wait_for_label("line of a countdown that ended", |label, _| {
        label.starts_with("ended · ")
    });

    // A countdown that addresses nobody writes no message.
    author.click("Message #Shared");
    author.input("/countdown 1s biscuits");
    author.key(egui::Key::Enter, egui::Modifiers::NONE);
    assert_eq!(kept().len(), 1);
    assert_eq!(kept()[0].message, None);
    let notice = countdown_notice(&mut author);
    assert_eq!(
        (notice.title.as_str(), notice.body.as_str()),
        ("Countdown ended", "biscuits")
    );
    assert!(kept().is_empty());
    let last = author.chat.app.timeline.page.as_ref().unwrap().items.last();
    assert_eq!(last.unwrap().id, message);

    // Retracting the message ends the countdown for its author and for
    // the members it addresses: neither is notified.
    author.click("Message #Shared");
    author.input("/countdown 4s @channel cake");
    author.key(egui::Key::Enter, egui::Modifiers::NONE);
    let retracted = author.wait_for("kept countdown", |_| kept().pop()?.message);
    let end_ms = kept()[0].at_ms;
    reader.wait_for("counted countdown", |screen| {
        screen.chat.countdowns.next_ms()
    });
    owner_api
        .call(&Request::MessageRetract(api::op::MessageRetract {
            channel: shared.clone(),
            message: retracted,
            visibility: airc_api::api::Visibility::default(),
            reason: None,
            reason_text: None,
            public: false,
            idem: None,
        }))
        .unwrap();
    author.wait_for("countdown gone with its message", |_| {
        kept().is_empty().then_some(())
    });
    reader.wait_for("end of the retracted countdown", |screen| {
        let over = airc_api::text::now_ms() > end_ms + 1500;
        (over && screen.chat.countdowns.next_ms().is_none()).then_some(())
    });
    author.paint(Vec::new());
    for screen in [&author, &reader] {
        let recording = Recording::of(&screen.ctx);
        let shown = &recording.lock().unwrap().shown;
        assert!(
            shown
                .iter()
                .all(|notice| !notice.title.starts_with("Countdown ended")),
            "{shown:?}"
        );
    }

    // The reader's ignore outlives a desktop restart.
    author.click("Message #Shared");
    author.input("/countdown 8s @channel pie");
    author.key(egui::Key::Enter, egui::Modifiers::NONE);
    let ignored = author.wait_for("kept countdown", |_| kept().pop()?.message);
    let end_ms = kept()[0].at_ms;
    reader.wait_for("counted countdown", |screen| {
        screen.chat.countdowns.next_ms()
    });
    reader.click("Message #Shared");
    reader.input("/countdown");
    reader.key(egui::Key::Enter, egui::Modifiers::NONE);
    reader.wait_for_label("row of the received countdown", |label, _| {
        label.ends_with(" · received in #Shared")
    });
    reader.click("Mute");
    reader.until("No countdown is running.");
    let ignores: api::Ignores = friend_api.call_as(&Request::IgnoreList).unwrap();
    assert_eq!(
        ignores.items,
        [api::IgnoreScope::Message {
            channel: shared,
            message: ignored
        }]
    );
    drop(reader);
    let mut reader = Screen::new(&friend);
    reader.until("Connected");
    let notice = countdown_notice(&mut author);
    assert_eq!(notice.body, "@channel pie");
    reader.wait_for("end of the muted countdown", |screen| {
        let over = airc_api::text::now_ms() > end_ms + 1500;
        (over && screen.chat.countdowns.next_ms().is_none()).then_some(())
    });
    {
        let recording = Recording::of(&reader.ctx);
        let shown = &recording.lock().unwrap().shown;
        assert!(
            shown
                .iter()
                .all(|notice| !notice.title.starts_with("Countdown ended")),
            "{shown:?}"
        );
    }

    // `/countdown` alone lists the running countdowns, and cancels one
    // that has no message.
    author.click("Message #Shared");
    author.input("/countdown 1h scones");
    author.key(egui::Key::Enter, egui::Modifiers::NONE);
    assert_eq!(kept().len(), 1);
    author.input("/countdown");
    author.key(egui::Key::Enter, egui::Modifiers::NONE);
    author.until("Countdowns");
    author.until("scones");
    author.wait_for_label("row of the countdown", |label, _| {
        label.starts_with("in 59 min") && label.ends_with(" · for you")
    });
    author.click("Cancel countdown");
    author.until("No countdown is running.");
    assert!(kept().is_empty());
    author.click("Done");
}
