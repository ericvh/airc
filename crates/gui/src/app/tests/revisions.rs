//! Edits, retractions, and moderation notices (ADR 0035), advertised names
//! (ADR 0036), and the update check (ADR 0033), against daemons on
//! loopback.

use std::time::{Duration, Instant};

use airc_api::api::{self, Request};
use airc_daemon::state::Keys;
use egui::Id;

use super::Fixture;
use super::fixture::Screen;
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
    let shared = owner_api.create("Shared");
    let quiet = owner_api.create("Quiet");
    owner_api.share(&friend_api, &shared);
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
    owner_api.until(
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
    let first = friend_api.send(&shared, "first draft", &[&owner_key]);
    let event = owner_api.mention_event(&first);
    // The first answer only marks where new Activity starts.
    let deadline = Instant::now() + Duration::from_secs(15);
    while screen.chat.alerts.newest().is_none() {
        assert!(Instant::now() < deadline, "no Activity was read");
        screen.paint(Vec::new());
        std::thread::sleep(Duration::from_millis(20));
    }
    let edited = if screen.chat.alerts.newest() == Some(event.as_str()) {
        // Read with the first answer: a second mention notifies.
        let second = friend_api.send(&shared, "second draft", &[&owner_key]);
        (second.clone(), owner_api.mention_event(&second))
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
    let retracted = friend_api.send(&shared, "please remove", &[&owner_key]);
    let event = owner_api.mention_event(&retracted);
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
    let own = owner_api.send(&shared, "helo", &[]);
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
    let spam = friend_api.send(&shared, "buy now", &[]);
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
    owner_api.until(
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
    let shared = owner_api.create("Shared");
    owner_api.share(&friend_api, &shared);
    owner_api.until(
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
    // daemon needs, are shown in the settings window.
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
