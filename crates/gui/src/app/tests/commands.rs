//! Desktop command dispatch through the workspace and a live daemon.

use airc_api::api::{self, Request, Written};
use airc_daemon::state::Keys;

use egui::{Event, Id, Key, Modifiers};

use crate::{
    attachment::Destination,
    commands::Command,
    daemon::{Anchor, Stream},
    panels,
    settings_window::Pane,
};

use super::fixture::{Fixture, Screen};

#[test]
fn invitation_copy_feedback_belongs_to_the_invitation_copied() {
    let fixture = Fixture::new(1);
    let paths = fixture.state("invitation-copy");
    let daemon = fixture.start(&paths);
    daemon.create("Invitations");
    let mut screen = Screen::new(&paths);
    screen.until("Message #Invitations");
    screen.chat.invoke_command(Command::Invite);
    screen.click("Generate and copy");
    screen.until("Copied");
    assert!(screen.copied_text.take().is_some());
    screen.click("Done");

    screen.chat.invoke_command(Command::Invite);
    screen.click("Generate invitation");
    screen.until("Invitation ready");
    assert!(screen.copied_text.is_none());
    assert!(
        screen
            .labels
            .iter()
            .any(|(label, _)| label == "Copy invitation")
    );
    assert!(!screen.labels.iter().any(|(label, _)| label == "Copied"));
}

#[test]
fn new_task_in_the_composer_posts_only_after_confirmation() {
    let fixture = Fixture::new(1);
    let paths = fixture.state("composer-task");
    let daemon = fixture.start(&paths);
    let channel = daemon.create("Planning");
    let list = Request::TaskList(api::op::TaskList {
        channel,
        state: None,
    });
    let mut screen = Screen::new(&paths);
    let button = Id::unique("send-message").with("new-task");
    screen.until("Message #Planning");
    screen.click_control(button);
    screen.until("Task request");
    screen.input("A new request");
    screen.until("A new request");
    screen.click("Cancel");

    screen.click("Message #Planning");
    screen.input("Review the release");
    screen.click_control(button);
    screen.until("Create task");
    screen.key(Key::Escape, Modifiers::NONE);
    screen.until("Review the release");
    assert!(
        daemon.call(&list).unwrap()["tasks"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    screen.click_control(button);
    screen.until("Create task");
    screen.key(Key::End, Modifiers::NONE);
    screen.input(" notes");
    screen.click("Create task");
    screen.until("Message #Planning");
    let tasks = daemon.call(&list).unwrap();
    let rows = tasks["tasks"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["request"]["text"], "Review the release notes");
    assert!(!screen.chat.app.details_open);
}

#[test]
fn promoting_a_chat_preserves_the_message_and_unrelated_draft() {
    let fixture = Fixture::new(2);
    let paths = fixture.state("promote-chat");
    let peer = fixture.state("promote-recipient");
    let guest = fixture.start(&peer);
    let key = Keys::public(&peer).unwrap().identity.to_string();
    let daemon = fixture.start(&paths);
    let channel = daemon.create("Planning");
    daemon.share(&guest, &channel);
    let text = "Review **release notes**";
    let id = daemon.send(&channel, text, &[&key]);
    let mut screen = Screen::new(&paths);
    screen.click("Message #Planning");
    screen.input("Unfinished draft");
    let promote = |screen: &mut Screen| {
        screen.click_widget("message menu", |ctx| {
            ctx.data(|data| data.get_temp::<Id>(Id::unique(("message-menu-probe", &id))))
        });
        screen.click("Promote to task…");
        screen.until("Create a task in #Planning");
        screen.until("Address participants (1 selected)");
        screen.until(text);
    };
    promote(&mut screen);
    screen.click("Cancel");
    screen.until("Unfinished draft");
    promote(&mut screen);
    screen.key(Key::End, Modifiers::NONE);
    screen.input(" by Friday");
    screen.click("Create task");
    screen.wait_for("task created", |screen| {
        screen.chat.app.modal.is_none().then_some(())
    });
    screen.until("Unfinished draft");
    let tasks = daemon
        .call(&Request::TaskList(api::op::TaskList {
            channel,
            state: None,
        }))
        .unwrap();
    let rows = tasks["tasks"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["request"]["mentions"][0], key);
    assert_eq!(
        rows[0]["request"]["text"],
        "Review **release notes** by Friday"
    );
    let original = screen.chat.app.item(&id).unwrap();
    assert_eq!(original.kind, api::MessageKind::Chat);
    assert_eq!(original.text, text);
}

#[test]
fn attachment_availability_uses_the_composer_that_submitted_the_command() {
    let fixture = Fixture::new(1);
    let paths = fixture.state("attachment-command");
    let daemon = fixture.start(&paths);
    let channel = daemon.create("Attachment destinations");
    let root = daemon.send(&channel, "A thread root", &[]);
    let mut screen = Screen::new(&paths);
    screen.until("A thread root");
    screen.chat.open_thread(root.clone(), false, None);
    screen.until("Reply in thread");
    assert!(
        screen
            .ctx
            .read_response(Id::unique("send-thread-reply").with("new-task"))
            .is_none()
    );
    let main = Destination {
        stream: Stream::main(channel),
        reply_to: None,
    };
    let thread = Destination {
        stream: main.stream.clone(),
        reply_to: Some(root),
    };
    screen.chat.app.drafts.get_mut(&main).unwrap().loading_image = true;
    screen.wait_for("attachment disables task creation", |screen| {
        let button = screen
            .ctx
            .read_response(Id::unique("send-message").with("new-task"))?;
        (!button.enabled()).then_some(())
    });
    assert!(!screen.chat.command_enabled(Command::Attach));
    assert!(screen.chat.attachment_enabled(&thread));
}

#[test]
fn identity_rechecks_a_changed_contact_without_scanning_for_other_daemons() {
    let fixture = Fixture::new(1);
    let paths = airc_state::Paths::at(fixture.root.path().join("identity"));
    Keys::create_with_suite(&paths, airc_crypto::suites::Hybrid::ID, None).unwrap();
    let _daemon = fixture.start(&paths);
    let mut screen = Screen::new(&paths);
    screen.until("Connected");
    let contact = screen
        .chat
        .app
        .workspace
        .as_ref()
        .unwrap()
        .identity
        .contact
        .clone();
    screen.chat.open_settings(Pane::Identity);
    screen.paint(Vec::new());
    let settings = screen.chat.app.settings.as_mut().unwrap();
    assert!(!settings.daemon().discovery_started());
    let form = settings.account().unwrap();
    assert!(form.supports_compact_contact(&contact));
    assert!(!form.supports_compact_contact("invalid"));
    screen.until("Create compact contact");
    screen.chat.open_settings(Pane::Daemons);
    screen.paint(Vec::new());
    let settings = screen.chat.app.settings.as_mut().unwrap();
    assert!(settings.daemon().discovery_started());
}

#[test]
fn settings_navigation_shows_the_selected_connection_pane_on_the_click_frame() {
    let fixture = Fixture::new(1);
    let paths = fixture.state("settings-navigation");
    let mut screen = Screen::new(&paths);
    screen.chat.open_settings(Pane::Daemon);
    let pos = screen.wait_for_label("Network pane navigation", |label, _| label == "Network");
    let button = |pressed| Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    screen.paint(vec![Event::PointerMoved(pos), button(true)]);
    screen.paint(vec![button(false)]);
    assert!(
        screen.labels.iter().any(|(label, _)| label == "Routing"),
        "the Network body must appear in the same frame as its heading"
    );
}

#[test]
fn channel_header_reveals_actions_and_collapses_the_group_list() {
    let fixture = Fixture::new(1);
    let owner = fixture.state("channel-header");
    let api = fixture.start(&owner);
    let mut screen = Screen::new(&owner);
    screen.until("Connected");
    screen.until("No conversations yet");
    let header = Id::unique(panels::CHANNEL_SECTION);
    let add = header.with("create");
    screen.paint(vec![Event::PointerGone]);
    let idle_add = screen.ctx.read_response(add).unwrap();
    assert!(idle_add.enabled());
    assert!(!idle_add.sense.senses_click());
    screen.ctx.memory_mut(|memory| memory.request_focus(header));
    screen.paint(Vec::new());
    assert!(screen.ctx.memory(|memory| memory.has_focus(header)));
    screen.key(Key::Tab, Modifiers::NONE);
    screen.paint(Vec::new());
    assert!(screen.ctx.memory(|memory| memory.has_focus(add)));
    assert!(screen.ctx.read_response(add).unwrap().sense.senses_click());
    screen.ctx.memory_mut(|memory| memory.surrender_focus(add));
    screen.click_control(add);
    screen.until("Create a channel");
    screen.input("Sidebar engineering");
    screen.click("Create channel");
    screen.until("Message #Sidebar engineering");
    api.create("Sidebar design");

    let is_design_row =
        |label: &str, at: egui::Pos2| label == "Sidebar design" && (65.0..300.0).contains(&at.x);
    screen.wait_for_label("second group row", is_design_row);
    assert!(screen.chat.command_enabled(Command::NextConversation));
    screen.click_control(header);
    assert!(
        !screen
            .labels
            .iter()
            .any(|(label, at)| is_design_row(label, *at))
    );
    assert!(!screen.chat.command_enabled(Command::NextConversation));

    screen.click_control(header.with("filter"));
    let filter = Id::unique(panels::FILTER_ID);
    assert!(screen.ctx.memory(|memory| memory.has_focus(filter)));
    screen.input("design");
    screen.wait_for_label("matching group from a collapsed section", is_design_row);
    screen.click_control(Id::unique("clear-filter"));
    assert!(screen.chat.app.filter.is_empty());
    assert!(
        !screen
            .labels
            .iter()
            .any(|(label, at)| is_design_row(label, *at))
    );

    screen.click_control(header.with("more"));
    screen.click("Join a channel");
    screen.until("Invitation or channel token");
}

#[test]
fn direct_messages_collapse_independently_and_reappear_while_filtering() {
    let fixture = Fixture::new(2);
    let owner = fixture.state("direct-header");
    let peer = fixture.state("peer");
    let api = fixture.start(&owner);
    let peer_api = fixture.start(&peer);
    let group = peer_api.create("Design");
    peer_api.send(&group, "Welcome to Design", &[]);
    peer_api.share(&api, &group);
    let mut screen = Screen::new(&owner);
    screen.until("Welcome to Design");
    screen.chat.direct(
        Keys::public(&peer).unwrap().identity.to_string(),
        Some("Alex".into()),
    );
    screen.until("Direct messages");
    screen.chat.select(Stream::main(group));
    screen.until("Message #Design");
    let listed = |screen: &Screen, name: &str| {
        screen
            .labels
            .iter()
            .any(|(label, at)| label == name && (65.0..300.0).contains(&at.x))
    };
    assert!(listed(&screen, "Alex"));
    assert!(screen.chat.command_enabled(Command::NextConversation));
    screen.click("Direct messages");
    assert!(!listed(&screen, "Alex"));
    assert!(listed(&screen, "Design"));
    assert!(!screen.chat.command_enabled(Command::NextConversation));

    let channels = Id::unique(panels::CHANNEL_SECTION);
    screen.click_control(channels.with("filter"));
    screen.input("alex");
    screen.until("Alex");
    assert!(screen.chat.command_enabled(Command::NextConversation));
    screen.click_control(Id::unique("clear-filter"));
    assert!(!listed(&screen, "Alex"));

    screen.click_control(channels);
    assert!(!listed(&screen, "Design"));
    assert!(!listed(&screen, "Alex"));
    screen.click("Direct messages");
    assert!(listed(&screen, "Alex"));
    assert!(!listed(&screen, "Design"));
    assert!(screen.chat.command_enabled(Command::NextConversation));
}

#[test]
fn watch_command_toggles_an_untouched_thread_and_respects_the_focused_thread() {
    let fixture = Fixture::new(2);
    let author = fixture.state("watch-author");
    let reader = fixture.state("watch-reader");
    let author_api = fixture.start(&author);
    let reader_api = fixture.start(&reader);
    let group = author_api.create("Watch commands");
    let root = author_api.send(&group, "A fresh thread", &[]);
    author_api.share(&reader_api, &group);

    let mut screen = Screen::new(&reader);
    screen.until("A fresh thread");
    assert!(screen.chat.command_enabled(Command::Watch));
    assert!(!screen.chat.command_checked(Command::Watch));
    screen.chat.invoke_command(Command::Watch);
    screen.wait_for("watch command checked", |screen| {
        screen.chat.command_checked(Command::Watch).then_some(())
    });

    screen.chat.invoke_command(Command::Reply);
    screen.wait_for("focused thread composer", |screen| {
        crate::composer::has_thread_focus(&screen.ctx).then_some(())
    });
    screen.wait_for_label("thread watching indicator", |label, _| label == "Watching");
    let next = author_api.send(&group, "A newer timeline message", &[]);
    screen.until("A newer timeline message");
    assert_eq!(screen.chat.app.timeline.menu_target(), Some(next.as_str()));
    assert!(crate::composer::has_thread_focus(&screen.ctx));
    assert!(screen.chat.command_enabled(Command::Watch));
    assert!(screen.chat.command_checked(Command::Watch));
    screen.chat.invoke_command(Command::Watch);
    screen.wait_for_label("thread unwatched indicator", |label, _| label == "Watch");
    let thread: api::ThreadPage = reader_api
        .call_as(&Request::MessageThread(api::op::MessageThread {
            include_ignored: false,
            channel: group,
            message: root,
            before: None,
            after: None,
            limit: None,
        }))
        .unwrap();
    assert!(!thread.watched);
    let reply = screen.wait_for_label("thread composer", |label, _| label == "Reply in thread");
    screen.click_at(reply);
    assert!(crate::composer::has_thread_focus(&screen.ctx));
    screen.chat.app.thread.as_mut().unwrap().error = Some("Unavailable".into());
    assert!(!screen.chat.command_enabled(Command::Watch));

    let dm: api::Channel = reader_api
        .call_as(&Request::ChannelDirect(api::op::ChannelDirect {
            identity: Keys::public(&author).unwrap().identity.to_string(),
        }))
        .unwrap();
    reader_api.send(&dm.channel, "Direct chat message", &[]);
    screen.chat.select(Stream::main(dm.channel));
    screen.until("Direct chat message");
    assert!(!screen.chat.command_enabled(Command::Watch));
    screen.chat.invoke_command(Command::Reply);
    screen.wait_for("direct thread composer", |screen| {
        crate::composer::has_thread_focus(&screen.ctx).then_some(())
    });
    assert!(!screen.chat.command_enabled(Command::Watch));
    assert!(
        !screen
            .labels
            .iter()
            .any(|(label, _)| matches!(label.as_str(), "Watch" | "Watching"))
    );
}

#[test]
fn desktop_commands_date_and_patch_actions_open_their_workspace_views() {
    let fixture = Fixture::new(1);
    let owner = fixture.state("desktop-controls");
    let api = fixture.start(&owner);
    let channel = api.create("Preview checks");
    let mut screen = Screen::new(&owner);
    screen.until("Message #Preview checks");
    assert!(!screen.chat.command_enabled(Command::Reply));

    screen.chat.invoke_command(Command::Activity);
    let dock = screen.wait_for_label("docked Activity title", |label, _| label == "Activity");
    let composer = screen.wait_for_label("conversation composer", |label, _| {
        label == "Message #Preview checks"
    });
    assert!(dock.x > composer.x);
    assert!(screen.chat.command_checked(Command::Activity));
    assert!(!screen.chat.app.finder.open);
    screen.paint(vec![Event::Key {
        key: Key::K,
        physical_key: Some(Key::K),
        pressed: true,
        repeat: false,
        modifiers: Modifiers::COMMAND | Modifiers::SHIFT,
    }]);
    assert!(!screen.chat.app.finder.open);
    if screen.chat.app.activity.open {
        screen.click_control(Id::unique("close-activity"));
    }
    assert!(!screen.chat.command_checked(Command::Activity));

    screen.size = egui::vec2(325.0, 240.0);
    screen.chat.invoke_command(Command::Activity);
    let compact = screen.wait_for_label("compact Activity title", |label, _| label == "Activity");
    assert!((0.0..325.0).contains(&compact.x));
    screen.click_control(Id::unique("close-activity"));
    screen.size = egui::vec2(1180.0, 780.0);
    screen.until("Message #Preview checks");

    let patch = "--- a/file.rs\n+++ b/file.rs\n@@ -1 +1 @@\n-let a = 1;\n+let a = 2;\n\
                 --- a/utils.rs\n+++ b/utils.rs\n@@ -4 +4 @@\n-let b = 3;\n+let b = 4;\n";
    let fenced = api.send(&channel, &format!("```diff\n{patch}```"), &[]);
    screen.click_widget("open inline patch", |ctx| {
        ctx.data(|data| data.get_temp::<Id>(Id::unique(("patch-probe", &fenced))))
    });
    screen.until("+ let a = 2;");
    screen.click("utils.rs");
    screen.until("+ let b = 4;");
    screen.click_control(Id::unique("close-patch"));
    screen.wait_for("patch viewer to close", |screen| {
        screen.chat.app.patch.is_none().then_some(())
    });

    let attached: Written = api
        .call_as(&Request::MessageAttach(api::op::MessageAttach {
            channel: channel.clone(),
            sub: None,
            text: "Verified diff".into(),
            reply_to: None,
            data: airc_api::text::hex(patch.as_bytes()),
            media_type: Some("application/octet-stream".into()),
            name: Some("opaque.bin".into()),
            idem: None,
        }))
        .unwrap();
    screen.size = egui::vec2(650.0, 560.0);
    screen.click_widget("open attached patch", |ctx| {
        ctx.data(|data| data.get_temp::<Id>(Id::unique(("patch-attachment-probe", &attached.id))))
    });
    screen.wait_for("verified diff to display", |screen| {
        screen
            .chat
            .app
            .patch
            .as_ref()?
            .result
            .as_ref()?
            .as_ref()
            .ok()
            .map(|_| ())
    });
    screen.until("+ let a = 2;");
    screen.click_control(Id::unique("close-patch"));
    screen.size = egui::vec2(1180.0, 780.0);
    let date = jiff::Timestamp::now()
        .to_zoned_datetime(jiff::tz::TimeZone::system())
        .strftime("%A, %B %-d, %Y")
        .to_string();
    screen.click(&date);
    screen.click("The very beginning");
    screen.wait_for("date jump", |screen| {
        matches!(screen.chat.app.anchor, Anchor::Around(_)).then_some(())
    });
    assert_eq!(screen.chat.app.stream.as_ref().unwrap().channel, channel);
}

#[test]
fn command_suggestions_expand_again_after_filtering() {
    let fixture = Fixture::new(1);
    let owner = fixture.state("slash-menu");
    let api = fixture.start(&owner);
    api.create("Choices");
    let mut screen = Screen::new(&owner);
    screen.click("Message #Choices");
    screen.input("/rea");
    screen.until("Mark this conversation as read");
    screen.paint(Vec::new());
    for _ in 0..3 {
        screen.key(Key::Backspace, Modifiers::NONE);
    }
    screen.paint(Vec::new());
    screen.paint(Vec::new());
    let visible = |screen: &Screen| {
        screen
            .labels
            .iter()
            .filter(|(name, _)| {
                crate::slash::COMMANDS
                    .iter()
                    .any(|cmd| name.strip_prefix('/') == Some(cmd.name))
            })
            .count()
    };
    assert_eq!(visible(&screen), 10);
    screen.key(Key::ArrowUp, Modifiers::NONE);
    screen.until("/token");
    screen.input("rea");
    screen.until("Mark this conversation as read");
    assert_eq!(visible(&screen), 1);
    screen.size = egui::vec2(380.0, 360.0);
    for _ in 0..3 {
        screen.key(Key::Backspace, Modifiers::NONE);
    }
    screen.paint(Vec::new());
    screen.paint(Vec::new());
    // The toolbar wraps to several lines here. Keep the list above it.
    let composer = screen
        .ctx
        .data(|data| {
            data.get_temp::<(u64, egui::Rect)>(Id::unique("send-message").with("drop-area"))
        })
        .unwrap()
        .1;
    let menu = screen
        .ctx
        .memory(|memory| memory.area_rect(Id::unique("send-message").with("mention-list")))
        .unwrap();
    assert!(menu.bottom() <= composer.top());
    assert!(screen.ctx.content_rect().contains_rect(menu));
    assert!((1..10).contains(&visible(&screen)));
    screen.size = egui::vec2(1180.0, 780.0);
    screen.paint(Vec::new());
    screen.paint(Vec::new());
    assert_eq!(visible(&screen), 10);
    screen.key(Key::Tab, Modifiers::NONE);
    assert!(
        screen
            .chat
            .app
            .drafts
            .values()
            .any(|draft| draft.text == "/attach")
    );
}

#[test]
fn a_draft_that_starts_with_a_slash_runs_a_command_and_is_not_sent() {
    let fixture = Fixture::new(1);
    let owner = fixture.state("slash-commands");
    let api = fixture.start(&owner);
    let channel = api.create("Slash");
    let mut screen = Screen::new(&owner);
    screen.click("Message #Slash");
    let draft = |screen: &Screen| {
        let drafts = &screen.chat.app.drafts;
        drafts
            .values()
            .next()
            .map_or(String::new(), |draft| draft.text.clone())
    };
    let last = |screen: &Screen| {
        let page = screen.chat.app.timeline.page.as_ref()?;
        page.items.last().map(|message| message.text.clone())
    };

    // The typed letters list the commands they start, and Enter writes the
    // chosen one. A second Enter sends the draft, which runs the command.
    let created = last(&screen);
    screen.input("/to");
    screen.wait_for_label("listed command", |label, _| label == "/token");
    screen.key(Key::Enter, Modifiers::NONE);
    assert_eq!(draft(&screen), "/token");
    screen.key(Key::Enter, Modifiers::NONE);
    screen.wait_for("copied channel token", |screen| {
        (screen.copied_text.as_deref() == Some(channel.as_str())).then_some(())
    });
    assert_eq!(draft(&screen), "");
    assert_eq!(last(&screen), created);

    // A command's text fills the field of the window it opens.
    screen.input("/search needle");
    screen.key(Key::Enter, Modifiers::NONE);
    assert!(screen.chat.app.finder.open);
    assert_eq!(draft(&screen), "");
    screen.chat.act(super::super::actions::Action::Finder(
        crate::finder::FinderAction::Close,
    ));

    // An unknown name is refused and stays in the draft.
    screen.click("Message #Slash");
    screen.input("/nope");
    screen.key(Key::Enter, Modifiers::NONE);
    screen.until("There is no command /nope");
    assert_eq!(draft(&screen), "/nope");
    assert_eq!(last(&screen), created);

    // A second slash sends the rest as a message.
    screen.chat.app.drafts.clear();
    screen.paint(Vec::new());
    screen.input("//nope");
    screen.key(Key::Enter, Modifiers::NONE);
    screen.wait_for("sent message", |screen| {
        (last(screen).as_deref() == Some("/nope")).then_some(())
    });
}

fn sign_lifecycle(
    paths: &airc_state::Paths,
    proposal: &api::LifecycleStatement,
    boundary: Option<&str>,
) -> Vec<u8> {
    use airc_api::text;
    use airc_crypto::Registry;
    use airc_proto::lifecycle::{
        ArchiveBoundary, LifecycleApprover, LifecycleAuthorityHead, LifecycleDraft,
        LifecycleStatement,
    };

    let registry = Registry::default();
    let statement =
        LifecycleStatement::from_bytes(&text::unhex(&proposal.statement).unwrap(), &registry)
            .unwrap();
    let boundary = boundary.map(|boundary| {
        ArchiveBoundary::from_bytes(
            &text::unhex(boundary).unwrap(),
            statement.action(),
            &registry,
        )
        .unwrap()
    });
    let genesis = airc_proto::decode_strict(&text::unhex(&proposal.genesis).unwrap()).unwrap();
    let draft =
        LifecycleDraft::new(statement, genesis, boundary, vec![], vec![], &registry).unwrap();
    let secret = Keys::load(paths, None).unwrap().identity;
    let approval = draft
        .statement()
        .endorse(
            LifecycleApprover::CreatingOwner,
            LifecycleAuthorityHead::Genesis,
            &secret,
            &registry,
        )
        .unwrap();
    draft
        .certify(vec![approval], &registry)
        .unwrap()
        .to_bytes(&registry)
        .unwrap()
}

pub(super) fn submit_lifecycle(
    daemon: &super::fixture::FixtureApi<'_>,
    paths: &airc_state::Paths,
    proposal: api::LifecycleStatement,
    boundary: Option<&str>,
) {
    use airc_api::text;
    use airc_crypto::Registry;
    use airc_proto::lifecycle::LifecycleProofRef;

    let registry = Registry::default();
    let bytes = sign_lifecycle(paths, &proposal, boundary);
    let reference = LifecycleProofRef::new(
        text::parse_channel(&proposal.channel).unwrap(),
        &bytes,
        &registry,
    )
    .unwrap();
    let submitted: api::LifecycleSubmission = daemon
        .call_as(&Request::ChannelLifecycleSubmit(
            api::op::ChannelLifecycleSubmit {
                channel: proposal.channel,
                digest: text::hex(&reference.digest.bytes),
                offset: 0,
                total_bytes: bytes.len().try_into().unwrap(),
                part: text::hex(&bytes),
            },
        ))
        .unwrap();
    assert_eq!(
        submitted.disposition,
        Some(api::LifecycleDisposition::Selected)
    );
}

#[test]
fn the_channel_window_lists_the_endpoint_that_applied_the_archive() {
    let fixture = Fixture::new(3);
    let paths = fixture.state("archive-holder");
    let guest = fixture.state("archive-reader");
    let daemon = fixture.start(&paths);
    let reader = fixture.start(&guest);
    let endpoint = reader
        .call_as::<api::Status>(&Request::Status)
        .unwrap()
        .endpoint;
    let channel = daemon.create("Shared archive");
    daemon.share(&reader, &channel);
    reader.send(&channel, "Joined", &[]);
    let mut screen = Screen::new(&paths);
    screen.until("Shared archive");
    screen.chat.select(Stream::main(channel.clone()));
    screen.until("Joined");
    screen.click_control(Id::unique("conversation-options"));
    screen.click("Archive & delete…");
    screen.until("Preview archive");

    let preview: api::ChannelArchivePreview = daemon
        .call_as(&Request::ChannelArchivePreview(
            api::op::ChannelArchivePreview {
                channel: channel.clone(),
                accept_partial: false,
                wait_ms: 0,
            },
        ))
        .unwrap();
    submit_lifecycle(
        &daemon,
        &paths,
        preview.proposal.unwrap(),
        Some(&preview.boundary),
    );
    let lifecycle = Request::ChannelLifecycleStatus(api::op::ChannelLifecycleStatus {
        channel: channel.clone(),
    });
    daemon.until(&lifecycle, "the member's signed archive claim", |status| {
        status["archive_claim_peers"][0] == endpoint
    });
    screen.click("Refresh status");
    screen.click("Signed archive claims at last refresh (1)");
    screen.until("claimed to have applied this archive boundary");
    screen.until(&endpoint);

    let deletion = daemon
        .call_as(&Request::ChannelDeletePrepare(
            api::op::ChannelDeletePrepare { channel },
        ))
        .unwrap();
    submit_lifecycle(&daemon, &paths, deletion, None);
    let selected: api::ChannelLifecycle = daemon.call_as(&lifecycle).unwrap();
    assert_eq!(selected.state, api::ChannelLifecycleState::Deleted);
    assert!(selected.archive_claim_peers.is_empty());
}

#[test]
fn deleting_a_forward_source_removes_its_preview_from_the_open_destination() {
    let fixture = Fixture::new(3);
    let paths = fixture.state("forward-deletion");
    let daemon = fixture.start(&paths);
    let source = daemon.create("Original notes");
    let destination = daemon.create("Discussion");
    let guest = fixture.state("forward-reader");
    let reader = fixture.start(&guest);
    let endpoint = reader
        .call_as::<api::Status>(&Request::Status)
        .unwrap()
        .endpoint;
    daemon.share(&reader, &source);
    reader.send(&source, "Joined", &[]);
    let message = daemon.send(&source, "Content only in the source", &[]);
    let preview: api::ChannelArchivePreview = daemon
        .call_as(&Request::ChannelArchivePreview(
            api::op::ChannelArchivePreview {
                channel: source.clone(),
                accept_partial: false,
                wait_ms: 0,
            },
        ))
        .unwrap();
    let late = daemon.send(&source, "Outside the archive cut", &[]);
    for (id, comment) in [(&message, "Keep this comment"), (&late, "Another comment")] {
        daemon
            .call(&Request::MessageForward(api::op::MessageForward {
                channel: destination.clone(),
                sub: None,
                from: source.clone(),
                message: id.clone(),
                text: comment.into(),
                mentions: vec![],
                idem: None,
            }))
            .unwrap();
    }
    let stale: api::Message = daemon
        .call_as(&Request::MessageFetch(api::op::MessageFetch {
            include_ignored: false,
            channel: source.clone(),
            message: late.clone(),
            wait_ms: Some(0),
        }))
        .unwrap();
    let mut screen = Screen::new(&paths);
    screen.until("Connected");
    screen.chat.select(Stream::main(destination.clone()));
    screen.until("Keep this comment");
    screen.until("Content only in the source");
    screen.until("Outside the archive cut");
    let root = screen
        .chat
        .app
        .timeline
        .page
        .as_ref()
        .unwrap()
        .items
        .iter()
        .find(|message| message.text == "Another comment")
        .unwrap()
        .id
        .clone();
    screen.chat.open_thread(root, false, None);
    screen.wait_for("the forwarded message in both timelines", |screen| {
        (screen
            .labels
            .iter()
            .filter(|(text, _)| text.contains("Outside the archive cut"))
            .count()
            == 2)
            .then_some(())
    });
    let late_key = (source.clone(), late);
    let old_serial = screen.chat.lookup_serial;
    let listed = screen.chat.app.workspace.clone().unwrap();
    let mut missing = listed.clone();
    missing.channels.retain(|held| held.channel != source);
    screen
        .chat
        .handle(crate::daemon::Event::Workspace(Box::new(Ok(missing))));
    assert_eq!(
        crate::forward::get(&screen.ctx, &late_key),
        Some(crate::forward::Original::Unreadable)
    );
    screen
        .chat
        .handle(crate::daemon::Event::Workspace(Box::new(Ok(listed))));
    let pending = crate::forward::get(&screen.ctx, &late_key);
    assert!(matches!(
        pending,
        Some(crate::forward::Original::Loading(_))
    ));
    screen.chat.handle(crate::daemon::Event::Original(
        old_serial,
        late_key.clone(),
        Ok(Box::new(stale.clone())),
    ));
    assert_eq!(crate::forward::get(&screen.ctx, &late_key), pending);
    screen.until("Outside the archive cut");
    submit_lifecycle(
        &daemon,
        &paths,
        preview.proposal.unwrap(),
        Some(&preview.boundary),
    );
    screen.until("Forwarded from a conversation you cannot read");
    screen.until("Content only in the source");
    // A read started before the cut must not put the excluded text back.
    screen.chat.handle(crate::daemon::Event::Original(
        old_serial,
        late_key.clone(),
        Ok(Box::new(stale)),
    ));
    assert_eq!(
        crate::forward::get(&screen.ctx, &late_key),
        Some(crate::forward::Original::Unreadable)
    );
    screen.paint(Vec::new());
    assert!(
        !screen
            .labels
            .iter()
            .any(|(label, _)| label.contains("Outside the archive cut"))
    );
    let proposal = daemon
        .call_as(&Request::ChannelDeletePrepare(
            api::op::ChannelDeletePrepare {
                channel: source.clone(),
            },
        ))
        .unwrap();
    submit_lifecycle(&daemon, &paths, proposal, None);
    screen.wait_for("the source to leave the workspace", |screen| {
        (!screen
            .chat
            .app
            .channels()
            .iter()
            .any(|held| held.channel == source))
        .then_some(())
    });
    daemon.until(
        &Request::ChannelLifecycleStatus(api::op::ChannelLifecycleStatus {
            channel: source.clone(),
        }),
        "the peer to report the selected deletion proof",
        |status| {
            status["proof_peers"]
                .as_array()
                .is_some_and(|peers| peers.iter().any(|peer| peer == &endpoint))
        },
    );
    let key = (source, message);
    assert!(!matches!(
        crate::forward::get(&screen.ctx, &key),
        Some(crate::forward::Original::Held { .. })
    ));
    screen.wait_for("all original quotes to be unavailable", |screen| {
        (screen
            .labels
            .iter()
            .filter(|(label, _)| label.contains("Forwarded from a conversation you cannot read"))
            .count()
            == 3)
            .then_some(())
    });
    assert_eq!(screen.chat.app.stream, Some(Stream::main(destination)));
    assert!(
        screen
            .labels
            .iter()
            .any(|(label, _)| label.contains("Keep this comment"))
    );
    assert!(
        !screen
            .labels
            .iter()
            .any(|(label, _)| label.contains("Content only in the source"))
    );
}

#[test]
fn signed_closure_replaces_the_desktop_view_with_only_retained_history() {
    let fixture = Fixture::new(1);
    let paths = fixture.state("archive-view");
    let daemon = fixture.start(&paths);
    let channel = daemon.create("Release record");
    daemon.send(&channel, "Retained after closure", &[]);
    let preview: api::ChannelArchivePreview = daemon
        .call_as(&Request::ChannelArchivePreview(
            api::op::ChannelArchivePreview {
                channel: channel.clone(),
                accept_partial: false,
                wait_ms: 0,
            },
        ))
        .unwrap();
    let late: api::Written = daemon
        .call_as(&Request::SubchannelCreate(api::op::SubchannelCreate {
            channel: channel.clone(),
            parent: None,
            name: "late".into(),
            description: String::new(),
            idem: None,
        }))
        .unwrap();
    daemon
        .call(&Request::MessageSend(api::op::MessageSend {
            channel: channel.clone(),
            sub: Some(late.id.clone()),
            text: "Excluded after closure".into(),
            mentions: vec![],
            reply_to: None,
            idem: None,
        }))
        .unwrap();
    let mut screen = Screen::new(&paths);
    screen.until("Retained after closure");
    screen.chat.select(Stream {
        channel: channel.clone(),
        sub: Some(late.id),
    });
    screen.until("Excluded after closure");
    screen.wait_for("a writable group", |screen| {
        screen.chat.app.can_write().then_some(())
    });

    submit_lifecycle(
        &daemon,
        &paths,
        preview.proposal.unwrap(),
        Some(&preview.boundary),
    );
    screen.until("This channel is archived. Its history is read-only.");
    screen.until("Archives");
    screen.wait_for("the archived main stream", |screen| {
        (screen.chat.app.stream.as_ref() == Some(&Stream::main(channel.clone()))).then_some(())
    });
    assert!(!screen.chat.app.can_write());
    screen.until("Retained after closure");
    screen.click_control(Id::unique(panels::CHANNEL_SECTION));
    screen.paint(Vec::new());
    assert!(screen.labels.iter().any(|(label, _)| label == "Archives"));
    assert!(
        screen
            .labels
            .iter()
            .any(|(label, at)| { label == "Release record" && (65.0..300.0).contains(&at.x) })
    );
    assert!(
        !screen
            .labels
            .iter()
            .any(|(label, _)| label.contains("Excluded after closure"))
    );

    let proposal = daemon
        .call_as(&Request::ChannelDeletePrepare(
            api::op::ChannelDeletePrepare {
                channel: channel.clone(),
            },
        ))
        .unwrap();
    submit_lifecycle(&daemon, &paths, proposal, None);
    screen.wait_for("the deleted stream to close", |screen| {
        screen.chat.app.stream.is_none().then_some(())
    });
    assert!(screen.chat.app.timeline.page.is_none());
    assert!(
        !screen
            .labels
            .iter()
            .any(|(label, _)| label.contains("Retained after closure"))
    );
}

#[test]
fn the_channel_window_prepares_drafts_and_confirms_signed_closure_for_the_exact_group() {
    let fixture = Fixture::new(1);
    let paths = fixture.state("desktop-lifecycle");
    let daemon = fixture.start(&paths);
    let channel = daemon.create("Release review");
    let other = daemon.create("Other review");
    daemon.send(&channel, "A release note", &[]);
    let mut screen = Screen::new(&paths);
    screen.until("Release review");
    screen.chat.select(Stream::main(channel.clone()));
    screen.until("A release note");
    screen.wait_for("membership in the release group", |screen| {
        screen.chat.app.can_write().then_some(())
    });
    screen.click_control(Id::unique("conversation-options"));
    screen.click("Archive & delete…");

    let root = fixture.root.path();
    let open_proof = |screen: &mut Screen, path| {
        crate::picker::Pending::choose_next(&screen.ctx, path);
        screen.click("Open signed proof…");
    };
    let save_draft = |screen: &mut Screen, path| {
        crate::picker::Pending::choose_next(&screen.ctx, path);
        screen.click("Save draft…");
        screen.until("Draft saved.");
    };
    screen.click("Preview archive");
    screen.until("Archive preview");
    let draft_path = root.join("archive.json");
    save_draft(&mut screen, draft_path.clone());
    let archive: api::ChannelArchivePreview =
        serde_json::from_slice(&std::fs::read(&draft_path).unwrap()).unwrap();
    assert_eq!(archive.channel, channel);
    let archive_path = root.join("release.archive.proof");
    std::fs::write(
        &archive_path,
        sign_lifecycle(&paths, &archive.proposal.unwrap(), Some(&archive.boundary)),
    )
    .unwrap();
    // A worker aiming at another primary must refuse before uploading.
    use crate::channel_window::lifecycle::{Job, Reply, Target};
    let target = Target {
        serial: 1,
        channel: channel.clone(),
        identity: "id:another-primary".into(),
    };
    let mut connection = airc_api::connection::Connection::new(
        airc_api::connection::Target::local(paths.clone()),
        std::time::Duration::from_secs(3),
    );
    let Reply::Proof(proof) = Job::LoadProof(archive_path.clone())
        .run(&target, &mut connection)
        .unwrap()
    else {
        panic!("Expected the signed proof");
    };
    assert!(matches!(
        (Job::Apply { proof, confirmation: channel.clone() }).run(&target, &mut connection),
        Err(ref error) if error.contains("daemon changed identities")
    ));
    let status = |id: &str| {
        daemon
            .call_as::<api::ChannelLifecycle>(&Request::ChannelLifecycleStatus(
                api::op::ChannelLifecycleStatus { channel: id.into() },
            ))
            .unwrap()
    };
    assert_eq!(status(&channel).state, api::ChannelLifecycleState::Open);

    open_proof(&mut screen, archive_path);
    screen.until("make the group read-only at its signed history boundary");
    let confirm = Id::unique("lifecycle-confirm");
    screen
        .ctx
        .memory_mut(|memory| memory.request_focus(confirm));
    screen.paint(Vec::new());
    screen.input(&channel);
    screen.click("Apply archive");
    screen.until("The daemon selected this proof.");
    screen.until("No recent signed archive claims at last refresh.");
    assert_eq!(status(&channel).state, api::ChannelLifecycleState::Archived);

    screen.click("Prepare deletion");
    screen.until("Deletion requires the creating owner and every permanent observer.");
    let draft_path = root.join("delete.json");
    save_draft(&mut screen, draft_path.clone());
    let deletion: api::LifecycleStatement =
        serde_json::from_slice(&std::fs::read(&draft_path).unwrap()).unwrap();
    assert_eq!(deletion.channel, channel);
    let unrelated: api::LifecycleStatement = daemon
        .call_as(&Request::ChannelDeletePrepare(
            api::op::ChannelDeletePrepare {
                channel: other.clone(),
            },
        ))
        .unwrap();
    let wrong_path = root.join("other.delete.proof");
    std::fs::write(&wrong_path, sign_lifecycle(&paths, &unrelated, None)).unwrap();
    open_proof(&mut screen, wrong_path);
    screen.until("lifecycle proof names another group");

    let deletion_path = root.join("release.delete.proof");
    std::fs::write(&deletion_path, sign_lifecycle(&paths, &deletion, None)).unwrap();
    open_proof(&mut screen, deletion_path);
    screen.until("purge their managed history");
    screen
        .ctx
        .memory_mut(|memory| memory.request_focus(confirm));
    screen.paint(Vec::new());
    screen.input(&other);
    screen.click("Apply deletion");
    assert_eq!(status(&channel).state, api::ChannelLifecycleState::Archived);
    assert_eq!(status(&other).state, api::ChannelLifecycleState::Open);
    screen
        .ctx
        .memory_mut(|memory| memory.request_focus(confirm));
    screen.paint(Vec::new());
    screen.key(Key::A, Modifiers::COMMAND);
    screen.input(&channel);
    screen.click("Apply deletion");
    screen.until("Local purge");
    assert_eq!(status(&channel).state, api::ChannelLifecycleState::Deleted);
    assert_eq!(status(&other).state, api::ChannelLifecycleState::Open);
    daemon.until(
        &Request::ChannelLifecycleStatus(api::op::ChannelLifecycleStatus { channel }),
        "the local purge to finish",
        |status| status["purge"] == "complete",
    );
    screen.click("Refresh status");
    screen.until("Local purge complete");
    screen.until("No recent proof receipts at last refresh.");
    screen.until("No recent signed deletion claims at last refresh.");
}
