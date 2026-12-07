use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use airc_daemon::{
    Options,
    api::{Invite, Status, Written},
    client::Client,
    identity::{self, Terms},
    state::Keys,
};
use airc_net::iroh::Relays;
use airc_proto::ParticipantKind;
use egui::{
    Event, FullOutput, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape, pos2, vec2,
};

use super::*;

const CONVERSATION_LEFT: f32 = 300.0;

fn state(base: &Path, name: &str) -> Paths {
    let paths = Paths::at(base.join(name));
    Keys::create(&paths, None).unwrap();
    paths
}

fn start(runtime: &tokio::runtime::Runtime, paths: &Paths) -> Client {
    let options = Options {
        paths: paths.clone(),
        relays: Relays::Disabled,
        direct: true,
        share_known_peers: false,
        discover_lan: false,
        dns_discovery: None,
        passphrase: None,
        loopback: true,
    };
    let (ready, wait) = mpsc::channel();
    runtime.spawn(airc_daemon::run(options, move || {
        let _ = ready.send(());
    }));
    wait.recv_timeout(Duration::from_secs(10)).unwrap();
    let client = Client::connect(paths).unwrap();
    #[cfg(unix)]
    client
        .handle()
        .unwrap()
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    client
}

struct Screen {
    ctx: Context,
    chat: Chat,
    frame: u64,
    labels: Vec<(String, Pos2)>,
}

impl Screen {
    fn new(paths: &Paths) -> Self {
        let ctx = Context::default();
        let chat = Chat::connect(&ctx, paths.clone());
        Self {
            ctx,
            chat,
            frame: 0,
            labels: Vec::new(),
        }
    }

    fn paint(&mut self, events: Vec<Event>) {
        self.frame += 1;
        let mut out = self.ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180.0, 780.0))),
                time: Some(self.frame as f64 / 60.0),
                events,
                ..Default::default()
            },
            |ui| self.chat.show(ui),
        );
        out.textures_delta.clear();
        self.labels = labels(out);
    }

    fn wait_for<T>(&mut self, expected: &str, find: impl Fn(&Self) -> Option<T>) -> T {
        let timeout = Instant::now() + Duration::from_secs(20);
        loop {
            self.paint(Vec::new());
            if let Some(found) = find(self) {
                return found;
            }
            assert!(
                Instant::now() < timeout,
                "expected {expected:?}; seen {:?}",
                self.labels
            );
            std::thread::sleep(Duration::from_millis(30));
        }
    }

    fn wait_for_label(&mut self, text: &str, matches: impl Fn(&str, Pos2) -> bool) -> Pos2 {
        self.wait_for(text, |screen| {
            screen
                .labels
                .iter()
                .rev()
                .find(|(label, position)| matches(label, *position))
                .map(|(_, position)| *position)
        })
    }

    fn until(&mut self, text: &str) {
        self.wait_for_label(text, |label, _| label.contains(text));
    }

    fn click(&mut self, text: &str) {
        let position = self.wait_for_label(text, |label, _| label == text);
        self.click_at(position);
    }

    fn click_at(&mut self, pos: Pos2) {
        let pointer = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.paint(vec![Event::PointerMoved(pos), pointer(true)]);
        self.paint(vec![pointer(false)]);
        self.paint(Vec::new());
    }

    fn click_control(&mut self, id: Id) {
        let until = Instant::now() + Duration::from_secs(10);
        // A panel that has just grown moves its controls for a frame, so
        // the place is taken once two frames agree on it.
        let mut last = None;
        let position = loop {
            self.paint(Vec::new());
            if let Some(response) = self
                .ctx
                .read_response(id)
                .filter(|response| response.enabled())
            {
                let center = response.rect.center();
                if last == Some(center) {
                    break center;
                }
                last = Some(center);
            }
            assert!(Instant::now() < until, "missing control {id:?}");
            std::thread::sleep(Duration::from_millis(10));
        };
        self.paint(vec![Event::PointerMoved(position)]);
        self.click_at(position);
    }

    fn input(&mut self, text: &str) {
        self.paint(vec![Event::Text(text.to_owned())]);
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) {
        self.paint(vec![Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }]);
    }

    fn create_subchannel(&mut self, name: &str, heading: &str) -> String {
        self.click_control(Id::unique("conversation-options"));
        self.click("Create sub-channel here…");
        self.until("Create a sub-channel");
        self.input(name);
        self.click("Create sub-channel");
        self.until(heading);
        self.chat
            .app
            .stream
            .as_ref()
            .and_then(|s| s.sub.clone())
            .unwrap()
    }

    fn invite(&mut self, observer: bool) -> Invite {
        // The control takes a press with the pointer elsewhere, as an
        // accessibility client gives it.
        self.paint(vec![Event::PointerGone]);
        self.paint(Vec::new());
        assert!(
            self.ctx
                .read_response(Id::unique("conversation-options"))
                .is_some_and(|response| response.sense.senses_click())
        );
        self.click_control(Id::unique("conversation-options"));
        self.click("Invite participants…");
        if observer {
            self.click("Read only");
        }
        self.click("Generate invitation");
        self.until("Invitation ready");
        let Some(Dialog {
            content: Content::Invitation(invite),
            ..
        }) = &self.chat.app.modal
        else {
            panic!("the invite dialog should contain the generated token");
        };
        let result = invite.clone();
        self.click("Done");
        result
    }
}

fn labels(output: FullOutput) -> Vec<(String, Pos2)> {
    fn gather(shape: &Shape, clip: Rect, labels: &mut Vec<(String, Pos2)>) {
        match shape {
            Shape::Text(shape) => {
                let at = shape.pos + shape.galley.rect.center().to_vec2();
                if clip.contains(at) {
                    labels.push((shape.galley.job.text.clone(), pos2(at.x, at.y)));
                }
            }
            Shape::Vec(children) => {
                for shape in children {
                    gather(shape, clip, labels);
                }
            }
            _ => {}
        }
    }
    let mut labels = Vec::new();
    for shape in output.shapes {
        gather(&shape.shape, shape.clip_rect, &mut labels);
    }
    labels
}

fn wait_api(client: &mut Client, request: Request, field: &str) {
    let timeout = Instant::now() + Duration::from_secs(15);
    loop {
        let result = client.call(&request);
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
fn graphical_channel_lifecycle_runs_headless_against_three_daemons() {
    let mut temporary = tempfile::Builder::new();
    temporary.prefix("airc-gui-");
    #[cfg(unix)]
    let root = temporary.tempdir_in("/tmp").unwrap();
    #[cfg(not(unix))]
    let root = temporary.tempdir().unwrap();
    let owner = state(root.path(), "owner");
    let observer = state(root.path(), "observer");
    let agent = state(root.path(), "agent");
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

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(3)
        .enable_all()
        .build()
        .unwrap();
    let mut owner_api = start(&runtime, &owner);
    let mut observer_api = start(&runtime, &observer);
    let mut agent_api = start(&runtime, &agent);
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
    let send_context = |client: &mut Client, text: &str| -> Written {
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
    let previous = send_context(&mut owner_api, "Started smoke tests");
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
    let next = send_context(&mut owner_api, "Packaged the build");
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

    owner_api
        .call(&Request::MessageReact {
            channel: channel.clone(),
            message: nested.items[0].id.clone(),
            emoji: "🎉".to_owned(),
            active: true,
            idem: None,
        })
        .unwrap();
    let reaction = screen.wait_for_label("reaction count in the conversation", |label, pos| {
        label == "1" && pos.x >= CONVERSATION_LEFT
    });
    screen.click_at(reaction);
    let deadline = Instant::now() + Duration::from_secs(6);
    loop {
        screen.paint(Vec::new());
        let page: api::TimelinePage = owner_api
            .call_as(&Request::MessageTimeline {
                channel: channel.clone(),
                sub: Some(sub.clone()),
                before: None,
                after: None,
                limit: None,
            })
            .unwrap();
        if page
            .activity
            .iter()
            .all(|activity| activity.reactions.is_empty())
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "reaction chip should remove the local reaction"
        );
        std::thread::sleep(Duration::from_millis(30));
    }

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
    let send_mention = |client: &mut Client, text: &str, destination: Option<String>| -> Written {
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
    let incoming = send_mention(
        &mut owner_api,
        "Can you check this build?",
        Some(sub.clone()),
    );
    reader.click_control(Id::unique("rail-mentions"));
    reader.until("Mention in a sub-channel");
    reader.click_control(Id::unique(("mention-results", incoming.id.as_str())));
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

    observer_api
        .call(&Request::SubchannelSubscribe {
            channel: channel.clone(),
            patterns: vec![sub.clone()],
            idem: None,
        })
        .unwrap();
    let after_mention = send_context(&mut owner_api, "Ready for installation");
    reader.until("Ready for installation");
    assert_eq!(reader.chat.app.anchor, Anchor::Around(incoming.id.clone()));
    for id in [&next.id, &incoming.id, &after_mention.id] {
        assert!(reader.chat.app.timeline.item(id).is_some());
    }
    reader.click_control(Id::unique("rail-mentions"));
    reader.until("No unread mentions.");
    reader.key(Key::Escape, Modifiers::NONE);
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
        &mut agent_api,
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
        &mut agent_api,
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
        &mut agent_api,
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
    for api in [&mut observer_api, &mut agent_api, &mut owner_api] {
        api.call(&Request::Stop).unwrap();
    }
}

#[test]
fn the_composer_sends_images_with_previews_in_subchannels_and_threads() {
    let mut temporary = tempfile::Builder::new();
    temporary.prefix("airc-gui-");
    #[cfg(unix)]
    let root = temporary.tempdir_in("/tmp").unwrap();
    #[cfg(not(unix))]
    let root = temporary.tempdir().unwrap();
    let paths = state(root.path(), "owner");
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let mut api = start(&runtime, &paths);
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

    let image_path = root.path().join("build-report.png");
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
    let invalid_path = root.path().join("invalid.png");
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

    screen.chat.open_thread(attached.clone(), true, None);
    screen.until("Reply in thread");
    let thread_destination = Destination {
        stream,
        reply_to: Some(attached.clone()),
    };
    let reply_path = root.path().join("thread-image.png");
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
    let mut temporary = tempfile::Builder::new();
    temporary.prefix("airc-gui-");
    #[cfg(unix)]
    let temporary = temporary.tempdir_in("/tmp").unwrap();
    #[cfg(not(unix))]
    let temporary = temporary.tempdir().unwrap();
    let paths = state(temporary.path(), "owner");
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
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
    let mut api = start(&runtime, &paths);
    assert!(!screen.chat.app.online);
    screen.click_control(Id::unique(panels::DAEMON_STATUS));
    screen.until("Connected");
    assert!(screen.chat.app.online);
    api.call(&Request::Stop).unwrap();
}

#[test]
fn empty_workspace_centers_its_actions_beneath_the_heading() {
    let mut temporary = tempfile::Builder::new();
    temporary.prefix("airc-gui-");
    #[cfg(unix)]
    let temporary = temporary.tempdir_in("/tmp").unwrap();
    #[cfg(not(unix))]
    let temporary = temporary.tempdir().unwrap();
    let paths = state(temporary.path(), "owner");
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let mut api = start(&runtime, &paths);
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
    let mut temporary = tempfile::Builder::new();
    temporary.prefix("airc-gui-");
    #[cfg(unix)]
    let temporary = temporary.tempdir_in("/tmp").unwrap();
    #[cfg(not(unix))]
    let temporary = temporary.tempdir().unwrap();
    let paths = state(temporary.path(), "owner");
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let mut api = start(&runtime, &paths);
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
    let mut temporary = tempfile::Builder::new();
    temporary.prefix("airc-gui-");
    #[cfg(unix)]
    let temporary = temporary.tempdir_in("/tmp").unwrap();
    #[cfg(not(unix))]
    let temporary = temporary.tempdir().unwrap();
    let paths = state(temporary.path(), "owner");
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let mut api = start(&runtime, &paths);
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
