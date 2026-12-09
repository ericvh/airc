//! Notifications of mentions: Do Not Disturb, muted conversations, the
//! watched conversation, a hidden window, and clicks.

use std::time::{Duration, Instant};

use airc_api::api::{self, Invite, Request, Written};
use airc_daemon::state::Keys;
use egui::RawInput;

use super::fixture::{FixtureApi, Screen};
use super::{Fixture, loopback_ticket};
use crate::app::actions::Action;
use crate::daemon::Stream;
use crate::notify::{Notice, Recording};
use crate::panels::NavAction;
use crate::settings::Settings;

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
    let deadline = Instant::now() + Duration::from_secs(15);
    // The friend can write once its join has synced the channel.
    let written: Written = loop {
        match friend.call_as(&Request::MessageSend {
            channel: channel.to_owned(),
            sub: None,
            text: text.to_owned(),
            mentions: vec![owner_key.to_owned()],
            reply_to: None,
            idem: None,
        }) {
            Ok(written) => break written,
            Err(error) => assert!(Instant::now() < deadline, "{error}"),
        }
        std::thread::sleep(Duration::from_millis(30));
    };
    loop {
        let page: api::ActivityPage = owner
            .call_as(&Request::ActivityList {
                kind: Some(api::ActivityKind::Mention),
                unread_only: true,
                query: None,
                before: None,
                limit: Some(20),
            })
            .unwrap();
        if let Some(item) = page
            .items
            .iter()
            .find(|item| item.target.message == written.id)
        {
            return item.cursor.event.clone();
        }
        assert!(Instant::now() < deadline, "the mention did not sync");
        std::thread::sleep(Duration::from_millis(30));
    }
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
fn mentions_notify_unless_held_back_and_a_click_opens_them() {
    let fixture = Fixture::new(2);
    let owner = fixture.state("owner");
    let friend = fixture.state("friend");
    let owner_api = fixture.start(&owner);
    let friend_api = fixture.start(&friend);
    let owner_key = Keys::public(&owner).unwrap().identity.to_string();
    let create = |name: &str| {
        owner_api
            .call_as::<api::Channel>(&Request::ChannelCreate {
                name: name.into(),
                observers: Vec::new(),
                max_hops: None,
                sub_ttl_ms: None,
                max_subs: None,
                idem: None,
            })
            .unwrap()
            .channel
    };
    let shared = create("Shared");
    let quiet = create("Quiet");
    let invite: Invite = owner_api
        .call_as(&Request::ChannelInvite {
            channel: shared.clone(),
            role: api::Role::Writer,
            history: api::History::Full,
            ttl_ms: 60_000,
            uses: 1,
            name: true,
        })
        .unwrap();
    friend_api
        .call(&Request::ChannelJoin {
            channel: loopback_ticket(&invite),
        })
        .unwrap();
    let shared_stream = Stream::main(shared.clone());
    let quiet_stream = Stream::main(quiet);

    let mut screen = Screen::new(&owner);
    screen.until("Connected");
    screen.chat.select(quiet_stream.clone());
    assert_eq!(Recording::of(&screen.ctx).lock().unwrap().authorized, 1);

    // The first answer marks where new Activity starts.
    let first = mention(&friend_api, &owner_api, &owner_key, &shared, "first");
    let shown = shown_after(&mut screen, &first, true);
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert_eq!(shown[0].id, first);
    assert!(shown[0].title.ends_with(" in #Shared"), "{shown:?}");
    assert_eq!(shown[0].body, "first");

    // Read by another client of the identity: the notification goes.
    owner_api
        .call(&Request::ActivityRead {
            event: Some(first.clone()),
            through: None,
        })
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
    let saved = Settings::load(&owner).unwrap();
    assert!(saved.muted.lists(&shared_stream));
    let muted = mention(&friend_api, &owner_api, &owner_key, &shared, "muted");
    assert!(shown_after(&mut screen, &muted, true).is_empty());
    screen.chat.act(Action::Navigation(NavAction::Mute(
        shared_stream.clone(),
        false,
    )));
    assert!(Settings::load(&owner).unwrap().muted.is_empty());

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
