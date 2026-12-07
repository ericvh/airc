use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::{Duration, Instant};

use airc_daemon::{
    api::{self, Invite, Request, Status, Written},
    identity::{self, Terms},
    state::Keys,
};
use airc_proto::ParticipantKind;
use egui::{Id, Key, Modifiers};

use crate::attachment::Destination;
use crate::daemon::{Anchor, Stream};
use crate::panels::{self, Scope};
use crate::theme::short;

const CONVERSATION_LEFT: f32 = 300.0;

mod administration;
mod commands;
mod fixture;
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
    let mut token = airc_daemon::text::parse_invite(&invite.invite).unwrap();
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
    airc_daemon::text::invite(&token)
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
        .call(&Request::ChannelJoin {
            channel: loopback_ticket(&agent_invite),
        })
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
    screen.until("Second line");
    reader.until("Second line");
    let sent: api::HistoryPage = owner_api
        .call_as(&Request::MessageHistory {
            channel: channel.clone(),
            sub: None,
            before: None,
            limit: Some(1),
        })
        .unwrap();
    assert_eq!(sent.items[0].text, "First line\nSecond line");

    screen.create_subchannel("release", "Release workflow  /  release");
    let sub = screen.create_subchannel("build", "Release workflow  /  release  /  build");
    let send_context = |client: &FixtureApi<'_>, text: &str| -> Written {
        client
            .call_as(&Request::MessageSend {
                channel: channel.clone(),
                sub: Some(sub.clone()),
                text: text.to_owned(),
                mentions: Vec::new(),
                reply_to: None,
                idem: None,
            })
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
        .call_as(&Request::MessageHistory {
            channel: channel.clone(),
            sub: Some(sub.clone()),
            before: None,
            limit: Some(1),
        })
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
    screen.click("Back to latest");

    owner_api
        .call(&Request::MessageSend {
            channel: channel.clone(),
            sub: Some(sub.clone()),
            text: "Review thread started".to_owned(),
            mentions: Vec::new(),
            reply_to: Some(nested.items[0].id.clone()),
            idem: None,
        })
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
        .call_as(&Request::MessageThread {
            channel: channel.clone(),
            message: nested.items[0].id.clone(),
            before: None,
            after: None,
            limit: None,
        })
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
            .call(&Request::MessageReact {
                channel: channel.clone(),
                message: message.clone(),
                emoji: emoji.to_owned(),
                active: true,
                idem: None,
            })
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
            .call_as(&Request::MessageTimeline {
                channel: channel.clone(),
                sub: Some(sub.clone()),
                before: None,
                after: None,
                limit: None,
            })
            .unwrap();
        let activity = page
            .activity
            .iter()
            .find(|activity| &activity.message == message)?;
        (activity.reactions == remaining).then_some(())
    });

    let elsewhere: api::Channel = observer_api
        .call_as(&Request::ChannelCreate {
            name: "Observer workspace".to_owned(),
            observers: Vec::new(),
            max_hops: None,
            sub_ttl_ms: None,
            max_subs: None,
            idem: None,
        })
        .unwrap();
    reader.chat.select(Stream::main(elsewhere.channel));
    reader.until("Message #Observer workspace");
    let send_mention =
        |client: &FixtureApi<'_>, text: &str, destination: Option<String>| -> Written {
            client
                .call_as(&Request::MessageSend {
                    channel: channel.clone(),
                    sub: destination,
                    text: text.to_owned(),
                    mentions: vec![observer_status.identity.clone()],
                    reply_to: None,
                    idem: None,
                })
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
        .call_as(&Request::ActivityList {
            kind: Some(api::ActivityKind::Mention),
            unread_only: true,
            query: None,
            before: None,
            limit: Some(1),
        })
        .unwrap();
    let event = &activity.items[0].cursor.event;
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
        .call(&Request::SubchannelSubscribe {
            channel: channel.clone(),
            patterns: vec![sub.clone()],
            idem: None,
        })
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
        .call_as(&Request::ActivityList {
            kind: Some(api::ActivityKind::Mention),
            unread_only: false,
            query: Some("Can you check this build?".into()),
            before: None,
            limit: None,
        })
        .unwrap();
    assert_eq!(activity.items.len(), 1);
    assert_eq!(activity.items[0].cursor.event, *event);
    assert!(!activity.items[0].unread);
    assert_eq!(
        observer_api
            .call(&Request::MessageRead {
                channel: channel.clone(),
                sub: Some(sub.clone()),
                after: None,
                max_bytes: None,
                wait_ms: 0,
                ack: false,
                limit: Some(1),
            })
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
        .call_as(&Request::MessageAttach {
            channel: channel.clone(),
            sub: Some(sub.clone()),
            text: "Build report attachment".to_owned(),
            reply_to: None,
            data: hex::encode(file.into_inner()),
            media_type: Some("image/png".to_owned()),
            name: Some("build-report.png".to_owned()),
            idem: None,
        })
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
        .call_as(&Request::TaskRequest {
            channel: channel.clone(),
            text: "Review the release fixture".to_owned(),
            mentions: Vec::new(),
            deadline_ms: None,
            idem: None,
        })
        .unwrap();
    wait_api(
        &agent_api,
        Request::TaskList {
            channel: channel.clone(),
            state: None,
        },
        "tasks",
    );
    agent_api
        .call(&Request::TaskProgress {
            channel: channel.clone(),
            task: task.id,
            text: "Verification running".to_owned(),
            mentions: Vec::new(),
            idem: None,
        })
        .unwrap();
    let owner_status: Status = owner_api.call_as(&Request::Status).unwrap();
    let contract: Written = owner_api
        .call_as(&Request::ContractDeclare {
            channel: channel.clone(),
            name: "Release gate".to_owned(),
            arbiter: owner_status.identity.clone(),
            lease_ms: 120_000,
            slots: 1,
            margin_ms: 0,
            idem: None,
        })
        .unwrap();
    wait_api(
        &agent_api,
        Request::ContractList {
            channel: channel.clone(),
        },
        "contracts",
    );
    agent_api
        .call(&Request::LeaseRequest {
            channel: channel.clone(),
            contract: contract.id,
            token: "smoke-suite".to_owned(),
            auto_renew: false,
            idem: None,
        })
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
    screen.click("Show profile");
    screen.until("Channels you share");
    screen.until("# Release workflow");
    screen.until("Accountable owner");
    screen.until("Delegated as agent");
    let profile = screen.wait_for("the agent's profile", |screen| {
        screen.chat.app.person.as_ref()?.profile.clone()
    });
    assert_eq!(profile.identity, agent);
    assert_eq!(profile.owner, owner_status.identity);
    assert!(profile.owner_link.is_some());
    assert_eq!(profile.channels.len(), 1);
    assert!(profile.channels[0].member.is_some());
    // Opening the details again closes the profile.
    screen.click_control(Id::unique("conversation-details"));
    assert!(screen.chat.app.person.is_none());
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
    screen.until("DIRECT MESSAGES");
    let composer = screen.wait_for_label("the composer", |label, _| label.starts_with("Message "));
    screen.click_at(composer);
    screen.input("Only for the agent");
    screen.click_control(Id::unique("send-message"));
    screen.until("Only for the agent");
    wait_api(
        &agent_api,
        Request::MessageHistory {
            channel: direct.clone(),
            sub: None,
            before: None,
            limit: Some(10),
        },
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
    let channel: api::Channel = api
        .call_as(&Request::ChannelCreate {
            name: "Image review".into(),
            observers: Vec::new(),
            max_hops: None,
            sub_ttl_ms: None,
            max_subs: None,
            idem: None,
        })
        .unwrap();
    let channel = channel.channel;
    let mut screen = Screen::new(&paths);
    screen.until("Message #Image review");
    let sub = screen.create_subchannel("builds", "Image review  /  builds");

    let image_path = fixture.root.path().join("build-report.png");
    image::RgbaImage::from_pixel(90, 48, image::Rgba([18, 108, 184, 255]))
        .save(&image_path)
        .unwrap();
    let stream = Stream {
        channel: channel.clone(),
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
fn clicking_offline_status_retries_before_the_next_poll() {
    let fixture = Fixture::new(2);
    let paths = fixture.state("owner");
    let mut screen = Screen::new(&paths);
    screen.until("Offline");
    let deadline = Instant::now() + Duration::from_secs(5);
    while screen.chat.workspace_poll.busy {
        assert!(
            Instant::now() < deadline,
            "the initial offline poll should finish"
        );
        screen.paint(Vec::new());
        std::thread::sleep(Duration::from_millis(10));
    }
    // The worker re-reads the workspace only after a minute from now on,
    // so the click alone can bring the daemon back within the test.
    let worker = screen.chat.worker.as_ref().unwrap();
    worker
        .commands
        .send(crate::daemon::Query::Watch(
            crate::daemon::Slot::Workspace,
            Some((crate::daemon::Watch::Workspace, Duration::from_secs(60))),
        ))
        .unwrap();
    std::thread::sleep(Duration::from_millis(200));
    for _ in 0..5 {
        screen.paint(Vec::new());
    }
    let api = fixture.start(&paths);
    assert!(!screen.chat.app.online);
    screen.click_control(Id::unique(panels::DAEMON_STATUS));
    screen.until("Connected");
    assert!(screen.chat.app.online);
    api.call(&Request::Stop).unwrap();
}

#[test]
fn activity_asks_for_a_daemon_upgrade_and_recovers_when_supported() {
    use crate::{activity::Filter, daemon::Event};

    let fixture = Fixture::new(1);
    let paths = fixture.state("activity");
    let daemon = fixture.start(&paths);
    let mut screen = Screen::new(&paths);
    screen.until("Connected");
    // Supply the same reply an older daemon returns, without racing the live watch.
    drop(screen.chat.worker.take());
    screen.chat.handle(Event::Activity(
        Filter::Badge,
        Err(api::Error::new(
            "invalid_request",
            "unknown variant `activity_list`, expected one of `status`, `changes`, `stop` at line 1 column 92",
        )
        .into()),
    ));
    screen.chat.app.activity.open = true;
    screen.paint(Vec::new());
    let shows =
        |screen: &Screen, text: &str| screen.labels.iter().any(|(label, _)| label.contains(text));
    assert!(shows(&screen, "Activity requires a newer AiRC daemon."));
    assert!(!shows(&screen, "expected one of"));
    assert!(!shows(&screen, "Unread only"));

    let filter = screen.chat.app.activity.watch();
    screen.chat.handle(Event::Activity(
        filter.clone(),
        Ok(api::ActivityPage {
            items: Vec::new(),
            next: None,
            unread: 0,
        }),
    ));
    screen.paint(Vec::new());
    assert!(shows(&screen, "No matching activity."));
    assert!(shows(&screen, "Unread only"));
    assert!(!shows(&screen, "Activity requires a newer AiRC daemon."));

    screen.chat.handle(Event::Activity(
        filter,
        Err(api::Error::new(
            "invalid_request",
            "unknown variant `digest`, expected `direct`",
        )
        .into()),
    ));
    screen.paint(Vec::new());
    assert!(shows(&screen, "unknown variant `digest`"));
    assert!(!shows(&screen, "Activity requires a newer AiRC daemon."));
    daemon.call(&Request::Stop).unwrap();
}

#[test]
fn connected_button_switches_local_daemons_and_keeps_their_drafts_separate() {
    let fixture = Fixture::new(3);
    let first = fixture.state("first");
    let second = fixture.state("second");
    let first_daemon = fixture.start(&first);
    let second_daemon = fixture.start(&second);
    let channel = |daemon: &FixtureApi<'_>, name: &str| -> api::Channel {
        daemon
            .call_as(&Request::ChannelCreate {
                name: name.into(),
                observers: Vec::new(),
                max_hops: None,
                sub_ttl_ms: None,
                max_subs: None,
                idem: None,
            })
            .unwrap()
    };
    let first_channel = channel(&first_daemon, "First workspace");
    let second_channel = channel(&second_daemon, "Second workspace");
    let second_status: Status = second_daemon.call_as(&Request::Status).unwrap();

    let mut screen = Screen::new(&first);
    screen.until("Message #First workspace");
    assert!(screen.chat.switch_daemon(fixture.root.path()).is_err());
    assert_eq!(screen.chat.paths.dir, first.dir);
    let destination = |channel: &api::Channel| Destination {
        stream: Stream::main(channel.channel.clone()),
        reply_to: None,
    };
    let first_draft = screen.chat.app.drafts.entry(destination(&first_channel));
    first_draft.or_default().text = "Draft for the first identity".into();
    let discovered = airc_daemon::discovery::running().unwrap();
    assert!(discovered.iter().any(|daemon| {
        daemon.directory == second.dir && daemon.identity == second_status.identity
    }));
    screen.click_control(Id::unique(panels::DAEMON_STATUS));
    screen.click("Local daemons");
    screen.click("Path to an AiRC state directory");
    screen.input(second.dir.to_str().unwrap());
    screen.click("Connect");

    screen.until("Message #Second workspace");
    assert_eq!(
        screen
            .chat
            .app
            .workspace
            .as_ref()
            .unwrap()
            .identity
            .identity,
        second_status.identity
    );
    assert!(
        screen
            .chat
            .app
            .drafts
            .values()
            .all(|draft| draft.text.is_empty())
    );
    let second_draft = screen.chat.app.drafts.entry(destination(&second_channel));
    second_draft.or_default().text = "Sent as the second identity".into();
    screen.click_control(Id::unique("send-message"));
    screen.wait_for(
        "the sent message in the second daemon’s timeline",
        |screen| {
            screen
                .chat
                .app
                .timeline
                .page
                .as_ref()?
                .items
                .iter()
                .any(|message| message.text == "Sent as the second identity")
                .then_some(())
        },
    );

    let history = |channel: String| Request::MessageHistory {
        channel,
        sub: None,
        before: None,
        limit: Some(20),
    };
    let second_history: api::HistoryPage = second_daemon
        .call_as(&history(second_channel.channel))
        .unwrap();
    assert!(second_history.items.iter().any(|message| {
        message.author == second_status.identity && message.text == "Sent as the second identity"
    }));
    let first_history: api::HistoryPage = first_daemon
        .call_as(&history(first_channel.channel))
        .unwrap();
    assert!(
        first_history
            .items
            .iter()
            .all(|message| message.kind != "chat")
    );

    screen.click_control(Id::unique(panels::DAEMON_STATUS));
    screen.click("Local daemons");
    let home = first.dir.display().to_string();
    let row = screen.wait_for_label(&home, |label, _| {
        label == home
            || label
                .strip_prefix(&home)
                .is_some_and(|suffix| suffix.starts_with(" · "))
    });
    screen.click_at(row);
    screen.until("Draft for the first identity");
    let settings = crate::settings::Settings::load(&first).unwrap();
    assert_eq!(
        settings.daemon_directories.as_slice(),
        std::slice::from_ref(&second.dir),
    );
}

#[cfg(unix)]
#[test]
fn ssh_connection_pins_the_daemon_and_leaves_the_local_session_on_mismatch() {
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;
    use std::sync::mpsc;

    let fixture = Fixture::new(3);
    let local = fixture.state("local");
    let remote = fixture.state("remote");
    let local_api = fixture.start(&local);
    let remote_api = fixture.start(&remote);
    let local_status: Status = local_api.call_as(&Request::Status).unwrap();
    let remote_status: Status = remote_api.call_as(&Request::Status).unwrap();
    let channel: api::Channel = remote_api
        .call_as(&Request::ChannelCreate {
            name: "Remote workspace".into(),
            observers: Vec::new(),
            max_hops: None,
            sub_ttl_ms: None,
            max_subs: None,
            idem: None,
        })
        .unwrap();

    // On ordinary test runs, a disposable helper maps the requested local
    // socket to the real fixture daemon. An SSH executable configured for
    // the loopback host can exercise the same test with actual forwarding.
    let program = std::env::var_os("AIRC_TEST_SSH").map_or_else(
        || {
            let script = fixture.root.path().join("ssh-fixture");
            std::fs::write(
                &script,
                r#"#!/bin/sh
while [ "$#" -gt 0 ]; do
    if [ "$1" = "-L" ]; then
        shift
        /bin/ln -s "${1#*:}" "${1%%:*}" || exit 1
        exec /bin/sleep 30
    fi
    shift
done
exit 1
"#,
            )
            .unwrap();
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
            script
        },
        PathBuf::from,
    );
    let profile = crate::SshProfile {
        name: "Agent workstation".into(),
        host: "airc-test".into(),
        socket: remote.socket().to_str().unwrap().into(),
        identity: remote_status.identity.clone(),
    }
    .checked()
    .unwrap();

    let mut screen = Screen::new(&local);
    screen.until("Connected");
    let wrong = crate::SshProfile {
        identity: local_status.identity.clone(),
        ..profile.clone()
    };
    let result = crate::ssh::Tunnel::start(wrong, &program);
    assert!(matches!(result, Err(error) if error.contains("differs from the saved identity")));
    let (send, receive) = mpsc::channel();
    screen.chat.connections.connecting = Some(receive);
    send.send(Err("Mismatched identity".into())).unwrap();
    screen.paint(Vec::new());
    assert!(screen.chat.remote.is_none());
    assert_eq!(
        screen
            .chat
            .app
            .workspace
            .as_ref()
            .unwrap()
            .identity
            .identity,
        local_status.identity
    );

    let tunnel = crate::ssh::Tunnel::start(profile.clone(), &program).unwrap();
    let (send, receive) = mpsc::channel();
    screen.chat.connections.connecting = Some(receive);
    send.send(Ok(tunnel)).unwrap();
    screen.until("Message #Remote workspace");
    assert_eq!(
        screen
            .chat
            .app
            .workspace
            .as_ref()
            .unwrap()
            .identity
            .identity,
        remote_status.identity
    );
    let draft = screen.chat.app.drafts.entry(Destination {
        stream: Stream::main(channel.channel.clone()),
        reply_to: None,
    });
    draft.or_default().text = "Written through the SSH connection".into();
    screen.click_control(Id::unique("send-message"));
    screen.wait_for("the remote daemon's acknowledgment", |screen| {
        screen
            .chat
            .app
            .timeline
            .page
            .as_ref()?
            .items
            .iter()
            .any(|message| message.text == "Written through the SSH connection")
            .then_some(())
    });
    let history: api::HistoryPage = remote_api
        .call_as(&Request::MessageHistory {
            channel: channel.channel,
            sub: None,
            before: None,
            limit: Some(20),
        })
        .unwrap();
    assert!(history.items.iter().any(|message| {
        message.text == "Written through the SSH connection"
            && message.author == remote_status.identity
    }));
    assert_eq!(
        crate::settings::Settings::load(&local)
            .unwrap()
            .ssh_connections,
        [profile]
    );
}

#[test]
fn connections_exchange_direct_peer_addresses_and_save_direct_only_mode() {
    use airc_daemon::settings::Daemon;
    use airc_net::iroh::Relays;

    let fixture = Fixture::new(3);
    let first = fixture.state("first");
    let second = fixture.state("second");
    let first_daemon = fixture.start(&first);
    let second_daemon = fixture.start(&second);
    let first_status: Status = first_daemon.call_as(&Request::Status).unwrap();
    let show_direct_peers = |screen: &mut Screen| {
        screen.until("Connected");
        screen.click_control(Id::unique(panels::DAEMON_STATUS));
        screen.click("Peers");
        screen.until("Peer connections");
    };
    let mut sender = Screen::new(&first);
    let [width, height] = crate::settings::Window::MIN.size();
    sender.size = egui::vec2(width, height);
    show_direct_peers(&mut sender);
    sender.click("Add peer…");
    sender.click("Copy address");
    let copied = sender.copied_text.clone().unwrap();
    sender.click("Back to peers");
    let original = airc_daemon::text::parse_peer_addr(&first_status.addr).unwrap();
    let mut address = airc_daemon::text::parse_peer_addr(&copied).unwrap();
    assert_eq!(address.peer, original.peer);
    assert_eq!(address.direct, original.direct);
    assert!(!address.direct.is_empty());
    assert!(address.relays.is_empty());

    // A pasted address may also advertise a relay. This form sends only
    // the direct routes to the selected daemon's peer API.
    address.relays.push("https://relay.example/".into());
    let mut receiver = Screen::new(&second);
    receiver.size = sender.size;
    let initial_settings = Daemon::load(&second).unwrap();
    show_direct_peers(&mut receiver);
    receiver.click("Add peer…");
    receiver.click("Paste peer address");
    receiver.input(&airc_daemon::text::peer_addr(&address));
    receiver.click("Add peer");
    receiver.until("Direct peer added.");
    let peers = second_daemon.call(&Request::PeerList).unwrap();
    assert!(
        peers["peers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|peer| peer["addr"] == copied)
    );
    let peers = first_daemon.call(&Request::PeerList).unwrap();
    assert!(
        peers["peers"]
            .as_array()
            .unwrap()
            .iter()
            .all(|peer| peer["addr"].is_null())
    );

    assert_eq!(Daemon::load(&second).unwrap(), initial_settings);
    receiver.until("1 connected");
    let release = format!("AiRC {}", airc_proto::BUILD_VERSION);
    receiver.until(&release);
    sender.until(&release);
    #[cfg(unix)]
    {
        let bounds = |screen: &Screen| {
            screen
                .ctx
                .memory(|memory| memory.area_rect(Id::unique("daemon-window")))
                .unwrap()
        };
        let before = bounds(&receiver);
        receiver.click("SSH");
        receiver.until("Saved SSH connections");
        assert_eq!(bounds(&receiver), before);
        receiver.click("Peers");
        receiver.until(&release);
        assert_eq!(bounds(&receiver), before);
        let add = receiver.wait_for_label("Add peer…", |label, _| label == "Add peer…");
        let peer = receiver.wait_for_label(&release, |label, _| label.contains(&release));
        assert!(add.y < peer.y);
    }

    // A DNS draft stays unsaved, and edits another process saved while this
    // window was open survive the direct-only shortcut.
    receiver.click("Network");
    receiver.until("Direct paths and relays");
    receiver.click("Custom");
    receiver.click("One https:// URL per line");
    receiver.paint(vec![egui::Event::Paste(
        (1..=24)
            .map(|index| format!("https://relay{index}.example/"))
            .collect::<Vec<_>>()
            .join("\n"),
    )]);
    receiver.until("Traffic paths");
    receiver.until("Peer discovery");
    receiver.until("Save changes");
    receiver.click("Revert");
    receiver.until("No DNS zone");
    receiver.click("No DNS zone");
    receiver.input("draft.example");
    let other_settings = Daemon {
        discover_lan: true,
        share_known_peers: true,
        dns_discovery: Some("saved.example".into()),
        ..initial_settings
    };
    other_settings.save(&second).unwrap();
    receiver.click("Save direct-only mode");
    receiver.until("Direct-only mode saved. Restart the daemon to apply it.");
    receiver.wait_for_label("Direct only", |label, _| label == "Direct only");
    let expected = Daemon {
        relays: Relays::Disabled,
        direct: true,
        ..other_settings
    };
    assert_eq!(Daemon::load(&second).unwrap(), expected);

    receiver.until("draft.example");
    receiver.click("Save changes");
    receiver.until("Saved. The daemon reads it at its next start.");
    assert_eq!(
        Daemon::load(&second).unwrap(),
        Daemon {
            dns_discovery: Some("draft.example".into()),
            ..expected
        }
    );
}

#[test]
fn version_warning_opens_the_endpoint_in_peer_connections() {
    use airc_net::iroh::{Config, Relays, Transport};
    use airc_proto::WIRE_VERSION;

    let fixture = Fixture::new(2);
    let paths = fixture.state("version-warning");
    let daemon = fixture.start(&paths);
    let status: Status = daemon.call_as(&Request::Status).unwrap();
    let address = airc_daemon::text::parse_peer_addr(&status.addr).unwrap();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let peer = runtime
        .block_on(Transport::bind(Config {
            relays: Relays::Disabled,
            loopback: true,
            ..Config::default()
        }))
        .unwrap();
    peer.add_peer(&address).unwrap();
    let saved: api::Peer = daemon
        .call_as(&Request::PeerAdd {
            addr: airc_daemon::text::peer_addr(&peer.addr()),
        })
        .unwrap();
    runtime.block_on(async {
        tokio::time::timeout(
            std::time::Duration::from_secs(10),
            peer.send(&address.peer, &[WIRE_VERSION - 1, 0, 0, 0, 1]),
        )
        .await
        .unwrap()
        .unwrap();
    });

    let mut screen = Screen::new(&paths);
    screen.click("A peer needs to update AiRC");
    screen.until("Peer connections");
    screen.until(short(&saved.peer));
    screen.until("Peer needs an update");
    screen.until(&format!("Sync {} on peer", WIRE_VERSION - 1));
    runtime.block_on(peer.close());
}

#[cfg(unix)]
#[test]
fn only_the_ssh_table_scrolls_in_a_small_daemon_window() {
    let fixture = Fixture::new(2);
    let paths = fixture.state("owner");
    let _daemon = fixture.start(&paths);
    crate::settings::Settings::update(&paths, |settings| {
        settings.ssh_connections = (1..=24)
            .map(|index| crate::SshProfile {
                name: format!("SSH workstation {index:02}"),
                host: "workstation".into(),
                socket: "/home/agent/daemon.sock".into(),
                identity: "0001:aa".into(),
            })
            .collect();
    })
    .unwrap();

    let mut screen = Screen::new(&paths);
    let [width, height] = crate::settings::Window::MIN.size();
    screen.size = egui::vec2(width, height);
    screen.until("Connected");
    screen.click_control(Id::unique(panels::DAEMON_STATUS));
    screen.click("SSH");
    let body = screen.wait_for_label("SSH workstation 01", |label, _| {
        label == "SSH workstation 01"
    });
    let header = screen.wait_for_label("Peers", |label, _| label == "Peers");
    let add = screen.wait_for_label("Add SSH connection…", |label, _| {
        label == "Add SSH connection…"
    });
    assert!(
        !screen
            .labels
            .iter()
            .any(|(label, _)| label == "SSH workstation 24")
    );

    for _ in 0..4 {
        screen.paint(vec![
            egui::Event::PointerMoved(body),
            egui::Event::MouseWheel {
                source: egui::MouseWheelSource::Unknown,
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -450.0),
                phase: egui::TouchPhase::Move,
                modifiers: Modifiers::NONE,
            },
        ]);
    }
    screen.until("SSH workstation 24");
    let add_after = screen.wait_for_label("Add SSH connection…", |label, _| {
        label == "Add SSH connection…"
    });
    assert!(
        (add.y - add_after.y).abs() <= 1.0,
        "the add action scrolled with the table"
    );
    let after = screen.wait_for_label("Peers", |label, _| label == "Peers");
    assert!(
        (header.y - after.y).abs() <= 1.0,
        "the header scrolled with the table"
    );
    screen.click("Add SSH connection…");
    screen.until("Expected AiRC identity key");
    screen.until("Connect over SSH");
    assert!(
        !screen
            .labels
            .iter()
            .any(|(label, _)| label == "SSH workstation 24")
    );
    screen.click_control(Id::unique("close-daemon"));
    assert!(screen.chat.app.daemon.is_none());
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
    let row = (create.x + join.x) / 2.0;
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
    let channel: api::Channel = api
        .call_as(&Request::ChannelCreate {
            name: "studio".into(),
            observers: Vec::new(),
            max_hops: None,
            sub_ttl_ms: None,
            max_subs: None,
            idem: None,
        })
        .unwrap();
    let mut screen = Screen::new(&paths);
    screen.until("Connected");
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
        .call_as(&Request::StatusList {
            channel: channel.channel.clone(),
        })
        .unwrap();
    assert_eq!(listed.statuses[0].status.text, "Focusing");

    screen.click("Preferences");
    screen.click("12-hour · 2:05 PM");
    screen.until("Send messages with");
    let saved = std::fs::read_to_string(paths.gui_settings()).unwrap();
    assert!(saved.contains("clock: 12-hour"), "{saved}");

    screen.click("Identity");
    screen.until("This identity is its own owner.");
    screen.click("Done");
    api.call(&Request::Stop).unwrap();
}

#[test]
fn a_hidden_window_reads_nothing_until_it_shows_again() {
    let fixture = Fixture::new(2);
    let paths = fixture.state("owner");
    let api = fixture.start(&paths);
    let channel: api::Channel = api
        .call_as(&Request::ChannelCreate {
            name: "quiet".into(),
            observers: Vec::new(),
            max_hops: None,
            sub_ttl_ms: None,
            max_subs: None,
            idem: None,
        })
        .unwrap();
    let mut screen = Screen::new(&paths);
    screen.until("Message #quiet");

    screen.chat.set_visible(false);
    screen.paint(Vec::new());
    std::thread::sleep(Duration::from_millis(100));
    api.call(&Request::MessageSend {
        channel: channel.channel.clone(),
        sub: None,
        text: "sent while hidden".into(),
        mentions: Vec::new(),
        reply_to: None,
        idem: None,
    })
    .unwrap();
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
    use crate::discovery::FinderAction;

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
