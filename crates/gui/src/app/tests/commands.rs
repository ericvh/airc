//! Desktop command dispatch through the workspace and a live daemon.

use airc_api::api::{self, Invite, Request, Written};
use airc_daemon::state::Keys;

use egui::{Event, Id, Key, Modifiers};

use crate::{
    commands::Command,
    daemon::{Anchor, Stream},
    panels,
};

use super::{
    fixture::{Fixture, FixtureApi, Screen},
    loopback_ticket,
};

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
    api.call(&Request::ChannelCreate {
        name: "Sidebar design".into(),
        observers: Vec::new(),
        max_hops: None,
        sub_ttl_ms: None,
        max_subs: None,
        idem: None,
    })
    .unwrap();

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
fn watch_command_toggles_an_untouched_thread_and_respects_the_focused_thread() {
    let fixture = Fixture::new(2);
    let author = fixture.state("watch-author");
    let reader = fixture.state("watch-reader");
    let author_api = fixture.start(&author);
    let reader_api = fixture.start(&reader);
    let group: api::Channel = author_api
        .call_as(&Request::ChannelCreate {
            name: "Watch commands".into(),
            observers: Vec::new(),
            max_hops: None,
            sub_ttl_ms: None,
            max_subs: None,
            idem: None,
        })
        .unwrap();
    let send = |api: &FixtureApi<'_>, channel: &str, text: &str| -> Written {
        api.call_as(&Request::MessageSend {
            channel: channel.into(),
            sub: None,
            text: text.into(),
            mentions: Vec::new(),
            reply_to: None,
            idem: None,
        })
        .unwrap()
    };
    let root = send(&author_api, &group.channel, "A fresh thread");
    let invite: Invite = author_api
        .call_as(&Request::ChannelInvite {
            channel: group.channel.clone(),
            role: api::Role::Writer,
            history: api::History::Full,
            ttl_ms: 60_000,
            uses: 1,
            name: true,
        })
        .unwrap();
    reader_api
        .call(&Request::ChannelJoin {
            channel: loopback_ticket(&invite),
        })
        .unwrap();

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
    let next = send(&author_api, &group.channel, "A newer timeline message");
    screen.until("A newer timeline message");
    assert_eq!(
        screen.chat.app.timeline.menu_target(),
        Some(next.id.as_str())
    );
    assert!(crate::composer::has_thread_focus(&screen.ctx));
    assert!(screen.chat.command_enabled(Command::Watch));
    assert!(screen.chat.command_checked(Command::Watch));
    screen.chat.invoke_command(Command::Watch);
    screen.wait_for_label("thread unwatched indicator", |label, _| label == "Watch");
    let thread: api::ThreadPage = reader_api
        .call_as(&Request::MessageThread {
            channel: group.channel,
            message: root.id,
            before: None,
            after: None,
            limit: None,
        })
        .unwrap();
    assert!(!thread.watched);
    let reply = screen.wait_for_label("thread composer", |label, _| label == "Reply in thread");
    screen.click_at(reply);
    assert!(crate::composer::has_thread_focus(&screen.ctx));
    screen.chat.app.thread.as_mut().unwrap().error = Some("Unavailable".into());
    assert!(!screen.chat.command_enabled(Command::Watch));

    let dm: api::Channel = reader_api
        .call_as(&Request::ChannelDirect {
            identity: Keys::public(&author).unwrap().identity.to_string(),
        })
        .unwrap();
    send(&reader_api, &dm.channel, "Direct chat message");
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
    let channel: api::Channel = api
        .call_as(&Request::ChannelCreate {
            name: "Preview checks".into(),
            observers: Vec::new(),
            max_hops: None,
            sub_ttl_ms: None,
            max_subs: None,
            idem: None,
        })
        .unwrap();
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
    let fenced: Written = api
        .call_as(&Request::MessageSend {
            channel: channel.channel.clone(),
            sub: None,
            text: format!("```diff\n{patch}```"),
            mentions: Vec::new(),
            reply_to: None,
            idem: None,
        })
        .unwrap();
    screen.click_widget("open inline patch", |ctx| {
        ctx.data(|data| data.get_temp::<Id>(Id::unique(("patch-probe", &fenced.id))))
    });
    screen.until("+ let a = 2;");
    screen.click("utils.rs");
    screen.until("+ let b = 4;");
    screen.click_control(Id::unique("close-patch"));
    screen.wait_for("patch viewer to close", |screen| {
        screen.chat.app.patch.is_none().then_some(())
    });

    let attached: Written = api
        .call_as(&Request::MessageAttach {
            channel: channel.channel.clone(),
            sub: None,
            text: "Verified diff".into(),
            reply_to: None,
            data: airc_api::text::hex(patch.as_bytes()),
            media_type: Some("application/octet-stream".into()),
            name: Some("opaque.bin".into()),
            idem: None,
        })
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
    assert_eq!(
        screen.chat.app.stream.as_ref().unwrap().channel,
        channel.channel
    );
}
