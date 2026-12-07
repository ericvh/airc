//! Desktop command dispatch through the workspace and a live daemon.

use airc_daemon::{
    api::{self, Invite, Request, Written},
    state::Keys,
};

use crate::{commands::Command, daemon::Stream};

use super::{
    fixture::{Fixture, FixtureApi, Screen},
    loopback_ticket,
};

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
    assert!(!screen.labels.iter().any(|(label, _)| label == "Watch"));
}
