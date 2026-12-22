use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::{Duration, Instant};

use airc_api::api::{self, Invite, Request, Status, Written};
use airc_daemon::{
    identity::{self, Terms},
    state::Keys,
};
use airc_proto::ParticipantKind;
use egui::{Id, Key, Modifiers};

use crate::attachment::Destination;
use crate::daemon::{Anchor, Event, Page, PageKey, Stream};
use crate::panels::{self, Scope};
use crate::theme::short;

const CONVERSATION_LEFT: f32 = 300.0;

mod administration;
mod commands;
mod daemon_window;
mod drop;
mod fixture;
mod navigation;
mod notify;
mod revisions;
use fixture::{Fixture, FixtureApi, Screen};

fn wait_api(client: &FixtureApi<'_>, request: Request, field: &str) {
    let timeout = Instant::now() + Duration::from_secs(15);
    loop {
        let result = client.call_before(&request, timeout);
        if result.is_ok_and(|value| {
            value[field]
                .as_array()
                .is_some_and(|items| !items.is_empty())
        }) {
            return;
        }
        assert!(Instant::now() < timeout, "{field} did not sync");
        std::thread::sleep(Duration::from_millis(30));
    }
}

fn loopback_ticket(invite: &Invite) -> String {
    let mut token = airc_api::text::parse_invite(&invite.invite).unwrap();
    // These daemons share a host. Exercise ticket admission over loopback
    // independently of local-network permissions for the test executable.
    for route in &mut token.addr.direct {
        let ip = if route.is_ipv4() {
            Ipv4Addr::LOCALHOST.into()
        } else {
            Ipv6Addr::LOCALHOST.into()
        };
        *route = SocketAddr::new(ip, route.port());
    }
    token.addr.direct.sort_unstable();
    token.addr.direct.dedup();
    assert!(
        !token.addr.direct.is_empty(),
        "fixture daemon has no direct address"
    );
    airc_api::text::invite(&token)
}

#[test]
fn ignored_chat_uses_settings_and_contextual_header_controls() {
    let fixture = Fixture::new(2);
    let paths = fixture.state("owner");
    let daemon = fixture.start(&paths);
    let clean = daemon.create("Clean channel");
    let channel = daemon.create("Channel with an ignored message");
    let root = daemon.send(&channel, "An ignored message", &[]);
    daemon.send(&channel, "A visible message", &[]);
    let ignore = Request::IgnoreSet(api::op::IgnoreSet {
        scope: api::IgnoreScope::Message {
            channel: channel.clone(),
            message: root.clone(),
        },
        active: true,
    });
    daemon.call(&ignore).unwrap();

    let reveal = Id::unique("conversation-ignored");
    let mut screen = Screen::new(&paths);
    screen.until("Connected");
    screen.chat.select(Stream::main(clean));
    screen.until("Message #Clean channel");
    assert!(screen.ctx.read_response(reveal).is_none());
    assert!(
        !screen
            .labels
            .iter()
            .any(|(label, _)| label == "Ignored chat…")
    );

    screen.chat.select(Stream::main(channel.clone()));
    screen.until("A visible message");
    assert!(
        !screen
            .labels
            .iter()
            .any(|(label, _)| label == "An ignored message")
    );
    screen.click_control(reveal);
    screen.until("An ignored message");
    let revealed = screen.chat.app.timeline.page.clone().unwrap();
    let revealed_key = PageKey {
        archive_proof: None,
        stream: Stream::main(channel.clone()),
        anchor: Anchor::Latest,
        include_ignored: true,
    };

    screen.chat.open_thread(root.clone(), false, None);
    screen.click_control(Id::unique("thread-ignored"));
    assert!(screen.chat.app.timeline.item(&root).is_none());
    screen.chat.handle(Event::Page(
        revealed_key,
        Ok(Page {
            history: revealed,
            newer: false,
            activity: Vec::new(),
        }),
    ));
    assert!(screen.chat.app.timeline.item(&root).is_none());
    screen.wait_for("ignore rules restored", |screen| {
        let page = screen.chat.app.timeline.page.as_ref()?;
        (page.omitted == 1).then_some(())
    });
    screen.click_control(Id::unique("close-thread"));
    screen.click_control(Id::unique("conversation-options"));
    screen.click("Ignored chat…");
    screen.until("Active ignores");
    screen.until("Known owners");
    let remove = Id::unique(("remove-thread-ignore", &channel, &root));
    screen.click_control(remove);
    screen.until("No active ignores");
    screen.until("An ignored message");

    screen.click_control(Id::unique(crate::settings_window::CLOSE));
    daemon.call(&ignore).unwrap();
    screen.click_control(Id::unique(crate::panels::IDENTITY_BUTTON));
    screen.until("Display name");
    screen.click("Ignored chat");
    screen.until("Active ignores");
    screen.wait_for("the restored thread ignore", |screen| {
        screen.ctx.read_response(remove)
    });
}

#[test]
fn hiding_ignored_chat_discards_revealed_search_results() {
    let fixture = Fixture::new(1);
    let paths = fixture.state("ignore-search");
    let daemon = fixture.start(&paths);
    let channel = daemon.create("Ignore and search");
    let hidden = daemon.send(&channel, "A private search result", &[]);
    daemon.send(&channel, "A visible message", &[]);
    daemon
        .call(&Request::IgnoreSet(api::op::IgnoreSet {
            scope: api::IgnoreScope::Message {
                channel,
                message: hidden,
            },
            active: true,
        }))
        .unwrap();
    let mut screen = Screen::new(&paths);
    screen.until("A visible message");
    let search = Id::unique("global-search");
    screen.click_control(search);
    screen.until("Search across conversations");
    screen.input("private search result");
    screen.key(Key::Enter, Modifiers::NONE);
    screen.click("Show 1 ignored matches");
    screen.until("[Ignored] A private search result");
    screen.click_control(Id::unique("close-search"));
    screen.click_control(Id::unique("conversation-ignored"));
    assert!(!screen.chat.app.include_ignored);

    screen.click_control(search);
    screen.until("Search messages");
    assert!(
        !screen
            .labels
            .iter()
            .any(|(label, _)| label.contains("[Ignored] A private search result"))
    );
    screen.key(Key::Enter, Modifiers::NONE);
    screen.until("Show 1 ignored matches");
}

#[test]
fn known_owner_actions_reveal_on_hover_and_focus_and_write_an_owner_ignore() {
    use airc_daemon::owner_history::{draft_enrollment, endorse, submit};
    use egui::{Event, pos2};

    let fixture = Fixture::new(2);
    let paths = fixture.state("reader");
    let owner = fixture.state("owner");
    let recovery = fixture.state("recovery");
    let recovery_key = Keys::public(&recovery).unwrap().identity;
    let statement = draft_enrollment(&owner, vec![recovery_key], 1).unwrap();
    let history = submit(
        &paths,
        &statement,
        vec![
            endorse(&owner, None, &statement).unwrap(),
            endorse(&recovery, None, &statement).unwrap(),
        ],
    )
    .unwrap();
    let daemon = fixture.start(&paths);
    let mut screen = Screen::new(&paths);
    screen.until("Connected");
    let name = "Example owner";
    screen
        .chat
        .app
        .known
        .insert(history.identity.unwrap(), name.into());
    screen.click_control(Id::unique(panels::IDENTITY_BUTTON));
    screen.click("Ignored chat");

    let add = Id::unique(("ignore-owner", &history.owner));
    let row = screen.wait_for_label(name, |label, _| label == name);
    screen.paint(vec![Event::PointerMoved(pos2(0.0, 0.0))]);
    assert!(!screen.ctx.read_response(add).unwrap().sense.senses_click());
    screen.paint(vec![Event::PointerMoved(row)]);
    screen.paint(Vec::new());
    assert!(screen.ctx.read_response(add).unwrap().sense.senses_click());
    screen.click_control(add);

    let remove = Id::unique(("remove-owner-ignore", &history.owner));
    screen.wait_for("the owner's active ignore", |screen| {
        screen.ctx.read_response(remove)
    });
    let ignores: api::Ignores = daemon.call_as(&Request::IgnoreList).unwrap();
    assert_eq!(
        ignores.items,
        [api::IgnoreScope::Owner {
            owner: history.owner
        }]
    );
    screen.paint(vec![Event::PointerGone]);
    screen.paint(Vec::new());
    screen.ctx.memory_mut(|memory| memory.request_focus(remove));
    screen.paint(Vec::new());
    screen.paint(Vec::new());
    assert!(screen.ctx.memory(|memory| memory.has_focus(remove)));
    assert!(
        screen
            .ctx
            .read_response(remove)
            .unwrap()
            .sense
            .senses_click()
    );
    screen.key(Key::Enter, Modifiers::NONE);
    screen.until("No active ignores");
    screen.until(name);
}

#[test]
fn rail_controls_stay_separate_when_the_window_height_changes() {
    let fixture = Fixture::new(2);
    let paths = fixture.state("owner");
    let _daemon = fixture.start(&paths);
    let mut screen = Screen::new(&paths);
    screen.until("Connected");

    let controls = [
        "rail-home",
        "rail-direct",
        "rail-unread",
        "rail-activity",
        "rail-later",
        panels::JOIN,
        panels::CREATE_MENU,
        panels::IDENTITY_BUTTON,
    ];
    let layout =
        |screen: &Screen| controls.map(|id| screen.ctx.read_response(Id::unique(id)).unwrap());
    let [width, height] = crate::settings::Window::MIN.size();
    for height in [780.0, height] {
        screen.size = egui::vec2(width, height);
        screen.paint(Vec::new());
        screen.paint(Vec::new());
        let buttons = layout(&screen);
        assert!(buttons.last().unwrap().rect.bottom() <= height);
        for (id, button) in controls.into_iter().zip(&buttons) {
            assert_eq!(button.rect, button.interact_rect, "{id} was clipped");
        }
        for pair in buttons.windows(2) {
            assert!(pair[0].rect.bottom() <= pair[1].rect.top(), "{pair:?}");
        }
    }

    // Zoom can leave the rail with fewer logical points than the native minimum.
    screen.size.y = 300.0;
    screen.paint(Vec::new());
    screen.paint(Vec::new());
    let [home, .., new, profile] = layout(&screen);
    assert!(profile.rect.bottom() <= screen.size.y, "{profile:?}");
    assert_ne!(new.interact_rect, new.rect, "expected the rail to overflow");
    screen.paint(vec![
        egui::Event::PointerMoved(home.rect.center()),
        egui::Event::MouseWheel {
            source: egui::MouseWheelSource::Unknown,
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -300.0),
            phase: egui::TouchPhase::Move,
            modifiers: Modifiers::NONE,
        },
    ]);
    screen.wait_for("visible New button", |screen| {
        let [.., new, after] = layout(screen);
        assert_eq!(profile.rect, after.rect);
        (new.rect == new.interact_rect && new.rect.bottom() <= after.rect.top()).then_some(())
    });
    screen.click_control(Id::unique(panels::CREATE_MENU));
    screen.click("New channel");
    screen.until("Create a channel");
}

#[test]
fn graphical_channel_lifecycle_runs_headless_against_three_daemons() {
    let fixture = Fixture::new(3);
    let owner = fixture.state("owner");
    let observer = fixture.state("observer");
    let agent = fixture.state("agent");
    let agent_key = Keys::public(&agent).unwrap().identity;
    let delegation = identity::delegate(
        &owner,
        None,
        &agent_key,
        Terms {
            kind: ParticipantKind::Agent,
            may_delegate: false,
            channels: Vec::new(),
            not_after_ms: None,
        },
        0,
    )
    .unwrap();
    identity::adopt(&agent, &delegation, 0).unwrap();

    let owner_api = fixture.start(&owner);
    let observer_api = fixture.start(&observer);
    let agent_api = fixture.start(&agent);
    let observer_status: Status = observer_api.call_as(&Request::Status).unwrap();

    let mut screen = Screen::new(&owner);
    screen.until("Connected");
    screen.click_control(Id::unique(panels::CREATE_MENU));
    screen.click("New channel");
    screen.until("Create a channel");
    screen.input("Release workflow");
    screen.click("One contact token per line");
    screen.input(&observer_status.contact);
    screen.click("Create channel");
    screen.until("Message #Release workflow");

    screen.click_control(Id::unique("rail-direct"));
    screen.until("No direct messages yet");
    screen.click_control(Id::unique("rail-unread"));
    assert!(screen.chat.app.scope == Scope::Unread);
    screen.click_control(Id::unique("rail-home"));
    assert!(screen.chat.app.scope == Scope::Home);
    assert!(
        screen
            .chat
            .app
            .stream
            .as_ref()
            .is_some_and(|item| item.sub.is_none())
    );

    // The owner uses the graphical invitation form. The agent consumes the
    // ticket through its normal local API.
    let agent_invite = screen.invite(false);
    let channel = agent_invite.channel.clone();
    agent_api
        .call(&Request::ChannelJoin(api::op::ChannelJoin {
            channel: loopback_ticket(&agent_invite),
        }))
        .unwrap();
    let observer_invite = screen.invite(true);
    let mut reader = Screen::new(&observer);
    reader.until("Connected");
    reader.click_control(Id::unique(panels::JOIN));
    reader.until("Join a channel");
    reader.input(&loopback_ticket(&observer_invite));
    reader.click("Join channel");
    reader.until("You have read-only access.");

    screen.click("Message #Release workflow");
    screen.input("First line");
    screen.key(Key::Enter, Modifiers::SHIFT);
    screen.input("Second line");
    screen.click_control(Id::unique("send-message"));
    screen.until("Saved on this daemon");
    screen.until("Second line");
    reader.until("Second line");
    let sent: api::HistoryPage = owner_api
        .call_as(&Request::MessageHistory(api::op::MessageHistory {
            include_ignored: false,
            channel: channel.clone(),
            sub: None,
            before: None,
            limit: Some(1),
        }))
        .unwrap();
    assert_eq!(sent.items[0].text, "First line\nSecond line");

    screen.create_subchannel("release", "Release workflow  /  release");
    let sub = screen.create_subchannel("build", "Release workflow  /  release  /  build");
    let send_context = |client: &FixtureApi<'_>, text: &str| -> Written {
        client
            .call_as(&Request::MessageSend(api::op::MessageSend {
                channel: channel.clone(),
                sub: Some(sub.clone()),
                text: text.to_owned(),
                mentions: Vec::new(),
                reply_to: None,
                idem: None,
            }))
            .unwrap()
    };
    let previous = send_context(&owner_api, "Started smoke tests");
    screen.click("Message #release.build");
    screen.input("Smoke tests passed");
    screen.key(Key::Enter, Modifiers::NONE);
    screen.wait_for("smoke test message in the timeline", |screen| {
        screen
            .chat
            .app
            .timeline
            .page
            .as_ref()?
            .items
            .iter()
            .any(|item| item.text == "Smoke tests passed")
            .then_some(())
    });
    let nested: api::HistoryPage = owner_api
        .call_as(&Request::MessageHistory(api::op::MessageHistory {
            include_ignored: false,
            channel: channel.clone(),
            sub: Some(sub.clone()),
            before: None,
            limit: Some(1),
        }))
        .unwrap();
    assert_eq!(nested.items[0].text, "Smoke tests passed");
    let next = send_context(&owner_api, "Packaged the build");
    screen.paint(Vec::new());
    let main = screen
        .labels
        .iter()
        .find(|(label, pos)| pos.x < CONVERSATION_LEFT && label.starts_with("Release workflow"))
        .unwrap()
        .1;
    screen.click_at(main);
    assert!(
        screen
            .chat
            .app
            .stream
            .as_ref()
            .is_some_and(|stream| stream.sub.is_none())
    );

    screen.click_control(Id::unique("global-search"));
    screen.until("Search across conversations");
    screen.input("SMOKE TESTS PASSED");
    screen.key(Key::Enter, Modifiers::NONE);
    screen.until("Smoke tests passed");
    screen.click_control(Id::unique(("search-results", nested.items[0].id.as_str())));
    screen.until("Release workflow  /  release  /  build");
    assert_eq!(
        screen.chat.app.stream.as_ref().unwrap().sub.as_ref(),
        Some(&sub)
    );
    let context = screen.chat.app.timeline.page.as_ref().unwrap();
    assert_eq!(
        context
            .items
            .iter()
            .map(|item| item.id.as_str())
            .collect::<Vec<_>>(),
        [
            previous.id.as_str(),
            nested.items[0].id.as_str(),
            next.id.as_str()
        ],
    );
    assert_eq!(
        screen.chat.app.anchor,
        Anchor::Around(nested.items[0].id.clone())
    );
    screen.click_control(egui::Id::unique(crate::timeline::LATEST));

    owner_api
        .call(&Request::MessageSend(api::op::MessageSend {
            channel: channel.clone(),
            sub: Some(sub.clone()),
            text: "Review thread started".to_owned(),
            mentions: Vec::new(),
            reply_to: Some(nested.items[0].id.clone()),
            idem: None,
        }))
        .unwrap();
    screen.until("1 reply");
    screen.click("1 reply");
    screen.until("Review thread started");
    assert_eq!(
        screen.chat.app.thread.as_ref().unwrap().root.as_ref(),
        Some(&nested.items[0].id)
    );
    screen.click("Reply in thread");
    screen.click_control(Id::unique("send-thread-reply").with(("format", "Bold")));
    screen.input("Verified");
    screen.key(Key::ArrowRight, Modifiers::NONE);
    screen.key(Key::ArrowRight, Modifiers::NONE);
    screen.input(" from the discussion");
    screen.click_control(Id::unique("send-thread-reply"));
    screen.until("Verified from the discussion");
    assert!(
        screen
            .chat
            .app
            .timeline
            .page
            .as_ref()
            .unwrap()
            .items
            .iter()
            .all(|item| !item.text.contains("from the discussion"))
    );
    let thread: api::ThreadPage = owner_api
        .call_as(&Request::MessageThread(api::op::MessageThread {
            include_ignored: false,
            channel: channel.clone(),
            message: nested.items[0].id.clone(),
            before: None,
            after: None,
            limit: None,
        }))
        .unwrap();
    assert_eq!(thread.replies.len(), 2);
    assert_eq!(thread.replies[1].text, "**Verified** from the discussion");
    screen.click_control(Id::unique("close-thread"));
    screen.wait_for("thread to close", |screen| {
        screen.chat.app.thread.is_none().then_some(())
    });

    let message = &nested.items[0].id;
    for emoji in ["👍", "🎉"] {
        owner_api
            .call(&Request::MessageReact(api::op::MessageReact {
                channel: channel.clone(),
                message: message.clone(),
                emoji: emoji.to_owned(),
                active: true,
                idem: None,
            }))
            .unwrap();
    }
    screen.click_reaction(message, "🎉");
    let remaining = [api::EmojiReaction {
        emoji: "👍".to_owned(),
        count: 1,
        reactors: vec![
            owner_api
                .call_as::<Status>(&Request::Status)
                .unwrap()
                .identity,
        ],
        mine: true,
    }];
    screen.wait_for("only the thumbs-up reaction remains", |_| {
        let page: api::TimelinePage = owner_api
            .call_as(&Request::MessageTimeline(api::op::MessageTimeline {
                include_ignored: false,
                channel: channel.clone(),
                sub: Some(sub.clone()),
                before: None,
                after: None,
                limit: None,
            }))
            .unwrap();
        let activity = page
            .activity
            .iter()
            .find(|activity| &activity.message == message)?;
        (activity.reactions == remaining).then_some(())
    });

    let elsewhere = observer_api.create("Observer workspace");
    reader.chat.select(Stream::main(elsewhere));
    reader.until("Message #Observer workspace");
    let send_mention =
        |client: &FixtureApi<'_>, text: &str, destination: Option<String>| -> Written {
            client
                .call_as(&Request::MessageSend(api::op::MessageSend {
                    channel: channel.clone(),
                    sub: destination,
                    text: text.to_owned(),
                    mentions: vec![observer_status.identity.clone()],
                    reply_to: None,
                    idem: None,
                }))
                .unwrap()
        };
    let incoming = send_mention(&owner_api, "Can you check this build?", Some(sub.clone()));
    reader.click_control(Id::unique("rail-activity"));
    reader.until("Mention in a sub-channel");
    reader.wait_for("Activity context below the message preview", |reader| {
        let (_, preview) = reader
            .labels
            .iter()
            .find(|(text, _)| text == "Mention in a sub-channel")?;
        let (_, context) = reader
            .labels
            .iter()
            .find(|(text, _)| text.starts_with("Mention · #Release workflow"))?;
        (context.y > preview.y).then_some(())
    });
    let activity: api::ActivityPage = observer_api
        .call_as(&Request::ActivityList(api::op::ActivityList {
            include_mutes: false,
            kind: Some(api::ActivityKind::Mention),
            unread_only: true,
            query: None,
            before: None,
            limit: Some(1),
        }))
        .unwrap();
    let event = &activity.items[0].cursor.event;
    let selected = reader.chat.app.stream.clone();
    let anchor = reader.chat.app.anchor.clone();
    reader.click_control(Id::unique(("activity-mark-read", event.as_str())));
    reader.wait_for(
        "Activity marked read without opening the message",
        |screen| (screen.chat.app.activity.unread() == 0).then_some(()),
    );
    assert_eq!(reader.chat.app.stream, selected);
    assert_eq!(reader.chat.app.anchor, anchor);
    reader.click_control(Id::unique(("activity-results", event.as_str())));
    reader.until("Can you check this build?");
    assert_eq!(
        reader.chat.app.stream.as_ref().unwrap().sub.as_ref(),
        Some(&sub)
    );
    assert_eq!(
        reader.chat.app.anchor,
        Anchor::Detached(incoming.id.clone())
    );
    assert!(reader.chat.app.timeline.item(&incoming.id).is_some());
    assert!(!reader.chat.command_enabled(crate::commands::Command::Watch));

    observer_api
        .call(&Request::SubchannelSubscribe(
            api::op::SubchannelSubscribe {
                channel: channel.clone(),
                patterns: vec![sub.clone()],
                idem: None,
            },
        ))
        .unwrap();
    let after_mention = send_context(&owner_api, "Ready for installation");
    reader.until("Ready for installation");
    assert_eq!(reader.chat.app.anchor, Anchor::Around(incoming.id.clone()));
    assert!(reader.chat.command_enabled(crate::commands::Command::Watch));
    for id in [&next.id, &incoming.id, &after_mention.id] {
        assert!(reader.chat.app.timeline.item(id).is_some());
    }
    assert!(reader.chat.app.activity.open);
    assert!(!reader.chat.app.finder.open);
    let activity: api::ActivityPage = observer_api
        .call_as(&Request::ActivityList(api::op::ActivityList {
            include_mutes: false,
            kind: Some(api::ActivityKind::Mention),
            unread_only: false,
            query: Some("Can you check this build?".into()),
            before: None,
            limit: None,
        }))
        .unwrap();
    assert_eq!(activity.items.len(), 1);
    assert_eq!(activity.items[0].cursor.event, *event);
    assert!(!activity.items[0].unread);
    assert_eq!(
        observer_api
            .call(&Request::MessageRead(api::op::MessageRead {
                include_ignored: false,
                channel: channel.clone(),
                sub: Some(sub.clone()),
                after: None,
                max_bytes: None,
                wait_ms: 0,
                ack: false,
                limit: Some(1),
            }))
            .unwrap()["cursor"],
        0
    );
    reader.click_control(Id::unique("close-activity"));
    reader.paint(Vec::new());

    let preview = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        90,
        48,
        image::Rgba([18, 108, 184, 255]),
    ));
    let mut file = std::io::Cursor::new(Vec::new());
    preview
        .write_to(&mut file, image::ImageFormat::Png)
        .unwrap();
    let attached: Written = owner_api
        .call_as(&Request::MessageAttach(api::op::MessageAttach {
            channel: channel.clone(),
            sub: Some(sub.clone()),
            text: "Build report attachment".to_owned(),
            reply_to: None,
            data: airc_api::text::hex(&file.into_inner()),
            media_type: Some("image/png".to_owned()),
            name: Some("build-report.png".to_owned()),
            idem: None,
        }))
        .unwrap();
    screen.until("build-report.png");
    let deadline = Instant::now() + Duration::from_secs(10);
    while !screen.chat.app.previews.ready_for_message(&attached.id) {
        assert!(
            Instant::now() < deadline,
            "visible image should load through the daemon"
        );
        screen.paint(Vec::new());
        std::thread::sleep(Duration::from_millis(20));
    }

    let task: Written = owner_api
        .call_as(&Request::TaskRequest(api::op::TaskRequest {
            channel: channel.clone(),
            text: "Review the release fixture".to_owned(),
            mentions: Vec::new(),
            deadline_ms: None,
            idem: None,
        }))
        .unwrap();
    wait_api(
        &agent_api,
        Request::TaskList(api::op::TaskList {
            channel: channel.clone(),
            state: None,
        }),
        "tasks",
    );
    agent_api
        .call(&Request::TaskProgress(api::op::TaskProgress {
            channel: channel.clone(),
            task: task.id,
            text: "Verification running".to_owned(),
            mentions: Vec::new(),
            idem: None,
        }))
        .unwrap();
    let owner_status: Status = owner_api.call_as(&Request::Status).unwrap();
    let contract: Written = owner_api
        .call_as(&Request::ContractDeclare(api::op::ContractDeclare {
            channel: channel.clone(),
            name: "Release gate".to_owned(),
            arbiter: owner_status.identity.clone(),
            lease_ms: 120_000,
            slots: 1,
            margin_ms: 0,
            idem: None,
        }))
        .unwrap();
    wait_api(
        &agent_api,
        Request::ContractList(api::op::ContractList {
            channel: channel.clone(),
        }),
        "contracts",
    );
    agent_api
        .call(&Request::LeaseRequest(api::op::LeaseRequest {
            channel: channel.clone(),
            contract: contract.id,
            token: "smoke-suite".to_owned(),
            auto_renew: false,
            idem: None,
        }))
        .unwrap();

    screen.click_control(Id::unique("conversation-details"));
    screen.click("Tasks");
    screen.until("Review the release fixture");
    screen.click("Leases");
    screen.until("smoke-suite");
    screen.click("Members");
    screen.until("Permanent observer");
    let agent = agent_key.to_string();
    screen.until(short(&agent));

    // The member's menu opens its profile, built from the channels both
    // are in: the agent's owner is this identity, which is a member here.
    screen.click_control(Id::unique(("member-options", Some(agent.as_str()))));
    screen.click("Show participant");
    screen.until("Channels you share");
    screen.until("# Release workflow");
    screen.until("Accountable owner");
    screen.until("Delegated as agent");
    let profile = screen.wait_for("the agent's profile", |screen| {
        screen.chat.app.participant.as_ref()?.profile.clone()
    });
    assert_eq!(profile.identity, agent);
    assert_eq!(profile.owner, owner_status.identity);
    assert!(profile.owner_link.is_some());
    assert_eq!(profile.channels.len(), 1);
    assert!(profile.channels[0].member.is_some());
    // `participant_get` answers what the assembly from three lists per channel,
    // used with a daemon without it, gives.
    let mut client = airc_api::client::Client::connect(&owner).unwrap();
    let participant = airc_api::participant::get(&mut client, &agent).unwrap();
    assert_eq!(
        participant,
        airc_api::participant::read(&mut client, &agent).unwrap()
    );
    let shown = crate::participant::Participant::from(participant);
    assert_eq!(
        (
            &shown.identity,
            &shown.owner,
            &shown.owner_link,
            shown.channels.len()
        ),
        (&profile.identity, &profile.owner, &profile.owner_link, 1)
    );
    // Opening the details again closes the profile.
    screen.click_control(Id::unique("conversation-details"));
    assert!(screen.chat.app.participant.is_none());
    if !screen.chat.app.details_open {
        screen.click_control(Id::unique("conversation-details"));
    }
    screen.click("Members");
    screen.until(short(&agent));

    // A member's name opens the direct channel with it. The channel is
    // listed before a message is written, and the first message creates
    // its key.
    let group = screen.chat.app.stream.clone().unwrap();
    screen.click(short(&agent));
    let direct = screen.wait_for("the direct channel", |screen| {
        let channel = screen.chat.app.channel()?;
        (channel.peer.as_deref() == Some(agent.as_str())).then(|| channel.channel.clone())
    });
    screen.until("Direct messages");
    let composer = screen.wait_for_label("the composer", |label, _| label.starts_with("Message "));
    screen.click_at(composer);
    screen.input("Only for the agent");
    screen.click_control(Id::unique("send-message"));
    screen.until("Only for the agent");
    wait_api(
        &agent_api,
        Request::MessageHistory(api::op::MessageHistory {
            include_ignored: false,
            channel: direct.clone(),
            sub: None,
            before: None,
            limit: Some(10),
        }),
        "items",
    );
    // The same name leads to the same channel.
    screen.chat.select(group.clone());
    screen.chat.direct(agent.clone(), None);
    screen.paint(Vec::new());
    assert_eq!(screen.chat.app.stream.as_ref().unwrap().channel, direct);
    screen.chat.select(group);
    screen.click_control(Id::unique("conversation-details"));
    screen.click("Members");
    screen.until(short(&agent));
    screen.click_control(Id::unique(("member-options", Some(agent.as_str()))));
    screen.click("Remove member…");
    screen.until("Remove a member");
    screen.click("Remove member");
    let timeout = Instant::now() + Duration::from_secs(10);
    loop {
        screen.paint(Vec::new());
        if screen
            .chat
            .app
            .group
            .as_ref()
            .is_some_and(|group| !group.members.iter().any(|m| m.identity == agent))
        {
            break;
        }
        assert!(
            Instant::now() < timeout,
            "the GUI member list did not reflect the revoke"
        );
        std::thread::sleep(Duration::from_millis(30));
    }
    for api in [&observer_api, &agent_api, &owner_api] {
        api.call(&Request::Stop).unwrap();
    }
}

#[test]
fn the_composer_sends_images_with_previews_in_subchannels_and_threads() {
    let fixture = Fixture::new(2);
    let paths = fixture.state("owner");
    let api = fixture.start(&paths);
    let channel = api.create("Image review");
    let mut screen = Screen::new(&paths);
    screen.until("Message #Image review");
    let sub = screen.create_subchannel("builds", "Image review  /  builds");

    let image_path = fixture.root.path().join("build-report.png");
    image::RgbaImage::from_pixel(90, 48, image::Rgba([18, 108, 184, 255]))
        .save(&image_path)
        .unwrap();
    let stream = Stream {
        channel,
        sub: Some(sub.clone()),
    };
    let destination = Destination {
        stream: stream.clone(),
        reply_to: None,
    };
    let send_button = Id::unique("send-message");
    screen.until("Message #");
    assert!(!screen.ctx.read_response(send_button).unwrap().enabled());

    // Headless input starts at the path a native picker would return.
    screen
        .chat
        .stage_image(destination.clone(), image_path.clone());
    screen.until("build-report.png");
    screen.click_control(send_button.with("remove-image"));
    assert!(screen.chat.app.drafts[&destination].image.is_none());
    assert!(!screen.ctx.read_response(send_button).unwrap().enabled());
    let invalid_path = fixture.root.path().join("invalid.png");
    std::fs::write(&invalid_path, b"not a PNG").unwrap();
    screen.chat.stage_image(destination.clone(), invalid_path);
    screen.until("Choose a PNG");
    assert!(!screen.ctx.read_response(send_button).unwrap().enabled());

    screen
        .chat
        .stage_image(destination.clone(), image_path.clone());
    screen.until("build-report.png");
    screen.click_control(send_button);
    let deadline = Instant::now() + Duration::from_secs(10);
    let attached = loop {
        screen.paint(Vec::new());
        if let Some(item) = screen.chat.app.timeline.page.as_ref().and_then(|page| {
            page.items.iter().find(|item| {
                item.attachments
                    .iter()
                    .any(|file| file.name.as_deref() == Some("build-report.png"))
            })
        }) && screen.chat.app.previews.ready_for_message(&item.id)
        {
            assert_eq!(item.text, "");
            assert_eq!(item.sub.as_ref(), Some(&sub));
            assert_eq!(item.attachments[0].media_type, "image/png");
            break item.id.clone();
        }
        assert!(
            Instant::now() < deadline,
            "sent image should preview in its stream"
        );
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(screen.chat.app.drafts[&destination].image.is_none());
    screen.until("build-report.png");
    assert!(screen.ctx.data(|data| {
        data.get_temp::<Id>(Id::unique(("patch-attachment-probe", &attached)))
            .is_none()
    }));

    screen.chat.open_thread(attached.clone(), true, None);
    screen.until("Reply in thread");
    let thread_destination = Destination {
        stream,
        reply_to: Some(attached.clone()),
    };
    let reply_path = fixture.root.path().join("thread-image.png");
    std::fs::copy(image_path, &reply_path).unwrap();
    screen
        .chat
        .stage_image(thread_destination.clone(), reply_path);
    screen.until("thread-image.png");
    screen.input("Image with a caption");
    screen.click_control(Id::unique("send-thread-reply"));
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        screen.paint(Vec::new());
        let thread = screen.chat.app.thread.as_ref().unwrap();
        if let Some(item) = thread.timeline.page.as_ref().and_then(|page| {
            page.items
                .iter()
                .find(|item| item.text == "Image with a caption")
        }) && screen.chat.app.previews.ready_for_message(&item.id)
        {
            assert_eq!(item.refers_to.as_ref(), Some(&attached));
            assert_eq!(item.sub.as_ref(), Some(&sub));
            assert_eq!(
                item.attachments[0].name.as_deref(),
                Some("thread-image.png")
            );
            assert!(screen.ctx.data(|data| {
                data.get_temp::<Id>(Id::unique(("patch-attachment-probe", &item.id)))
                    .is_none()
            }));
            assert!(screen.chat.app.timeline.item(&item.id).is_none());
            break;
        }
        assert!(
            Instant::now() < deadline,
            "sent image should preview in its thread"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(screen.chat.app.drafts[&thread_destination].image.is_none());
    screen.click_control(Id::unique("close-thread"));

    api.call(&Request::Stop).unwrap();
}

#[test]
fn an_ordinary_attachment_saves_only_complete_original_bytes() {
    let fixture = Fixture::new(2);
    let paths = fixture.state("owner");
    let api = fixture.start(&paths);
    let channel = api.create("Files");
    let mut screen = Screen::new(&paths);
    screen.until("Message #Files");
    let source = fixture.root.path().join("original.bin");
    let bytes = b"attachment\0with binary data";
    std::fs::write(&source, bytes).unwrap();
    screen.chat.stage_attachment(
        Destination {
            stream: Stream::main(channel.clone()),
            reply_to: None,
        },
        source,
        crate::attachment::Mode::File,
    );
    screen.until("original.bin");
    screen.click_control(Id::unique("send-message"));
    let (message, reference) = screen.wait_for("the binary attachment on the timeline", |screen| {
        let item = screen
            .chat
            .app
            .timeline
            .page
            .as_ref()?
            .items
            .iter()
            .find(|item| !item.attachments.is_empty())?;
        Some((item.id.clone(), item.attachments[0].clone()))
    });
    assert_eq!(reference.name.as_deref(), Some("original.bin"));

    let output = fixture.root.path().join("saved.bin");
    let mut wrong_length = reference.clone();
    wrong_length.size += 1;
    assert!(screen.chat.lookup(crate::daemon::Query::SaveAttachment(
        channel.clone(),
        message.clone(),
        wrong_length,
        output.clone(),
    )));
    screen.until("Could not read a verified copy of the attachment.");
    assert!(!output.exists());

    assert!(screen.chat.lookup(crate::daemon::Query::SaveAttachment(
        channel.clone(),
        message.clone(),
        reference.clone(),
        output.clone(),
    )));
    screen.until("Saved original to");
    assert_eq!(std::fs::read(&output).unwrap(), bytes);
    std::fs::write(&output, b"existing content").unwrap();

    screen.chat.app.note = None;
    assert!(screen.chat.lookup(crate::daemon::Query::SaveAttachment(
        channel.clone(),
        message.clone(),
        reference.clone(),
        output.clone(),
    )));
    screen.until("Could not save the attachment:");
    assert_eq!(std::fs::read(output).unwrap(), b"existing content");

    drop(screen.chat.worker.take());
    let output = fixture.root.path().join("not saved.bin");
    screen.chat.picking = Some((
        super::Picked::SaveAttachment {
            channel,
            message,
            attachment: reference,
        },
        crate::picker::Pending::chosen(output.clone()),
    ));
    screen.chat.poll_picker();
    assert_eq!(
        screen
            .chat
            .app
            .note
            .as_ref()
            .map(|(text, error)| (text.as_str(), *error)),
        Some(("Could not start saving the attachment.", true))
    );
    assert!(!output.exists());
}

#[test]
fn tasks_can_be_requested_reported_and_cancelled_from_the_inspector() {
    let fixture = Fixture::new(2);
    let paths = fixture.state("owner");
    let api = fixture.start(&paths);
    let channel = api.create("Tasks review");
    let mut screen = Screen::new(&paths);
    screen.until("Message #Tasks review");
    screen.click_control(Id::unique("conversation-details"));
    screen.click("Tasks");
    screen.click("New task…");
    screen.click("Task request");
    screen.input("Verify the task interface");
    screen.click("Create task");
    screen.until("Verify the task interface");
    let list = Request::TaskList(api::op::TaskList {
        channel,
        state: None,
    });
    let tasks = api.call(&list).unwrap();
    let task = tasks["tasks"][0]["task"].as_str().unwrap();
    let menu = Id::unique(("task-options", task));
    screen.click_control(menu);
    screen.click("Report progress…");
    screen.click("Progress report");
    screen.input("Verified in the inspector");
    screen.click("Post progress");
    screen.until("Open · 1 updates");
    screen.click_control(menu);
    screen.click("Cancel task…");
    screen.click("Cancel task");
    screen.until("Cancelled · 1 updates");
    assert_eq!(api.call(&list).unwrap()["tasks"][0]["state"], "cancelled");
}

#[test]
fn an_eligible_owner_casts_a_ballot_from_the_desktop() {
    let fixture = Fixture::new(2);
    let paths = fixture.state("owner");
    let api = fixture.start(&paths);
    let channel = api.create("Votes");
    let _: Written = api
        .call_as(&Request::VoteDeclare(api::op::VoteDeclare {
            channel: channel.clone(),
            name: "Approve the fixture proposal".into(),
            deadline_ms: airc_api::text::now_ms() + 60_000,
            options: api::QuorumOptions::default(),
            idem: None,
        }))
        .unwrap();
    let mut screen = Screen::new(&paths);
    screen.until("Message #Votes");
    screen.click_control(Id::unique("conversation-details"));
    screen.click("Leases");
    screen.click("Approve the fixture proposal");
    screen.until("Ballot for owner");
    screen.click("Approve");
    screen.click("Cast ballot");
    let status: Status = api.call_as(&Request::Status).unwrap();
    screen.wait_for("daemon records an owner ballot", |_| {
        let listed = api
            .call(&Request::VoteList(api::op::VoteList {
                channel: channel.clone(),
            }))
            .unwrap();
        (listed["quorums"][0]["ballots"][&status.owner] == true).then_some(())
    });
}

#[test]
fn reading_from_first_unread_and_opening_a_reference_preserve_the_cursor() {
    let fixture = Fixture::new(2);
    let paths = fixture.state("reader");
    let api = fixture.start(&paths);
    let channel = api.create("Unread history");
    let baseline = api.send(&channel, "Last read message", &[]);
    let first = api.send(&channel, "First unread message", &[]);
    for index in 0..=crate::daemon::PAGE_SIZE {
        api.send(&channel, &format!("Later message {index}"), &[]);
    }
    let read = Request::MessageRead(api::op::MessageRead {
        include_ignored: false,
        channel: channel.clone(),
        sub: None,
        after: None,
        limit: Some(1),
        wait_ms: 0,
        ack: false,
        max_bytes: None,
    });
    let mut screen = Screen::new(&paths);
    screen.until("Message #Unread history");
    screen.chat.history(Anchor::Around(baseline.clone()));
    api.call(&Request::MessageUnread(api::op::MessageUnread {
        channel,
        message: first.clone(),
    }))
    .unwrap();
    let cursor = api.call(&read).unwrap()["cursor"].clone();
    screen
        .chat
        .invoke_command(crate::commands::Command::FirstUnread);
    screen.wait_for(
        "jumped to the first unread message outside the latest page",
        |screen| (screen.chat.app.anchor == Anchor::Around(first.clone())).then_some(()),
    );
    assert_eq!(api.call(&read).unwrap()["cursor"], cursor);

    screen.chat.act(super::actions::Action::Message(
        crate::message::Action::CopyReference(baseline.clone()),
    ));
    screen.paint(Vec::new());
    let reference = screen.copied_text.take().unwrap();
    screen.chat.invoke_command(crate::commands::Command::Search);
    screen.until("Search across conversations");
    screen.input(&reference);
    screen.click("Open");
    screen.wait_for("opened the copied reference", |screen| {
        (screen.chat.app.anchor == Anchor::Around(baseline.clone())).then_some(())
    });
    assert_eq!(api.call(&read).unwrap()["cursor"], cursor);

    let remote = fixture.state("other");
    let other = fixture.start(&remote);
    let private = other.create("Private reference");
    let secret = other.send(&private, "Text the reader cannot see", &[]);
    screen.chat.invoke_command(crate::commands::Command::Search);
    screen
        .chat
        .app
        .finder
        .set_text(&crate::finder::reference(&private, &secret));
    screen.click("Open");
    screen.wait_for("unavailable reference is reported", |screen| {
        screen.chat.app.finder.jump_error.as_ref().map(|_| ())
    });
    assert_eq!(screen.chat.app.anchor, Anchor::Around(baseline));
    assert!(
        !screen
            .labels
            .iter()
            .any(|(label, _)| label.contains("Text the reader cannot see"))
    );
}

#[test]
fn join_explains_expiry_and_an_unreachable_inviter() {
    let fixture = Fixture::new(2);
    let owner = fixture.state("issuer");
    let reader = fixture.state("joiner");
    let issuer = fixture.start(&owner);
    let _reader = fixture.start(&reader);
    let channel = issuer.create("Invited");
    let invite: Invite = issuer
        .call_as(&Request::ChannelInvite(api::op::ChannelInvite {
            channel,
            role: api::Role::Writer,
            history: api::History::New,
            ttl_ms: 120_000,
            uses: 1,
            name: false,
        }))
        .unwrap();
    let usable = loopback_ticket(&invite);
    let mut ticket = airc_api::text::parse_invite(&usable).unwrap();
    ticket.expires_ms = 1;
    let expired = airc_api::text::invite(&ticket);
    let mut screen = Screen::new(&reader);
    screen.until("Connected");
    screen.click_control(Id::unique(panels::JOIN));
    screen.click("invite:…");
    screen.input(&expired);
    screen.click("Join channel");
    screen.until("Ask the inviter for a new one.");
    let error = screen
        .chat
        .app
        .modal
        .as_ref()
        .unwrap()
        .error
        .as_deref()
        .unwrap();
    assert!(!error.contains(&expired));
    screen.click("Cancel");

    issuer.call(&Request::Stop).unwrap();
    screen.click_control(Id::unique(panels::JOIN));
    screen.click("invite:…");
    screen.input(&usable);
    screen.click("Join channel");
    screen.until("The inviter could not be reached.");
}

#[test]
fn the_desktop_cancels_a_pending_compact_join() {
    let fixture = Fixture::new(2);
    let owner = airc_state::Paths::at(fixture.root.path().join("issuer"));
    let reader = airc_state::Paths::at(fixture.root.path().join("joiner"));
    for paths in [&owner, &reader] {
        Keys::create_with_suite(paths, airc_crypto::suites::Hybrid::ID, None).unwrap();
    }
    let issuer = fixture.start(&owner);
    let joiner = fixture.start(&reader);
    let channel = issuer.create("Invited");
    let invite: Invite = issuer
        .call_as(&Request::ChannelInviteCompact(
            api::op::ChannelInviteCompact {
                channel: channel.clone(),
                role: api::Role::Writer,
                history: api::History::New,
                ttl_ms: 120_000,
                uses: 1,
            },
        ))
        .unwrap();
    let mut token = airc_api::text::compact::parse_invitation(&invite.invite).unwrap();
    token.capability.direct = vec!["192.0.2.1:443".parse().unwrap()];
    let channel_token = airc_api::text::compact::invitation(&token).unwrap();
    assert!(matches!(
        joiner.call(&Request::ChannelJoin(api::op::ChannelJoin { channel: channel_token })),
        Err(airc_api::client::Error::Api(error)) if error.code == "compact_route"
    ));

    let mut screen = Screen::new(&reader);
    screen.until("Connected");
    screen.chat.select(Stream::main(channel.clone()));
    screen.click("Cancel join");
    screen.until("Ask the inviter for a valid invitation.");
    assert!(
        !screen
            .labels
            .iter()
            .any(|(label, _)| label == "Cancel join")
    );
    assert!(matches!(
        joiner.call(&Request::ChannelJoinResume(api::op::ChannelJoinResume { channel })),
        Err(airc_api::client::Error::Api(error)) if error.code == "compact_refused"
    ));
}

#[test]
fn empty_workspace_centers_its_actions_beneath_the_heading() {
    let fixture = Fixture::new(2);
    let paths = fixture.state("owner");
    let api = fixture.start(&paths);
    let mut screen = Screen::new(&paths);
    let heading = screen.wait_for_label("Open a conversation", |label, _| {
        label == "Open a conversation"
    });
    let caption = screen.wait_for_label("caption", |label, _| {
        label == "Create a channel or join with an invitation."
    });
    let create = screen.wait_for_label("Create channel", |label, _| label == "Create channel");
    let join = screen.wait_for_label("Join a channel", |label, _| label == "Join a channel");
    let row = f32::midpoint(create.x, join.x);
    assert!(
        (row - heading.x).abs() < 12.0,
        "actions centered at {row}, heading at {}",
        heading.x
    );
    assert!(create.x < join.x && (create.y - join.y).abs() < 1.0);
    assert!(
        create.y > caption.y && create.y - caption.y < 60.0,
        "actions at y {}, caption at y {}",
        create.y,
        caption.y
    );
    api.call(&Request::Stop).unwrap();
}

#[test]
fn the_profile_window_publishes_a_name_and_a_status_and_keeps_preferences() {
    let fixture = Fixture::new(2);
    let paths = fixture.state("owner");
    let api = fixture.start(&paths);
    let channel = api.create("studio");
    let mut screen = Screen::new(&paths);
    screen.until("Connected");
    let avatar = screen
        .ctx
        .read_response(Id::unique(panels::IDENTITY_BUTTON))
        .unwrap()
        .rect
        .center();
    screen.paint(vec![egui::Event::PointerMoved(avatar)]);
    for pressed in [true, false] {
        screen.paint(vec![egui::Event::PointerButton {
            pos: avatar,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        }]);
    }
    screen.click("Copy contact token");
    let identity: Status = api.call_as(&Request::Status).unwrap();
    assert_eq!(
        screen.copied_text.as_deref(),
        Some(identity.contact.as_str())
    );
    assert!(screen.chat.app.settings.is_none());

    screen.click_control(Id::unique(panels::IDENTITY_BUTTON));
    screen.until("No display name");

    screen.click("How others see you");
    screen.input("Ada Lovelace");
    screen.click("Save profile");
    screen.until("Saved and published to 1 channel.");
    let profile: api::ProfileState = api.call_as(&Request::ProfileGet).unwrap();
    assert_eq!(
        profile.card.map(|card| card.display_name),
        Some("Ada Lovelace".to_owned())
    );

    screen.click("Status");
    screen.click("Focusing");
    screen.click("Set status");
    screen.until("Saved and published to 1 channel.");
    let profile: api::ProfileState = api.call_as(&Request::ProfileGet).unwrap();
    let status = profile.status.unwrap();
    assert_eq!(
        (status.emoji.as_deref(), status.text.as_str()),
        (Some("🎧"), "Focusing")
    );
    let hours =
        (status.until_ms.unwrap() as i64 - jiff::Timestamp::now().as_millisecond()) / 3_600_000;
    assert!((3..=4).contains(&hours), "{hours}");
    #[derive(serde::Deserialize)]
    struct Statuses {
        statuses: Vec<api::MemberStatus>,
    }
    let listed: Statuses = api
        .call_as(&Request::StatusList(api::op::StatusList { channel }))
        .unwrap();
    assert_eq!(listed.statuses[0].status.text, "Focusing");

    screen.click("Appearance");
    screen.click("2:05 PM");
    screen.until("Accent colour");
    let saved = std::fs::read_to_string(paths.gui_settings()).unwrap();
    assert!(saved.contains("clock: 12-hour"), "{saved}");

    screen.click("Identity");
    screen.until("This identity is its own owner");
    screen.click_control(Id::unique(crate::settings_window::CLOSE));
    api.call(&Request::Stop).unwrap();
}

#[test]
fn a_hidden_window_reads_nothing_until_it_shows_again() {
    let fixture = Fixture::new(2);
    let paths = fixture.state("owner");
    let api = fixture.start(&paths);
    let channel = api.create("quiet");
    let mut screen = Screen::new(&paths);
    screen.until("Message #quiet");

    screen.chat.set_visible(false);
    screen.paint(Vec::new());
    std::thread::sleep(Duration::from_millis(100));
    api.send(&channel, "sent while hidden", &[]);
    let until = Instant::now() + Duration::from_millis(1500);
    while Instant::now() < until {
        screen.paint(Vec::new());
        assert!(
            !screen
                .labels
                .iter()
                .any(|(label, _)| label.contains("sent while hidden")),
            "a hidden window read the new message"
        );
        std::thread::sleep(Duration::from_millis(30));
    }

    screen.chat.set_visible(true);
    screen.until("sent while hidden");
    api.call(&Request::Stop).unwrap();
}

#[test]
fn closing_search_and_activity_cancels_only_its_own_jump() {
    use super::{JumpSource, PendingJump, actions::Action};
    use crate::finder::FinderAction;

    let fixture = Fixture::new(1);
    let paths = fixture.state("pane-jumps");
    let mut screen = Screen::new(&paths);
    screen.chat.app.activity.open = true;
    screen.chat.app.pending_jump = Some(PendingJump {
        serial: 1,
        source: JumpSource::Activity,
    });
    screen.chat.act(Action::Finder(FinderAction::Close));
    assert!(screen.chat.app.jumping(JumpSource::Activity));
    screen.chat.act(Action::CloseActivity);
    assert!(screen.chat.app.pending_jump.is_none());

    screen.chat.app.pending_jump = Some(PendingJump {
        serial: 2,
        source: JumpSource::Search,
    });
    screen.chat.act(Action::CloseActivity);
    assert!(screen.chat.app.jumping(JumpSource::Search));
    screen.chat.act(Action::Finder(FinderAction::Close));
    assert!(screen.chat.app.pending_jump.is_none());
}

#[test]
fn participant_ignores_are_reversible_by_scope_without_opening_the_dm() {
    use egui::{Event, PointerButton};

    let fixture = Fixture::new(2);
    let owner = fixture.state("owner");
    let friend = fixture.state("friend");
    let owner_api = fixture.start(&owner);
    let friend_api = fixture.start(&friend);
    let peer = Keys::public(&friend).unwrap().identity.to_string();
    let shared = owner_api.create("Shared");
    owner_api.share(&friend_api, &shared);
    let chat = friend_api.send(&shared, "Confirming shared membership", &[]);
    let open_dm = Request::ChannelDirect(api::op::ChannelDirect {
        identity: peer.clone(),
    });
    owner_api.until(&open_dm, "the friend confirmed its encryption key", |_| {
        true
    });
    let direct: api::Channel = owner_api.call_as(&open_dm).unwrap();

    let mut screen = Screen::new(&owner);
    screen.until("Connected");
    screen.chat.select(Stream::main(shared.clone()));
    screen.until("Message #Shared");

    let dm_row = |screen: &mut Screen| {
        screen.wait_for_label("the DM row", |label, at| {
            label == short(&peer) && at.x < CONVERSATION_LEFT
        })
    };
    let open_menu = |screen: &mut Screen| {
        screen.paint(vec![Event::PointerGone]);
        let row = dm_row(screen);
        screen.paint(vec![Event::PointerMoved(row)]);
        for pressed in [true, false] {
            screen.paint(vec![Event::PointerButton {
                pos: row,
                button: PointerButton::Secondary,
                pressed,
                modifiers: Modifiers::NONE,
            }]);
        }
    };
    let enabled = |screen: &Screen, label: &str| {
        let id = screen
            .ctx
            .data(|data| data.get_temp::<Id>(crate::ignores::action_probe(label)))?;
        screen
            .ctx
            .read_response(id)
            .map(|response| response.enabled())
    };
    let badge_id = Id::unique(("dm-ignore-badge", direct.channel.as_str()));
    let local = api::IgnoreScope::Identity {
        identity: peer.clone(),
        channel: Some(direct.channel),
    };
    let everywhere = api::IgnoreScope::Identity {
        identity: peer.clone(),
        channel: None,
    };
    let check =
        |screen: &mut Screen, expected: &[&api::IgnoreScope], hint: Option<&'static str>| {
            screen.wait_for("the selected participant ignores", |screen| {
                let list = crate::ignores::known(&screen.chat.app.ignores)?;
                (list.items.len() == expected.len()
                    && expected.iter().all(|scope| list.items.contains(scope)))
                .then_some(())
            });
            assert_eq!(screen.chat.app.stream, Some(Stream::main(shared.clone())));
            assert_eq!(
                screen
                    .ctx
                    .data(|data| data.get_temp::<Option<&'static str>>(badge_id)),
                Some(hint)
            );
        };
    let dm = Some("Ignored in this DM");
    let all = Some("Ignored in all channels");
    let both = Some("Ignored in this DM and in all channels");
    open_menu(&mut screen);
    screen.click("Ignore participant in this DM");
    check(&mut screen, &[&local], dm);
    open_menu(&mut screen);
    screen.click("Ignore participant in all channels");
    check(&mut screen, &[&local, &everywhere], both);

    // Removing the broader rule leaves the DM rule in place.
    open_menu(&mut screen);
    screen.click("Unignore participant in all channels");
    check(&mut screen, &[&local], dm);
    screen.until("Confirming shared membership");
    open_menu(&mut screen);
    screen.click("Unignore participant in this DM");
    check(&mut screen, &[], None);

    // A DM covered only by the global rule has no local rule to remove.
    open_menu(&mut screen);
    screen.click("Ignore participant in all channels");
    check(&mut screen, &[&everywhere], all);
    open_menu(&mut screen);
    screen.until("Unignore participant in all channels");
    assert_eq!(
        enabled(&screen, "Ignore participant in this DM"),
        Some(false)
    );
    screen.key(egui::Key::Escape, Modifiers::NONE);

    // A revealed message offers the same scope as the sidebar.
    screen.click_control(Id::unique("conversation-ignored"));
    screen.until("Confirming shared membership");
    screen.click_widget("the revealed message's menu", |ctx| {
        ctx.data(|data| data.get_temp::<Id>(Id::unique(("message-menu-probe", &chat))))
    });
    screen.click("Unignore…");
    screen.until("Unignore author in all channels");
    assert_eq!(
        enabled(&screen, "Ignore author in this channel"),
        Some(false)
    );
    screen.click("Unignore author in all channels");
    check(&mut screen, &[], None);

    // Other clients can add rules in either order. Both stay removable.
    for scope in [&everywhere, &local] {
        owner_api
            .call(&Request::IgnoreSet(api::op::IgnoreSet {
                scope: scope.clone(),
                active: true,
            }))
            .unwrap();
    }
    check(&mut screen, &[&local, &everywhere], both);
    open_menu(&mut screen);
    screen.click("Unignore participant in this DM");
    check(&mut screen, &[&everywhere], all);
    owner_api
        .call(&Request::IgnoreSet(api::op::IgnoreSet {
            scope: everywhere,
            active: false,
        }))
        .unwrap();
    check(&mut screen, &[], None);
    open_menu(&mut screen);
    screen.wait_for("both cleared actions are enabled", |screen| {
        (enabled(screen, "Ignore participant in this DM") == Some(true)
            && enabled(screen, "Ignore participant in all channels") == Some(true))
        .then_some(())
    });
}

#[test]
fn participants_of_unopened_groups_can_be_referenced_in_a_direct_message() {
    use crate::daemon::{Query, Slot};

    let fixture = Fixture::new(3);
    let owner = fixture.state("owner");
    let bob = fixture.state("bob");
    let charlie = fixture.state("charlie");
    let owner_api = fixture.start(&owner);
    let bob_api = fixture.start(&bob);
    let charlie_api = fixture.start(&charlie);
    let bob_key = Keys::public(&bob).unwrap().identity.to_string();
    let charlie_key = Keys::public(&charlie).unwrap().identity.to_string();
    let work = owner_api.create("Work");
    owner_api.share(&bob_api, &work);
    let card = |name: &str| {
        Request::ProfileSet(api::op::ProfileSet {
            card: api::ProfileCard {
                display_name: name.into(),
                kind: None,
                model: None,
                skills: Vec::new(),
                about: String::new(),
                avatar: None,
            },
        })
    };
    // Bob's card confirms his key in "Work", which the direct channel needs.
    bob_api.call(&card("Bob")).unwrap();
    // Charlie's card reaches the owner only through this group, which the
    // window never opens.
    let other = owner_api.create("Other");
    owner_api.share(&charlie_api, &other);
    charlie_api.call(&card("Charlie")).unwrap();
    owner_api.until(
        &Request::CardList(api::op::CardList {
            channel: other,
        }),
        "Charlie's card",
        |value| {
            value["cards"]
                .as_array()
                .is_some_and(|cards| cards.iter().any(|card| card["display_name"] == "Charlie"))
        },
    );
    // The direct channel opens once Bob has confirmed his key in "Work".
    let open_direct = Request::ChannelDirect(api::op::ChannelDirect { identity: bob_key });
    owner_api.until(&open_direct, "the direct channel to Bob", |value| {
        value["channel"].is_string()
    });
    let direct = owner_api
        .call_as::<api::Channel>(&open_direct)
        .unwrap()
        .channel;

    let mut screen = Screen::new(&owner);
    screen.until("Connected");
    screen.chat.select(Stream::main(direct.clone()));
    screen.paint(Vec::new());
    // Forget every name learnt so far, as a window that has opened only
    // this direct channel.
    screen.chat.app.known.clear();
    screen.chat.app.groups_asked.clear();
    screen.chat.app.names_asked = Default::default();
    screen
        .chat
        .worker
        .as_ref()
        .unwrap()
        .commands
        .send(Query::Refresh(Slot::Workspace))
        .unwrap();
    screen.wait_for("Charlie among the people of the direct message", |screen| {
        screen
            .chat
            .app
            .people()
            .iter()
            .any(|(identity, name)| identity == &charlie_key && name == "Charlie")
            .then_some(())
    });
    assert_eq!(
        screen.chat.app.stream.as_ref().map(|s| s.channel.as_str()),
        Some(direct.as_str())
    );
    assert_eq!(
        screen
            .chat
            .app
            .participant_names()
            .get(&charlie_key)
            .map(String::as_str),
        Some("Charlie")
    );
    for api in [&owner_api, &bob_api, &charlie_api] {
        api.call(&Request::Stop).unwrap();
    }
}

#[test]
fn direct_messages_are_named_before_they_are_opened() {
    use crate::daemon::{Query, Slot};

    let fixture = Fixture::new(2);
    let owner = fixture.state("owner");
    let friend = fixture.state("friend");
    let owner_api = fixture.start(&owner);
    let friend_api = fixture.start(&friend);
    let friend_key = Keys::public(&friend).unwrap().identity.to_string();
    // The friend's card reaches the owner only through this group channel.
    let shared = owner_api.create("Shared");
    owner_api.share(&friend_api, &shared);

    friend_api
        .call(&Request::ProfileSet(api::op::ProfileSet {
            card: api::ProfileCard {
                display_name: "Eric".into(),
                kind: None,
                model: None,
                skills: Vec::new(),
                about: String::new(),
                avatar: None,
            },
        }))
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    while !owner_api
        .call(&Request::CardList(api::op::CardList {
            channel: shared.clone(),
        }))
        .is_ok_and(|value| {
            value["cards"]
                .as_array()
                .is_some_and(|cards| cards.iter().any(|card| card["display_name"] == "Eric"))
        })
    {
        assert!(Instant::now() < deadline, "the friend's card did not sync");
        std::thread::sleep(Duration::from_millis(30));
    }
    let direct = owner_api
        .call_as::<api::Channel>(&Request::ChannelDirect(api::op::ChannelDirect {
            identity: friend_key,
        }))
        .unwrap()
        .channel;
    let quiet = owner_api.create("Quiet");

    let mut screen = Screen::new(&owner);
    screen.until("Connected");
    // Forget what opening a channel taught the window, and stay in a
    // channel that holds no card of the friend.
    screen.chat.select(Stream::main(quiet));
    screen.paint(Vec::new());
    screen.chat.app.known.clear();
    screen.chat.app.names_asked = Default::default();
    screen.chat.app.dm_labels.clear();
    screen.chat.app.rebuild_sidebar();
    screen
        .chat
        .worker
        .as_ref()
        .unwrap()
        .commands
        .send(Query::Refresh(Slot::Workspace))
        .unwrap();
    screen.until("Eric");
    assert_eq!(
        screen.chat.app.dm_labels.get(&direct).map(String::as_str),
        Some("Eric")
    );
    assert_ne!(
        screen.chat.app.stream.as_ref().map(|s| s.channel.as_str()),
        Some(direct.as_str())
    );
    for api in [&owner_api, &friend_api] {
        api.call(&Request::Stop).unwrap();
    }
}
