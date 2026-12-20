//! The settings window: status, switching daemons, SSH connections, peers,
//! and network settings, against daemons on loopback.

use std::time::{Duration, Instant};

use airc_api::api::{self, Request, Status};
use airc_state::settings::SettingsFile;
use egui::{Id, Modifiers};

use super::fixture::{Fixture, Screen};
use crate::attachment::Destination;
use crate::daemon::Stream;
use crate::panels;
use crate::theme::short;

#[test]
fn clicking_offline_status_retries_before_the_next_poll() {
    let fixture = Fixture::new(2);
    let paths = fixture.state("owner");
    let mut screen = Screen::new(&paths);
    screen.until("Stopped");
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
            Some((
                crate::daemon::Watch::Workspace(None),
                Duration::from_secs(60),
            )),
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
fn daemon_inspector_is_visible_in_settings_even_before_connection() {
    use crate::settings_window::Pane;

    let fixture = Fixture::new(1);
    let paths = fixture.state("inspector-offline");
    let mut screen = Screen::new(&paths);
    screen.size = crate::settings::Window::MIN.size().into();
    screen.until("Stopped");
    screen.chat.open_settings(Pane::Appearance);
    screen.click("Daemon activity");
    screen.until("Reconnect to inspect daemon activity.");
    screen.click("Daemon");
    screen.until("Stopped");
    screen.click("Other daemons");
    screen.until("Open state folder…");
}

#[test]
fn daemon_inspector_follows_live_commits_and_links_a_message_to_its_record() {
    let fixture = Fixture::new(2);
    let paths = fixture.state("inspector");
    let daemon = fixture.start(&paths);
    let channel = daemon.create("Workshop");
    let mut screen = Screen::new(&paths);
    screen.until("Connected");
    screen
        .chat
        .open_settings(crate::settings_window::Pane::Profile);
    screen.click("Daemon activity");
    screen.until("Auto size");
    daemon.send(&channel, "Fresh observation", &[]);
    // The surrounding chat can also show the message. Only the inspector
    // puts the author and the text together in this label.
    screen.until("·  Fresh observation");
    daemon
        .call(&Request::StatusSet(api::op::StatusSet {
            channel: channel.clone(),
            status: api::StatusText {
                text: "Testing".into(),
                ..Default::default()
            },
            idem: None,
        }))
        .unwrap();
    screen.click("Status 1");
    screen.until("Status   # Workshop");
    screen.until("1–1 of 1");
    screen.click("Chat 1");
    screen.until("·  Fresh observation");
    daemon.send(&channel, "Another observation", &[]);
    screen.until("Chat 2");
    screen.until("1–2 of 2");
    screen.click("All");
    screen.until("Status 1");
    screen.click("Chat 2");
    screen.click("View in journal");
    screen.until("Journal activity");
    screen.click("View message");
    screen.until("View in journal");
    screen.until("Status 1");
    screen.click("Queue");
    screen.until("Outbound queue");
    screen.click("Peer exchange");
    screen.until("Packet exchange");
    screen.click("Daemon");
    screen.click("Inspect activity");
    screen.until("Auto size");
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
            notification_mutes: None,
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
fn ignored_chat_explains_an_unsupported_daemon_and_recovers_on_a_new_reply() {
    use crate::daemon::Event;

    let fixture = Fixture::new(1);
    let paths = fixture.state("ignores");
    let _daemon = fixture.start(&paths);
    let mut screen = Screen::new(&paths);
    screen.until("Connected");
    // Supply ignore-list replies without a live watch.
    drop(screen.chat.worker.take());
    screen.chat.app.ignores = None;
    screen.click_control(Id::unique(panels::IDENTITY_BUTTON));
    screen.click("Ignored chat");
    screen.until("Loading ignores…");
    screen.chat.handle(Event::Ignores(Err(api::Error::new(
        "invalid_request",
        "unknown variant `ignore_list`, expected one of `status`, `changes`, `stop` at line 1 column 20",
    )
    .into())));
    screen.until("Ignored chat requires a newer AiRC daemon.");
    assert!(!screen.labels.iter().any(|(label, _)| {
        label.contains("expected one of") || matches!(label.as_str(), "Retry" | "Ignore owner")
    }));
    screen.click("Show daemon");
    screen.until("Daemon build");

    screen.click("Ignored chat");
    screen.until("Ignored chat requires a newer AiRC daemon.");
    screen
        .chat
        .handle(Event::Ignores(Ok(api::Ignores { items: Vec::new() })));
    screen.until("No active ignores");
    screen.click("Enter an owner token…");
    screen.until("Ignore owner");
}

#[test]
fn connected_button_switches_local_daemons_and_keeps_their_drafts_separate() {
    let fixture = Fixture::new(3);
    let first = fixture.state("first");
    let second = fixture.state("second");
    let first_daemon = fixture.start(&first);
    let second_daemon = fixture.start(&second);
    let first_channel = first_daemon.create("First workspace");
    let second_channel = second_daemon.create("Second workspace");
    let second_status: Status = second_daemon.call_as(&Request::Status).unwrap();

    let mut screen = Screen::new(&first);
    screen.until("Message #First workspace");
    assert!(screen.chat.switch_daemon(fixture.root.path()).is_err());
    assert_eq!(screen.chat.paths.dir, first.dir);
    let destination = |channel: &str| Destination {
        stream: Stream::main(channel.to_owned()),
        reply_to: None,
    };
    let first_draft = screen.chat.app.drafts.entry(destination(&first_channel));
    first_draft.or_default().text = "Draft for the first identity".into();
    // Discovery leaves out a daemon that answers its status probe after
    // 450 ms, which a loaded test machine can exceed: probe until found.
    let deadline = Instant::now() + Duration::from_secs(10);
    let registry = fixture.root.path().join(airc_api::discovery::DIRECTORY);
    while !airc_api::discovery::running_in(&registry)
        .unwrap()
        .iter()
        .any(|daemon| daemon.directory == second.dir && daemon.identity == second_status.identity)
    {
        assert!(
            Instant::now() < deadline,
            "discovery should find the second daemon"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    screen.click_control(Id::unique(panels::DAEMON_STATUS));
    open_daemon_menu(&mut screen);
    screen.click("Open state folder…");
    screen.click("Path to an AiRC state directory");
    screen.input(second.dir.to_str().unwrap());
    screen.until("Found");
    screen.click("Attach");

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

    let history = |channel: String| {
        Request::MessageHistory(api::op::MessageHistory {
            include_ignored: false,
            channel,
            sub: None,
            before: None,
            limit: Some(20),
        })
    };
    let second_history: api::HistoryPage = second_daemon.call_as(&history(second_channel)).unwrap();
    assert!(second_history.items.iter().any(|message| {
        message.author == second_status.identity && message.text == "Sent as the second identity"
    }));
    let first_history: api::HistoryPage = first_daemon.call_as(&history(first_channel)).unwrap();
    assert!(
        first_history
            .items
            .iter()
            .all(|message| message.kind != api::MessageKind::Chat)
    );

    screen
        .chat
        .invoke_command(crate::commands::Command::SwitchDaemon);
    screen.click("Default · This computer");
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
    let channel = remote_api.create("Remote workspace");
    remote_api.share(&local_api, &channel);
    let local_channel = local_api.create("Local only");
    let shared_rule = Stream::main(channel.clone());
    let local_rule = Stream::main(local_channel.clone());
    crate::settings::Settings::update(&local, |settings| {
        settings.muted.set(&shared_rule, true);
        settings.muted.set(&local_rule, true);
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
    let profile = crate::RemoteDaemon {
        name: "Agent workstation".into(),
        host: "airc-test".into(),
        socket: remote.socket().to_str().unwrap().into(),
        identity: remote_status.identity.clone(),
    }
    .checked()
    .unwrap();

    let mut screen = Screen::new(&local);
    screen.until("Connected");
    let countdown = |text: &str| crate::countdown::Countdown {
        at_ms: airc_api::text::now_ms() + 600_000,
        text: text.into(),
        channel: None,
        message: None,
    };
    let local_countdown = countdown("local countdown");
    screen.chat.keep_countdown(local_countdown.clone()).unwrap();
    let wrong = crate::RemoteDaemon {
        identity: local_status.identity.clone(),
        ..profile.clone()
    };
    assert_eq!(
        airc_api::ssh::identify_with(&wrong, &program),
        Ok(remote_status.identity.clone())
    );
    let result = airc_api::ssh::Tunnel::start(wrong, &program);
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

    let attach = |screen: &mut Screen, profile: crate::RemoteDaemon| {
        let tunnel = airc_api::ssh::Tunnel::start(profile, &program).unwrap();
        let (send, receive) = mpsc::channel();
        screen.chat.connections.connecting = Some(receive);
        send.send(Ok(tunnel)).unwrap();
        screen.until("Message #Remote workspace");
    };
    attach(&mut screen, profile.clone());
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
    assert!(screen.chat.countdowns.to_keep().is_empty());
    let mute_list = |api: &super::fixture::FixtureApi<'_>| {
        let mutes: api::Mutes = api.call_as(&Request::MuteList).unwrap();
        mutes.items
    };
    assert!(mute_list(&remote_api).is_empty());
    assert!(screen.chat.app.muted.lists(&shared_rule));
    screen
        .chat
        .open_settings(crate::settings_window::Pane::Notifications);
    screen.wait_for("daemon mute confirmation", |screen| {
        screen.chat.mutes.import_available().then_some(())
    });
    screen.click("Import legacy mutes");
    screen.until("Imported 1 mute.");
    screen.wait_for_label("report of the unmapped conversation", |label, _| {
        label.contains(&local_channel) && label.contains("unknown channel")
    });
    assert_eq!(
        mute_list(&remote_api),
        [api::Mute {
            channel: channel.clone(),
            sub: None
        }]
    );
    assert!(mute_list(&local_api).is_empty());
    remote_api
        .call(&Request::MuteSet(api::op::MuteSet {
            channel: channel.clone(),
            sub: None,
            active: false,
        }))
        .unwrap();
    screen.wait_for("the imported mute cleared at the daemon", |screen| {
        (!screen.chat.app.muted.lists(&shared_rule)).then_some(())
    });
    screen.click("Import legacy mutes");
    screen.until("Imported 0 mutes.");
    assert!(mute_list(&remote_api).is_empty());
    screen.click_control(Id::unique(crate::settings_window::CLOSE));
    let remote_countdown = countdown("remote countdown");
    screen
        .chat
        .keep_countdown(remote_countdown.clone())
        .unwrap();
    let draft = screen.chat.app.drafts.entry(Destination {
        stream: Stream::main(channel.clone()),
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
        .call_as(&Request::MessageHistory(api::op::MessageHistory {
            include_ignored: false,
            channel,

            sub: None,
            before: None,
            limit: Some(20),
        }))
        .unwrap();
    assert!(history.items.iter().any(|message| {
        message.text == "Written through the SSH connection"
            && message.author == remote_status.identity
    }));
    let saved = crate::settings::Settings::load(&local).unwrap();
    assert_eq!(saved.ssh_connections, std::slice::from_ref(&profile));
    assert_eq!(
        saved.countdowns_for(None),
        std::slice::from_ref(&local_countdown)
    );
    assert_eq!(
        saved.countdowns_for(Some(&profile)),
        std::slice::from_ref(&remote_countdown)
    );
    screen.chat.switch_daemon(&local.dir).unwrap();
    assert_eq!(screen.chat.countdowns.to_keep(), [local_countdown]);
    screen.wait_for("the other identity retains its legacy fallback", |screen| {
        (screen.chat.mutes.import_available() && screen.chat.app.muted.lists(&shared_rule))
            .then_some(())
    });
    // An explicit unmute of a fallback-only rule affects this target alone.
    screen.chat.set_muted(&shared_rule, false);
    screen.wait_for("the local fallback cleared explicitly", |screen| {
        (!screen.chat.app.muted.lists(&shared_rule)).then_some(())
    });
    let saved = crate::settings::Settings::load(&local).unwrap();
    assert!(saved.muted.lists(&shared_rule));

    // The owner deletes a group while this desktop is detached. A missing
    // group alone (local_rule) is insufficient evidence of deletion.
    let deleted = remote_api.create("Retired");
    let rule = api::Mute {
        channel: deleted.clone(),
        sub: None,
    };
    let target = crate::settings::MuteTarget {
        location: crate::settings::DaemonLocation::Ssh {
            host: profile.host.clone(),
            socket: profile.socket.clone(),
        },
        identity: profile.identity.clone(),
    };
    let other = crate::settings::MuteTarget {
        identity: local_status.identity,
        ..target.clone()
    };
    let retired = Stream::main(deleted.clone());
    let stale = crate::countdown::Countdown {
        channel: Some(deleted.clone()),
        ..countdown("Old remote text")
    };
    crate::settings::Settings::update(&local, |settings| {
        settings.muted.set(&retired, true);
        for destination in [&target, &other] {
            settings
                .mute_imports
                .record(&settings.muted, destination, std::slice::from_ref(&rule));
            settings
                .remote_countdowns
                .entry(destination.identity.clone())
                .or_default()
                .push(stale.clone());
        }
    })
    .unwrap();
    let proposal = remote_api
        .call_as(&Request::ChannelDeletePrepare(
            api::op::ChannelDeletePrepare {
                channel: deleted.clone(),
            },
        ))
        .unwrap();
    super::commands::submit_lifecycle(&remote_api, &remote, proposal, None);
    attach(
        &mut screen,
        crate::RemoteDaemon {
            name: "Renamed workstation".to_owned(),
            ..profile.clone()
        },
    );
    screen.wait_for(
        "remote deletion confirmed before the countdown ends",
        |screen| screen.chat.channel_deleted(&deleted).then_some(()),
    );
    assert_eq!(
        screen.chat.countdowns.to_keep(),
        std::slice::from_ref(&remote_countdown)
    );
    let saved = crate::settings::Settings::load(&local).unwrap();
    assert_eq!(
        saved.remote_countdowns[&target.identity],
        [remote_countdown]
    );
    assert_eq!(saved.remote_countdowns[&other.identity], [stale]);
    assert!(
        saved
            .mute_imports
            .pending(&saved.muted, &target)
            .lists(&retired)
    );
    assert!(
        !saved
            .mute_imports
            .pending(&saved.muted, &other)
            .lists(&retired)
    );
    assert!(screen.chat.app.muted.lists(&local_rule));
    assert!(!screen.chat.app.muted.lists(&retired));
    screen.chat.switch_daemon(&local.dir).unwrap();
    screen.until("Connected");
    attach(&mut screen, profile);
    assert!(screen.chat.channel_deleted(&deleted));
    assert!(!screen.chat.app.muted.lists(&retired));
    assert!(!screen.chat.app.muted.lists(&shared_rule));

    // A read may report deletion before the workspace changes.
    let soon = remote_api.create("Closing");
    screen
        .chat
        .keep_countdown(crate::countdown::Countdown {
            channel: Some(soon.clone()),
            ..countdown("Remove from the dialog")
        })
        .unwrap();
    screen.chat.list_countdowns();
    screen.until("Remove from the dialog");
    crate::settings::Settings::update(&local, |settings| {
        settings
            .remote_countdowns
            .get_mut(&target.identity)
            .unwrap()
            .push(countdown("Another window"));
    })
    .unwrap();
    screen.chat.mutes = crate::app::mutes::DesktopMutes::from_settings(&saved);
    screen
        .chat
        .handle(crate::daemon::Event::CountdownDeleted(soon.clone()));
    screen.paint(Vec::new());
    assert!(
        !screen
            .labels
            .iter()
            .any(|(text, _)| text.contains("Remove from the dialog"))
    );
    let saved = crate::settings::Settings::load(&local).unwrap();
    assert!(saved.deleted_remote_channels[&target.identity].contains(&soon));
    assert_eq!(saved.remote_countdowns[&target.identity].len(), 2);
    assert_eq!(
        saved.remote_countdowns[&target.identity][1].text,
        "Another window"
    );

    // A second window confirmed deletion while our message lookup was in flight.
    let late = crate::countdown::Countdown {
        at_ms: 0,
        channel: Some(shared_rule.channel.clone()),
        message: Some("expired".into()),
        text: "Never notify".into(),
    };
    screen.chat.countdowns.start(late.clone());
    let (_, reads) = screen.chat.countdowns.take_ended(1);
    assert_eq!(reads.len(), 1);
    crate::settings::Settings::update(&local, |settings| {
        settings
            .deleted_remote_channels
            .entry(target.identity.clone())
            .or_default()
            .insert(shared_rule.channel.clone());
    })
    .unwrap();
    screen.chat.handle(crate::daemon::Event::Countdown(
        shared_rule.channel.clone(),
        "expired".into(),
        None,
    ));
    assert!(screen.chat.channel_deleted(&shared_rule.channel));
    assert!(!screen.chat.countdowns.to_keep().contains(&late));
    assert!(screen.chat.keep_countdown(late).is_err());
}

#[test]
#[cfg(unix)]
fn mailboxes_opens_ssh_mailbox_setup_with_the_sponsors_channels() {
    let fixture = Fixture::new(3);
    let sponsor = fixture.state("ssh-mailbox-sponsor");
    let admin = fixture.state("ssh-mailbox-owner");
    let sponsor_api = fixture.start(&sponsor);
    let admin_api = fixture.start(&admin);
    let sponsored = admin_api.create("Writer group");
    admin_api.share(&sponsor_api, &sponsored);
    let channel = admin_api.create("Reader group");
    let invite: api::Invite = admin_api
        .call_as(&Request::ChannelInvite(api::op::ChannelInvite {
            channel,
            role: api::Role::Reader,
            history: api::History::Full,
            ttl_ms: 60_000,
            uses: 1,
            name: true,
        }))
        .unwrap();
    sponsor_api
        .call(&Request::ChannelJoin(api::op::ChannelJoin {
            channel: super::loopback_ticket(&invite),
        }))
        .unwrap();
    sponsor_api.until(
        &Request::ChannelList,
        "reader and writer memberships arrived",
        |value| {
            let channels = value["channels"].as_array().unwrap();
            ["Reader group", "Writer group"].iter().all(|name| {
                channels
                    .iter()
                    .any(|channel| channel["name"] == *name && channel["member"] == true)
            })
        },
    );

    let mut screen = Screen::new(&sponsor);
    screen.until("Connected");
    screen.click_control(Id::unique(panels::DAEMON_STATUS));
    screen.click_top("Mailboxes");
    screen.click("Set up mailbox…");
    screen.until("SSH host alias or user@host");
    screen.until("Channels to sponsor");
    screen.until("Writer group");
    assert!(
        !screen
            .labels
            .iter()
            .any(|(label, _)| label.contains("Reader group") && label.starts_with('#'))
    );
    screen.click("Linux service over SSH");
    screen.click("Docker on this computer");
    screen.until("Docker image");
    screen.click("Docker on this computer");
    screen.click("Docker over SSH");
    screen.until("SSH host alias or user@host");
}

#[test]
fn mailboxes_settings_distinguishes_sponsors_and_revokes_the_endpoint() {
    let fixture = Fixture::new(3);
    let admin = fixture.state("mailbox-admin");
    let endpoint = fixture.state("mailbox-endpoint");
    let writer = fixture.state("mailbox-writer");
    let admin_api = fixture.start(&admin);
    let endpoint_api = fixture.start(&endpoint);
    let writer_api = fixture.start(&writer);
    let mine: Status = admin_api.call_as(&Request::Status).unwrap();
    let remote: Status = endpoint_api.call_as(&Request::Status).unwrap();
    let writer_status: Status = writer_api.call_as(&Request::Status).unwrap();
    let auth: api::PeerAuthKey = endpoint_api.call_as(&Request::PeerAuthShow).unwrap();
    let mut address = airc_api::text::parse_peer_addr(&remote.addr).unwrap();
    address.direct.clear();
    address.relays.clear();
    let channel = admin_api.create("Mailbox channel with a wide title that fits the channel limit");
    admin_api.share(&writer_api, &channel);
    writer_api.send(&channel, "Writer joined", &[]);
    let register = Request::MailboxRegister(api::op::MailboxRegister {
        channel,
        addr: airc_api::text::peer_addr(&address),
        key: Some(auth.key),
    });
    admin_api.call(&register).unwrap();
    writer_api.call(&register).unwrap();
    admin_api
        .call(&Request::PeerAdd(api::op::PeerAdd { addr: remote.addr }))
        .unwrap();
    admin_api.until(
        &Request::MailboxList,
        "both registrations for the connected endpoint arrived",
        |value| {
            value["registrations"].as_array().is_some_and(|rows| {
                rows.len() == 2 && rows.iter().all(|row| row["connected"] == true)
            })
        },
    );

    let mut screen = Screen::new(&admin);
    screen.until("Connected");
    screen.click_control(Id::unique(panels::DAEMON_STATUS));
    screen.click_top("Mailboxes");
    screen.until("2 registrations · 1 connected endpoint");
    screen.until("Sponsored by");
    screen.until(short(&mine.identity));
    screen.until(short(&writer_status.identity));
    let list: api::MailboxRegistrations = admin_api.call_as(&Request::MailboxList).unwrap();
    let menu = |sponsor: &str| {
        let mailbox = list
            .registrations
            .iter()
            .find(|mailbox| mailbox.sponsor == sponsor)
            .unwrap();
        Id::unique((
            "mailbox-options",
            (&mailbox.channel, &mailbox.endpoint, &mailbox.sponsor),
        ))
    };
    screen.click_control(menu(&mine.identity));
    screen.click("Retry sync");
    screen.until("Mailbox sync retry requested.");
    screen.click_control(menu(&writer_status.identity));
    assert!(
        !screen
            .labels
            .iter()
            .any(|(label, _)| label == "Withdraw sponsorship…")
    );
    screen.click("Revoke authorization…");
    screen.click("Revoke mailbox authorization");
    admin_api.until(
        &Request::MailboxList,
        "mailbox authorization revoked",
        |value| {
            value["registrations"].as_array().is_some_and(|rows| {
                rows.len() == 2 && rows.iter().all(|row| row["active"] == false)
            })
        },
    );
    screen.until("Revoked");
}

#[test]
fn peers_exchange_pairing_addresses_and_network_settings_ask_before_they_are_lost() {
    use airc_state::settings::Daemon;

    let fixture = Fixture::new(3);
    let first = fixture.state("first");
    let second = fixture.state("second");
    let first_daemon = fixture.start(&first);
    let second_daemon = fixture.start(&second);
    let first_status: Status = first_daemon.call_as(&Request::Status).unwrap();
    let show_direct_peers = |screen: &mut Screen| {
        screen.until("Connected");
        screen.click_control(Id::unique(panels::DAEMON_STATUS));
        screen.click_top("Peers");
        screen.until("Peers stay saved while offline.");
    };
    let mut sender = Screen::new(&first);
    let [width, height] = crate::settings::Window::MIN.size();
    sender.size = egui::vec2(width, height);
    show_direct_peers(&mut sender);
    sender.click("Add peer…");
    sender.click("Copy address");
    let copied = sender.copied_text.clone().unwrap();
    sender.click("Cancel");
    let original = airc_api::text::parse_peer_addr(&first_status.addr).unwrap();
    let mut address = airc_api::text::parse_peer_addr(&copied).unwrap();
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
    receiver.click("Paste pairing address");
    receiver.input("not an address");
    receiver.until("This is not a pairing address.");
    receiver.key(egui::Key::A, Modifiers::COMMAND);
    receiver.input(&airc_api::text::peer_addr(&address));
    receiver.click("Add peer");
    receiver.until("Peer added.");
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
    // A peer advertises its release version without the source commit.
    let release = format!("AiRC {}", airc_proto::RELEASE_VERSION);
    receiver.until(&release);
    sender.until(&release);
    let bounds = |screen: &Screen| {
        screen
            .ctx
            .memory(|memory| memory.area_rect(Id::unique("settings-window")))
            .unwrap()
    };
    let before = bounds(&receiver);
    receiver.click("Network");
    receiver.until("Running settings match saved settings.");
    assert_eq!(bounds(&receiver), before);
    receiver.click_top("Peers");
    receiver.until(&release);
    assert_eq!(bounds(&receiver), before);
    let add = receiver.wait_for_label("Add peer…", |label, _| label == "Add peer…");
    let peer = receiver.wait_for_label(&release, |label, _| label.contains(&release));
    assert!(add.y < peer.y);

    // A form with no route is refused before it is written.
    receiver.click("Network");
    receiver.click("None");
    receiver.click("Use direct paths");
    receiver.until("No route left. Turn on direct paths or choose a relay.");
    receiver.until("Unsaved changes.");
    receiver.click("Discard");
    receiver.until("Running settings match saved settings.");

    // Many custom relays fit the form, and Discard brings back what is saved.
    receiver.click("Custom");
    receiver.click("https://relay.example/");
    receiver.paint(vec![egui::Event::Paste(
        (1..=24)
            .map(|index| format!("https://relay{index}.example/"))
            .collect::<Vec<_>>()
            .join("\n"),
    )]);
    receiver.until("Routing");
    receiver.until("Maximum retry delay");
    // At minimum height the custom relay editor pushes Discovery below the fold.
    let scroll = |screen: &mut Screen, down: f32| {
        let over = screen.wait_for_label("Routing or Discovery", |label, _| {
            label == "Discovery" || label == "Routing"
        });
        screen.paint(vec![
            egui::Event::PointerMoved(over),
            egui::Event::MouseWheel {
                source: egui::MouseWheelSource::Unknown,
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -down),
                phase: egui::TouchPhase::Move,
                modifiers: Modifiers::NONE,
            },
        ]);
    };
    scroll(&mut receiver, 400.0);
    receiver.until("Discovery");
    receiver.click("Discard");
    receiver.until("No DNS zone");

    // Closing with an unsaved edit asks first; a saved edit asks for a restart.
    receiver.click("No DNS zone");
    receiver.input("draft.example");
    receiver.click_control(Id::unique(crate::settings_window::CLOSE));
    receiver.until("Save network changes?");
    receiver.until("You changed DNS discovery zone.");
    receiver.click("Keep editing");
    assert!(receiver.chat.app.settings.is_some());
    receiver.click("Save");
    scroll(&mut receiver, -400.0);
    receiver.until("Restart required.");
    receiver.click("Daemon");
    receiver.until("Running · restart required");
    assert_eq!(
        Daemon::load(&second).unwrap(),
        Daemon {
            dns_discovery: Some("draft.example".into()),
            ..initial_settings
        }
    );
    receiver.click_control(Id::unique(crate::settings_window::CLOSE));
    assert!(receiver.chat.app.settings.is_none());
}

#[test]
fn version_warning_opens_the_endpoint_in_peer_connections() {
    use airc_net::iroh::Transport;
    use airc_net::{Config, Relays};
    use airc_proto::MIN_WIRE_VERSION;

    let fixture = Fixture::new(2);
    let paths = fixture.state("version-warning");
    let daemon = fixture.start(&paths);
    let status: Status = daemon.call_as(&Request::Status).unwrap();
    let address = airc_api::text::parse_peer_addr(&status.addr).unwrap();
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
        .call_as(&Request::PeerAdd(api::op::PeerAdd {
            addr: airc_api::text::peer_addr(&peer.addr()),
        }))
        .unwrap();
    runtime.block_on(async {
        tokio::time::timeout(
            std::time::Duration::from_secs(10),
            peer.send(&address.peer, &[MIN_WIRE_VERSION - 1, 0, 0, 0, 1]),
        )
        .await
        .unwrap()
        .unwrap();
    });

    let mut screen = Screen::new(&paths);
    screen.click_control(Id::unique(crate::notices::BUTTON));
    screen.until("A peer needs to update AiRC");
    screen.click("View peer updates");
    screen.until("Peers stay saved while offline.");
    screen.until(short(&saved.peer));
    screen.until("Peer needs an update");
    screen.until(&format!("Sync {} on peer", MIN_WIRE_VERSION - 1));
    runtime.block_on(peer.close());
}

/// Open Other daemons and wait for its rows to settle once the list arrives.
fn open_daemon_menu(screen: &mut Screen) {
    screen.click("Other daemons");
    screen.wait_for("the list of local daemons", |screen| {
        (!screen.chat.app.settings.as_ref()?.listing()).then_some(())
    });
}

#[cfg(unix)]
#[test]
fn the_daemon_menu_lists_ssh_connections_and_checks_a_new_one_first() {
    let fixture = Fixture::new(2);
    let paths = fixture.state("owner");
    let _daemon = fixture.start(&paths);
    crate::settings::Settings::update(&paths, |settings| {
        settings.ssh_connections = (1..=3)
            .map(|index| crate::RemoteDaemon {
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
    screen.until(&format!(
        "{} · Connected",
        crate::daemon_label::THIS_COMPUTER
    ));
    screen.click_control(Id::unique(panels::DAEMON_STATUS));
    screen.until("Running · 0 of 0 peers connected");
    open_daemon_menu(&mut screen);
    screen.until("SSH workstation 01");
    screen.until("workstation · not connected");
    screen.click("Add SSH connection…");
    screen.until("Step 1 of 2");
    screen.click("Continue");
    screen.until("Enter a connection name and an SSH host alias or user@host.");
    screen.click("Cancel");
    screen.click_control(Id::unique(crate::settings_window::CLOSE));
    assert!(screen.chat.app.settings.is_none());
}
