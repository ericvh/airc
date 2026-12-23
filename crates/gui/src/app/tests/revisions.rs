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
        .call(&Request::ProfileSet(api::op::ProfileSet {
            card: card("Olive"),
        }))
        .unwrap();
    friend_api
        .call(&Request::ProfileSet(api::op::ProfileSet {
            card: card("Frank"),
        }))
        .unwrap();
    owner_api.until(
        &Request::CardList(api::op::CardList {
            channel: shared.clone(),
        }),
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
        .call(&Request::MessageEdit(api::op::MessageEdit {
            channel: shared.clone(),
            message: edited.0.clone(),
            text: "final text".into(),
            mentions: Vec::new(),
            idem: None,
        }))
        .unwrap();
    withdrawn(&mut screen, &edited.1);

    // A retraction does too.
    let retracted = friend_api.send(&shared, "please remove", &[&owner_key]);
    let event = owner_api.mention_event(&retracted);
    notified(&mut screen, &event);
    friend_api
        .call(&Request::MessageRetract(api::op::MessageRetract {
            channel: shared.clone(),
            message: retracted,
            visibility: api::Visibility::Shown,
            reason: None,
            reason_text: None,
            public: false,
            idem: None,
        }))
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
        .call_as::<api::Channel>(&Request::ChannelDirect(api::op::ChannelDirect {
            identity: owner_key.clone(),
        }))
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
        .call(&Request::ProfileSet(api::op::ProfileSet {
            card: card("Frank"),
        }))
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
        .call(&Request::PeerAdd(api::op::PeerAdd {
            addr: airc_api::text::peer_addr(&address),
        }))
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

/// Replay the explicit-fetch fallback with IDs absent from local history.
/// The shared card lookup and the rendered text use the live screen.
fn jump_to_detached(screen: &mut Screen, direct: &str, mut message: api::Message, serial: u64) {
    use crate::app::{JumpSource, PendingJump};
    use crate::daemon::{Anchor, Event, Target};

    message.position = 0;
    message.id = format!("msg:0120{serial:064x}");
    let anchor = Anchor::Detached(message.id.clone());
    screen.chat.app.pending_jump = Some(PendingJump {
        serial,
        source: JumpSource::Search,
    });
    screen.chat.handle(Event::Jump(
        serial,
        Target {
            channel: direct.into(),
            message: message.id.clone(),
            fetch: true,
            activity: None,
        },
        Ok(api::MessageContext {
            sub: None,
            activity: Vec::new(),
            page: api::HistoryPage {
                items: vec![message],
                omitted: 0,
                cursor: 0,
                older: false,
            },
            newer: false,
        }),
    ));
    let key = screen.chat.app.page_key().unwrap();
    assert_eq!(key.anchor, anchor);
    screen.chat.handle(Event::Page(
        key,
        Err(airc_api::client::Error::Api(api::Error::new(
            "not_found",
            "No local context",
        ))),
    ));
}

#[test]
fn dm_references_recheck_shared_membership_for_sends_and_edits() {
    let fixture = Fixture::new(4);
    let alice = fixture.state("alice");
    let bob = fixture.state("bob");
    let charlie = fixture.state("charlie");
    let a = fixture.start(&alice);
    let b = fixture.start(&bob);
    let c = fixture.start(&charlie);
    let bob_key = Keys::public(&bob).unwrap().identity.to_string();
    let charlie_key = Keys::public(&charlie).unwrap().identity.to_string();
    let mut older = a.call(&Request::Status).unwrap();
    assert_eq!(
        older
            .as_object_mut()
            .unwrap()
            .remove("private_dm_references"),
        Some(true.into())
    );
    let mut automatic = vec![charlie_key.clone()];
    crate::daemon::protect_dm_references(&serde_json::from_value(older).unwrap(), &mut automatic);
    assert!(automatic.is_empty());
    let ab = a.create("Alice and Bob");
    a.share(&b, &ab);
    let synced = |group: &str, text: &str| {
        a.until(
            &Request::MessageHistory(api::op::MessageHistory {
                channel: group.into(),
                sub: None,
                before: None,
                include_ignored: false,
                limit: Some(20),
            }),
            text,
            |page| {
                page["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|item| item["text"] == text)
            },
        );
    };
    b.send(&ab, "Bob joined", &[]);
    synced(&ab, "Bob joined");
    let ac = a.create("Alice and Charlie");
    a.share(&c, &ac);
    c.send(&ac, "Charlie joined", &[]);
    synced(&ac, "Charlie joined");
    let direct = a
        .call_as::<api::Channel>(&Request::ChannelDirect(api::op::ChannelDirect {
            identity: bob_key.clone(),
        }))
        .unwrap()
        .channel;
    let message = a.send(&direct, "Ask @Charlie", &[&charlie_key, &bob_key]);
    let activity = Request::IntroductionActivity(api::op::IntroductionActivity { after: None });
    let view = |api: &super::fixture::FixtureApi<'_>| {
        api.call_as::<api::IntroductionActivity>(&activity).unwrap()
    };
    assert_eq!(
        view(&a).suggestion,
        Some([charlie_key.clone(), bob_key.clone()])
    );
    assert!(view(&b).suggestion.is_none() && view(&c).requests.is_empty());
    let mut suggestion = Screen::new(&alice);
    suggestion.until("Connected");
    suggestion.chat.select(Stream::main(direct.clone()));
    suggestion.until("Request introduction");
    suggestion.click("Just mention");
    a.until(&activity, "saved dismissal", |v| {
        v.get("suggestion").is_none()
    });
    drop(suggestion);
    let revisions = Request::MessageRevisions(api::op::MessageRevisions {
        channel: direct.clone(),
        message: message.clone(),
    });
    let edit = |text: &str| {
        a.call(&Request::MessageEdit(api::op::MessageEdit {
            channel: direct.clone(),
            message: message.clone(),
            text: text.into(),
            mentions: vec![charlie_key.clone()],
            idem: None,
        }))
        .unwrap();
    };
    edit("Check with @Charlie");
    let wait = |count| {
        b.until(&revisions, "Bob's decrypted revisions", |reply| {
            reply["items"]
                .as_array()
                .is_some_and(|items| items.len() == count)
        })
    };
    wait(2);
    let decoded: api::Revisions = b.call_as(&revisions).unwrap();
    assert_eq!(decoded.items[0].mentions, std::slice::from_ref(&bob_key));
    assert!(decoded.items[1].mentions.is_empty());
    assert_eq!(decoded.items[1].text, "Check with @Charlie");
    let mut reader = Screen::new(&bob);
    reader.until("Connected");
    reader.chat.select(Stream::main(direct.clone()));
    reader.until("Check with @Charlie");
    a.share(&c, &ab);
    c.send(&ab, "All three", &[]);
    synced(&ab, "All three");
    edit("Late card for @Charlie");
    wait(3);
    reader.until("Late card for @Charlie");
    assert!(
        !reader
            .highlighted
            .iter()
            .any(|(line, _)| line.contains("Late card for @Charlie"))
    );
    c.call(&Request::ProfileSet(api::op::ProfileSet {
        card: card("Charlie"),
    }))
    .unwrap();
    for daemon in [&a, &b] {
        daemon.until(
            &Request::CardList(api::op::CardList {
                channel: ab.clone(),
            }),
            "shared Charlie card",
            |page| {
                page["cards"].as_array().unwrap().iter().any(|card| {
                    card["identity"] == charlie_key && card["display_name"] == "Charlie"
                })
            },
        );
    }
    reader.wait_for("a card arriving after the DM", |screen| {
        screen
            .highlighted
            .iter()
            .any(|(line, word)| line.contains("Late card for @Charlie") && word == "@Charlie")
            .then_some(())
    });
    c.call(&Request::Stop).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while airc_api::local::claim_stopped_daemon(&charlie).is_err() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(25));
    }
    edit("Now ask @Charlie");
    wait(4);
    let decoded: api::Revisions = b.call_as(&revisions).unwrap();
    assert_eq!(
        decoded.items[3].mentions,
        std::slice::from_ref(&charlie_key)
    );
    reader.until("Now ask @Charlie");
    let shared = a.send(&direct, "Update from @Charlie", &[&charlie_key]);
    reader.until("Update from @Charlie");
    let latest: api::Revisions = b
        .call_as(&Request::MessageRevisions(api::op::MessageRevisions {
            channel: direct.clone(),
            message: shared.clone(),
        }))
        .unwrap();
    assert_eq!(latest.items[0].mentions, std::slice::from_ref(&charlie_key));
    let highlighted = |screen: &Screen, text: &str| {
        screen
            .highlighted
            .iter()
            .any(|(body, word)| body.contains(text) && word == "@Charlie")
    };
    let mut sender = Screen::new(&alice);
    sender.until("Connected");
    assert!(!sender.chat.app.direct_names().contains_key(&charlie_key));
    let mut detached = reader.chat.app.timeline.item(&shared).unwrap().clone();
    jump_to_detached(&mut sender, &direct, detached.clone(), 1);
    assert!(sender.chat.app.references.is_some());
    sender.wait_for("the detached signed reference", |screen| {
        highlighted(screen, &detached.text).then_some(())
    });

    detached.mentions.clear();
    jump_to_detached(&mut sender, &direct, detached.clone(), 2);
    sender.until(&detached.text);
    assert!(!highlighted(&sender, &detached.text));
    assert!(sender.chat.app.references.is_none());

    // Both screens must resolve the signed reference from their own
    // daemon, even if the shared group has never been opened here.
    sender.chat.history(crate::daemon::Anchor::Latest);
    sender.until("Update from @Charlie");
    for screen in [&mut reader, &mut sender] {
        screen.wait_for(
            "the signed reference to be highlighted while Charlie is offline",
            |screen| highlighted(screen, "Update from @Charlie").then_some(()),
        );
    }
    // Both keys are eligible, but the name alone selects neither.
    let duplicate_names = |screen: &mut Screen| {
        for key in [&bob_key, &charlie_key] {
            screen.chat.app.names.insert(key.clone(), "Charlie".into());
        }
    };
    duplicate_names(&mut sender);
    let destination = crate::attachment::Destination {
        stream: Stream::main(direct.clone()),
        reply_to: None,
    };
    sender
        .chat
        .app
        .drafts
        .entry(destination.clone())
        .or_default()
        .text = "Ambiguous @Charlie".into();
    sender
        .chat
        .compose(destination, crate::composer::Action::Send);
    reader.until("Ambiguous @Charlie");
    let ambiguous = reader
        .chat
        .app
        .timeline
        .page
        .as_ref()
        .unwrap()
        .items
        .iter()
        .find(|item| item.text == "Ambiguous @Charlie")
        .unwrap();
    assert!(ambiguous.mentions.is_empty());
    let id = ambiguous.id.clone();
    sender.until("Ambiguous @Charlie");
    duplicate_names(&mut sender);
    sender
        .chat
        .act(Action::Message(message::Action::Edit(id.clone())));
    sender.until("Edit message");
    let Content::Edit(form) = &mut sender.chat.app.modal.as_mut().unwrap().content else {
        panic!("expected edit")
    };
    form.text = "Still ambiguous @Charlie".into();
    sender.click("Save edit");
    reader.until("Still ambiguous @Charlie");
    let edits: api::Revisions = b
        .call_as(&Request::MessageRevisions(api::op::MessageRevisions {
            channel: direct.clone(),
            message: id,
        }))
        .unwrap();
    assert_eq!(edits.items.len(), 2);
    assert!(edits.items.iter().all(|item| item.mentions.is_empty()));

    a.call(&Request::ChannelRevoke(api::op::ChannelRevoke {
        channel: ab,
        identity: charlie_key.clone(),
        idem: None,
    }))
    .unwrap();
    edit("Ask @Charlie later");
    wait(5);
    let decoded: api::Revisions = b.call_as(&revisions).unwrap();
    assert!(decoded.items[4].mentions.is_empty());
    reader.until("Ask @Charlie later");
    assert!(!highlighted(&reader, "Ask @Charlie later"));
    assert!(highlighted(&reader, "Update from @Charlie"));
    let c = fixture.start(&charlie);
    c.call(&Request::PeerAdd(api::op::PeerAdd {
        addr: a.call_as::<api::Status>(&Request::Status).unwrap().addr,
    }))
    .unwrap();
    let barrier = a.send(&ac, "Back online", &[&charlie_key]);
    c.mention_event(&barrier);
    let activity: api::ActivityPage = c
        .call_as(&Request::ActivityList(api::op::ActivityList {
            include_mutes: false,
            kind: None,
            unread_only: false,
            query: None,
            before: None,
            limit: Some(100),
        }))
        .unwrap();
    assert!(
        !activity
            .items
            .iter()
            .any(|item| item.target.message == message || item.target.message == shared)
    );
    drop(sender);
    a.call(&Request::Stop).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while airc_api::local::claim_stopped_daemon(&alice).is_err() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(25));
    }
    let a = fixture.start(&alice);
    let reverse = a
        .call_as::<api::Channel>(&Request::ChannelDirect(api::op::ChannelDirect {
            identity: charlie_key.clone(),
        }))
        .unwrap()
        .channel;
    a.send(&reverse, "Ask @Bob", &[&bob_key]);
    assert!(view(&a).suggestion.is_none());
    let mut sender = Screen::new(&alice);
    sender.until("Connected");
    sender.chat.act(Action::Participant(
        crate::participant::PaneAction::Introduce(charlie_key),
    ));
    sender.until("Choose a participant");
}

#[test]
fn desktop_introduction_needs_a_separate_trust_click_on_each_leg() {
    let fixture = Fixture::new(4);
    let alice = fixture.state("alice");
    let bob = fixture.state("bob");
    let charlie = fixture.state("charlie");
    let a = fixture.start(&alice);
    let b = fixture.start(&bob);
    let c = fixture.start(&charlie);
    let key = |who: &super::fixture::FixtureApi<'_>| {
        who.call_as::<api::Status>(&Request::Status)
            .unwrap()
            .identity
    };
    let (bob_key, charlie_key) = (key(&b), key(&c));
    for (name, guest) in [("Bob", &b), ("Charlie", &c)] {
        let group = a.create(name);
        a.share(guest, &group);
        let written = guest.send(&group, "joined", &[]);
        a.until(
            &Request::MessageHistory(api::op::MessageHistory {
                channel: group,
                sub: None,
                before: None,
                limit: Some(20),
                include_ignored: false,
            }),
            "join converged",
            |v| {
                v["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|i| i["id"] == written)
            },
        );
    }
    let direct = a
        .call_as::<api::Channel>(&Request::ChannelDirect(api::op::ChannelDirect {
            identity: bob_key.clone(),
        }))
        .unwrap()
        .channel;
    a.send(&direct, "Ask @Charlie", &[&charlie_key]);
    let mut sender = Screen::new(&alice);
    sender.until("Connected");
    sender.chat.select(Stream::main(direct));
    sender.click("Request introduction");
    sender.until("Introductions");
    let list = Request::IntroductionRequests(api::op::IntroductionRequests { after: None });
    let mut declining = Screen::new(&charlie);
    declining.click("Introductions (1)");
    declining.click("Decline");
    sender.until("An introduction was declined.");
    assert!(
        b.call_as::<api::IntroductionPage>(&list)
            .unwrap()
            .requests
            .is_empty()
    );
    drop(declining);
    let started = a
        .call(&Request::IntroductionStart(api::op::IntroductionStart {
            first: charlie_key.clone(),
            second: bob_key.clone(),
        }))
        .unwrap();
    // A declined exchange is over, so this is a new one.
    assert_eq!(started, serde_json::json!({}));
    let accept = |paths: &airc_daemon::state::Paths, api: &super::fixture::FixtureApi<'_>| {
        let mut screen = Screen::new(paths);
        screen.click("Introductions (1)");
        screen.until("A dishonest introducer could substitute keys.");
        screen.until("No relays to share.");
        screen.click("Accept with primary identity");
        assert_eq!(api.call(&list).unwrap()["requests"][0]["approved"], false);
        screen.click("Trust this introducer to confirm keys for this exchange only");
        screen.click("Accept with primary identity");
        screen.wait_for("approved or already delivered", |s| {
            let page = s.chat.app.workspace.as_ref()?.introductions.as_ref()?;
            (page.requests.iter().any(|r| r.approved)
                || !page.handoffs.is_empty()
                || !page.outcomes.is_empty())
            .then_some(())
        });
        screen
    };
    let mut first = accept(&charlie, &c);
    let mut second = accept(&bob, &b);
    first.until("Contact received");
    second.until("Contact received");
    second.until("Copy endpoint");
    second.until("AiRC connects to this endpoint until its claim expires");
    second.click("New direct message");
    second.until("New direct message");
    // Asking again for the introduced pair sends nothing, and says so.
    sender.chat.act(Action::Participant(
        crate::participant::PaneAction::Introduce(charlie_key),
    ));
    sender.click("Or paste a signing identity");
    sender.input(&bob_key);
    sender.click("Request introduction");
    sender.until("Already requested, so nothing new was sent.");
    for api in [&a, &b, &c] {
        api.call(&Request::Stop).unwrap();
    }
}

#[test]
fn desktop_introduction_shares_relays_only_when_ticked() {
    const RELAY: &str = "https://relay.invalid";
    let fixture = Fixture::new(4);
    let alice = fixture.state("alice");
    let bob = fixture.state("bob");
    let charlie = fixture.state("charlie");
    let relays = || airc_net::Relays::Custom(vec![RELAY.to_owned()]);
    let a = fixture.start(&alice);
    let b = fixture.start_on(&bob, false, relays());
    let c = fixture.start_on(&charlie, false, relays());
    let key = |who: &super::fixture::FixtureApi<'_>| {
        who.call_as::<api::Status>(&Request::Status)
            .unwrap()
            .identity
    };
    let (bob_key, charlie_key) = (key(&b), key(&c));
    for (name, guest) in [("Bob", &b), ("Charlie", &c)] {
        let group = a.create(name);
        a.share(guest, &group);
        let written = guest.send(&group, "joined", &[]);
        a.until(
            &Request::MessageHistory(api::op::MessageHistory {
                channel: group,
                sub: None,
                before: None,
                limit: Some(20),
                include_ignored: false,
            }),
            "join converged",
            |v| {
                v["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|i| i["id"] == written)
            },
        );
    }
    let list = Request::IntroductionRequests(api::op::IntroductionRequests { after: None });
    let start = Request::IntroductionStart(api::op::IntroductionStart {
        first: charlie_key,
        second: bob_key,
    });
    let activity = Request::IntroductionActivity(api::op::IntroductionActivity { after: None });
    // A request reaches Charlie only after both recipients advertised
    // support, so the exchange started after this refusal allows route
    // hints.
    a.call(&start).unwrap();
    c.until(&list, "first request", |v| v["requests"][0].is_object());
    let refused = c.call(&list).unwrap()["requests"][0]["request"].clone();
    c.call(&Request::IntroductionDecline(
        api::op::IntroductionDecline {
            request: refused.as_str().unwrap().to_owned(),
        },
    ))
    .unwrap();
    a.until(&activity, "declined", |v| {
        v["outgoing"][0]["status"] == "Declined"
    });
    a.call(&start).unwrap();
    c.until(&list, "second request", |v| {
        v["requests"][0].is_object() && v["requests"][0]["request"] != refused
    });
    // The private path warns that a shared relay can link the identities.
    let mut private = Screen::new(&charlie);
    private.click("Introductions (1)");
    private.until(RELAY);
    private.click("Share my relays so the other participant can reach me");
    private.click("Accept with a private identity…");
    private.until("A relay you also share with your primary identity can link the two identities.");
    drop(private);
    let accept = |paths: &airc_daemon::state::Paths, share: bool| {
        let mut screen = Screen::new(paths);
        screen.click("Introductions (1)");
        screen.until("For this exchange only. The other participant receives these relays:");
        screen.until(RELAY);
        screen.click("Trust this introducer to confirm keys for this exchange only");
        if share {
            screen.click("Share my relays so the other participant can reach me");
        }
        screen.click("Accept with primary identity");
        screen.wait_for("approved or already delivered", |s| {
            let page = s.chat.app.workspace.as_ref()?.introductions.as_ref()?;
            (page.requests.iter().any(|r| r.approved) || !page.handoffs.is_empty()).then_some(())
        });
        screen
    };
    let mut first = accept(&charlie, true);
    // Bob leaves the choice unticked.
    let mut second = accept(&bob, false);
    second.until("Contact received");
    second.until("The other participant shared these relays.");
    first.until("Contact received");
    let handoffs = |api: &super::fixture::FixtureApi<'_>| {
        api.call_as::<api::IntroductionActivity>(&activity)
            .unwrap()
            .handoffs
    };
    assert_eq!(handoffs(&b)[0].route_hints, [RELAY]);
    assert!(handoffs(&c)[0].route_hints.is_empty());
    for api in [&a, &b, &c] {
        api.call(&Request::Stop).unwrap();
    }
}
