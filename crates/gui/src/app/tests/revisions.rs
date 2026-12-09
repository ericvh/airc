//! Edits, retractions, and moderation notices (ADR 0035), advertised names
//! (ADR 0036), and the update check (ADR 0033), against daemons on
//! loopback.

use std::time::{Duration, Instant};

use airc_api::api::{self, Invite, Request, Written};
use airc_daemon::state::Keys;
use egui::Id;

use super::fixture::{FixtureApi, Screen};
use super::{Fixture, loopback_ticket};
use crate::app::actions::Action;
use crate::daemon::Stream;
use crate::dialog::Content;
use crate::message;
use crate::notify::Recording;
use crate::panels;

fn card(name: &str) -> api::ProfileCard {
    api::ProfileCard {
        display_name: name.into(),
        kind: None,
        model: None,
        skills: Vec::new(),
        about: String::new(),
        avatar: None,
    }
}

fn create(api: &FixtureApi<'_>, name: &str) -> String {
    api.call_as::<api::Channel>(&Request::ChannelCreate {
        name: name.into(),
        observers: Vec::new(),
        max_hops: None,
        sub_ttl_ms: None,
        max_subs: None,
        idem: None,
    })
    .unwrap()
    .channel
}

/// Invites `guest` to `channel` of `host` and joins it.
fn share(host: &FixtureApi<'_>, guest: &FixtureApi<'_>, channel: &str) {
    let invite: Invite = host
        .call_as(&Request::ChannelInvite {
            channel: channel.to_owned(),
            role: api::Role::Writer,
            history: api::History::Full,
            ttl_ms: 60_000,
            uses: 1,
            name: true,
        })
        .unwrap();
    guest
        .call(&Request::ChannelJoin {
            channel: loopback_ticket(&invite),
        })
        .unwrap();
}

/// Writes `text` from `author`, mentioning `mentions`, once its join has
/// synced the channel.
fn send(author: &FixtureApi<'_>, channel: &str, text: &str, mentions: &[&str]) -> String {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        match author.call_as::<Written>(&Request::MessageSend {
            channel: channel.to_owned(),
            sub: None,
            text: text.to_owned(),
            mentions: mentions.iter().map(|key| (*key).to_owned()).collect(),
            reply_to: None,
            idem: None,
        }) {
            Ok(written) => return written.id,
            Err(error) => assert!(Instant::now() < deadline, "{error}"),
        }
        std::thread::sleep(Duration::from_millis(30));
    }
}

/// Waits until a call of `api` answers with a value `check` accepts.
fn until(
    api: &FixtureApi<'_>,
    request: &Request,
    what: &str,
    check: impl Fn(&serde_json::Value) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while !api.call(request).is_ok_and(|value| check(&value)) {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(30));
    }
}

/// The Activity event of the unread mention of `message`, once listed.
fn mention_event(owner: &FixtureApi<'_>, message: &str) -> String {
    let deadline = Instant::now() + Duration::from_secs(15);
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
            .find(|item| item.target.message == message)
        {
            return item.cursor.event.clone();
        }
        assert!(Instant::now() < deadline, "the mention did not sync");
        std::thread::sleep(Duration::from_millis(30));
    }
}

/// Paints until a notification of `event` was shown.
fn notified(screen: &mut Screen, event: &str) {
    screen.wait_for("the notification", |screen| {
        Recording::of(&screen.ctx)
            .lock()
            .unwrap()
            .shown
            .iter()
            .any(|notice| notice.id == event)
            .then_some(())
    });
}

/// Paints until the notification of `event` was taken back.
fn withdrawn(screen: &mut Screen, event: &str) {
    screen.wait_for("the notification withdrawn", |screen| {
        Recording::of(&screen.ctx)
            .lock()
            .unwrap()
            .withdrawn
            .iter()
            .any(|id| id == event)
            .then_some(())
    });
}

#[test]
fn edits_and_retractions_show_and_take_back_their_notifications() {
    let fixture = Fixture::new(2);
    let owner = fixture.state("owner");
    let friend = fixture.state("friend");
    let owner_api = fixture.start(&owner);
    let friend_api = fixture.start(&friend);
    let owner_key = Keys::public(&owner).unwrap().identity.to_string();
    let friend_key = Keys::public(&friend).unwrap().identity.to_string();
    let shared = create(&owner_api, "Shared");
    let quiet = create(&owner_api, "Quiet");
    share(&owner_api, &friend_api, &shared);
    owner_api
        .call(&Request::ProfileSet {
            card: card("Olive"),
        })
        .unwrap();
    friend_api
        .call(&Request::ProfileSet {
            card: card("Frank"),
        })
        .unwrap();
    until(
        &owner_api,
        &Request::CardList {
            channel: shared.clone(),
        },
        "the friend's card did not sync",
        |value| {
            value["cards"]
                .as_array()
                .is_some_and(|cards| cards.iter().any(|card| card["display_name"] == "Frank"))
        },
    );

    let mut screen = Screen::new(&owner);
    screen.until("Connected");
    // A conversation other than the one written in, so that it notifies.
    screen.chat.select(Stream::main(quiet));
    let first = send(&friend_api, &shared, "first draft", &[&owner_key]);
    let event = mention_event(&owner_api, &first);
    // The first answer only marks where new Activity starts.
    let deadline = Instant::now() + Duration::from_secs(15);
    while screen.chat.alerts.newest().is_none() {
        assert!(Instant::now() < deadline, "no Activity was read");
        screen.paint(Vec::new());
        std::thread::sleep(Duration::from_millis(20));
    }
    let edited = if screen.chat.alerts.newest() == Some(event.as_str()) {
        // Read with the first answer: a second mention notifies.
        let second = send(&friend_api, &shared, "second draft", &[&owner_key]);
        (second.clone(), mention_event(&owner_api, &second))
    } else {
        (first.clone(), event)
    };
    notified(&mut screen, &edited.1);

    // An edit that no longer mentions the owner takes the unread row and
    // its notification back.
    friend_api
        .call(&Request::MessageEdit {
            channel: shared.clone(),
            message: edited.0.clone(),
            text: "final text".into(),
            mentions: Vec::new(),
            idem: None,
        })
        .unwrap();
    withdrawn(&mut screen, &edited.1);

    // A retraction does too.
    let retracted = send(&friend_api, &shared, "please remove", &[&owner_key]);
    let event = mention_event(&owner_api, &retracted);
    notified(&mut screen, &event);
    friend_api
        .call(&Request::MessageRetract {
            channel: shared.clone(),
            message: retracted,
            visibility: api::Visibility::Shown,
            reason: None,
            reason_text: None,
            public: false,
            idem: None,
        })
        .unwrap();
    withdrawn(&mut screen, &event);

    // The conversation shows the edited marker and a placeholder naming the
    // retracting participant.
    screen.chat.select(Stream::main(shared.clone()));
    screen.until("final text");
    screen.until(crate::message::EDITED);
    screen.until("Retracted by Frank");
    assert!(
        !screen
            .labels
            .iter()
            .any(|(label, _)| label.contains("please remove"))
    );

    // The owner edits its own message through the window.
    let own = send(&owner_api, &shared, "helo", &[]);
    screen.until("helo");
    screen
        .chat
        .act(Action::Message(message::Action::Edit(own.clone())));
    screen.until("Edit message");
    if let Some(Content::Edit(form)) = screen
        .chat
        .app
        .modal
        .as_mut()
        .map(|dialog| &mut dialog.content)
    {
        assert_eq!(form.text, "helo");
        form.text = "hello".into();
    } else {
        panic!("the edit dialog did not open");
    }
    screen.click("Save edit");
    screen.wait_for("the edited message", |screen| {
        screen
            .chat
            .app
            .timeline
            .item(&own)
            .filter(|item| item.text == "hello" && item.edited.is_some())
            .map(|_| ())
    });
    // Its edits are listed.
    screen
        .chat
        .act(Action::Message(message::Action::Revisions(own.clone())));
    screen.until("Original · ");
    screen.until("Edit 1, in force · ");
    screen.chat.app.modal = None;

    // An edit refused by the daemon says why in the dialog.
    screen
        .chat
        .act(Action::Message(message::Action::Edit(first)));
    screen.until("Edit message");
    screen.click("Save edit");
    screen.until("This message cannot be edited: you are not its author");
    screen.chat.app.modal = None;

    // As an admin, the owner removes a message of the friend with a
    // reason; the friend's window shows the moderation notice.
    let spam = send(&friend_api, &shared, "buy now", &[]);
    screen.until("buy now");
    screen.chat.act(Action::Message(message::Action::Retract {
        id: spam,
        moderation: true,
    }));
    screen.until("Remove message");
    if let Some(Content::Retract(form)) = screen
        .chat
        .app
        .modal
        .as_mut()
        .map(|dialog| &mut dialog.content)
    {
        form.reason = "spam";
        form.reason_text = "ads \u{202e}here".into();
    } else {
        panic!("the retraction dialog did not open");
    }
    screen.click("Remove");
    screen.until("Removed by moderator Olive");

    let direct = friend_api
        .call_as::<api::Channel>(&Request::ChannelDirect {
            identity: owner_key.clone(),
        })
        .unwrap()
        .channel;
    let mut author = Screen::new(&friend);
    author.until("Connected");
    author.chat.select(Stream::main(direct));
    // The reason is peer text: escaped.
    author.until(
        "A moderator retracted a message by you or your helper. Reason: spam: ads \u{fffd}here",
    );
    author.until("Open retracted message");
    author.click("Open retracted message");
    author.wait_for("the retracted message's channel", |screen| {
        (screen
            .chat
            .app
            .stream
            .as_ref()
            .map(|stream| stream.channel.as_str())
            == Some(shared.as_str()))
        .then_some(())
    });
    assert_ne!(friend_key, owner_key);
    for api in [&owner_api, &friend_api] {
        api.call(&Request::Stop).unwrap();
    }
}

#[test]
fn an_advertised_name_is_unverified_until_a_shared_channel_holds_the_card() {
    let fixture = Fixture::new(2);
    let owner = fixture.state("owner");
    let friend = fixture.state("friend");
    let owner_api = fixture.start_with(&owner, true);
    let friend_api = fixture.start_with(&friend, true);
    friend_api
        .call(&Request::ProfileSet {
            card: card("Frank"),
        })
        .unwrap();
    let status: api::Status = friend_api.call_as(&Request::Status).unwrap();
    let mut address = airc_api::text::parse_peer_addr(&status.addr).unwrap();
    for route in &mut address.direct {
        let ip = if route.is_ipv4() {
            std::net::Ipv4Addr::LOCALHOST.into()
        } else {
            std::net::Ipv6Addr::LOCALHOST.into()
        };
        *route = std::net::SocketAddr::new(ip, route.port());
    }
    owner_api
        .call(&Request::PeerAdd {
            addr: airc_api::text::peer_addr(&address),
        })
        .unwrap();
    until(
        &owner_api,
        &Request::PeerList,
        "the advertised name did not arrive",
        |value| {
            value["peers"].as_array().is_some_and(|peers| {
                peers
                    .iter()
                    .any(|peer| peer["name"] == "Frank" && peer["name_source"] == "advertised")
            })
        },
    );

    let mut screen = Screen::new(&owner);
    screen.until("Connected");
    screen.click_control(Id::unique(panels::DAEMON_STATUS));
    screen.click_top("Peers");
    let row = screen.wait_for_label("Frank · advertised, unverified", |label, _| {
        label == "Frank · advertised, unverified"
    });

    // Once a channel is shared, the card's name takes its place.
    let shared = create(&owner_api, "Shared");
    share(&owner_api, &friend_api, &shared);
    until(
        &owner_api,
        &Request::PeerList,
        "the card did not replace the advertised name",
        |value| {
            value["peers"].as_array().is_some_and(|peers| {
                peers
                    .iter()
                    .any(|peer| peer["name"] == "Frank" && peer["name_source"] == "card")
            })
        },
    );
    // The peer row names the card, and nothing is marked unverified.
    screen.wait_for("the card's name in the peer row", |screen| {
        let named = screen
            .labels
            .iter()
            .any(|(label, at)| label == "Frank" && (at.y - row.y).abs() < 3.0);
        let unverified = screen
            .labels
            .iter()
            .any(|(label, _)| label.contains("unverified"));
        (named && !unverified).then_some(())
    });
    for api in [&owner_api, &friend_api] {
        api.call(&Request::Stop).unwrap();
    }
}

#[test]
fn the_update_question_is_asked_once_and_a_newer_release_shows_in_the_daemon_window() {
    let fixture = Fixture::new(1);
    let owner = fixture.state("owner");
    let owner_api = fixture.start(&owner);
    let mut screen = Screen::new(&owner);
    screen.until("Connected");
    // Tests run no command, and so are not asked by themselves.
    assert!(!screen.chat.updates.asking);
    screen.chat.updates.asking = true;
    screen.until("Check for new AiRC releases once a day?");
    screen.click("Check daily");
    assert!(!screen.chat.updates.asking);
    assert_eq!(screen.chat.preferences.update_check, Some(true));
    let saved = std::fs::read_to_string(owner.gui_settings()).unwrap();
    assert!(saved.contains("  update_check: true\n"), "{saved}");
    screen.paint(Vec::new());
    assert!(
        !screen
            .labels
            .iter()
            .any(|(label, _)| label.contains("once a day?"))
    );

    // Turned off in Preferences.
    let preferences = crate::preferences::Preferences {
        update_check: Some(false),
        ..(*crate::preferences::Preferences::get(&screen.ctx)).clone()
    };
    screen.chat.set_preferences(preferences);
    let saved = std::fs::read_to_string(owner.gui_settings()).unwrap();
    assert!(saved.contains("  update_check: false\n"), "{saved}");

    // A newer release that a check found, and a restart that a foreground
    // daemon needs, are shown in the daemon window.
    crate::update_check::Release {
        latest: "9.9.9".into(),
        newer: true,
        install: Some("brew upgrade --cask airc".into()),
        release_page: "https://github.com/hugoferreira/airc/releases/tag/v9.9.9".into(),
    }
    .store(&screen.ctx);
    // Keep the workspace as it is: no worker reads it again.
    drop(screen.chat.worker.take());
    if let Some(workspace) = screen.chat.app.workspace.as_mut() {
        workspace.identity.restart_needed = Some(api::RestartNeeded {
            version: "9.9.9".into(),
            program: "/Users/me/.local/bin/airc".into(),
        });
    }
    screen.click_control(Id::unique(panels::DAEMON_STATUS));
    screen.until("AiRC 9.9.9 is available");
    screen.until("brew upgrade --cask airc");
    screen.until("Release page");
    screen.until("Restart needed: /Users/me/.local/bin/airc now holds AiRC 9.9.9.");
    owner_api.call(&Request::Stop).unwrap();
}
