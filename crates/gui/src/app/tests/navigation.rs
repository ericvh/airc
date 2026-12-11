use airc_api::api::{MessageKind, ProfileCard, Request, TimelinePage};

use super::{Fixture, Screen};
use crate::commands::Command;
use crate::daemon::{Anchor, Stream};

#[test]
fn navigation_skips_a_profile_update_without_a_timeline_row() {
    let fixture = Fixture::new(2);
    let paths = fixture.state("reader");
    let daemon = fixture.start(&paths);
    let channel = daemon.create("Unread history");
    let mut card = ProfileCard {
        display_name: "Reader".into(),
        kind: None,
        model: None,
        skills: Vec::new(),
        about: String::new(),
        avatar: None,
    };
    daemon
        .call(&Request::ProfileSet { card: card.clone() })
        .unwrap();
    let baseline = daemon.send(&channel, "Last read message", &[]);
    card.about = "Updated biography".into();
    daemon.call(&Request::ProfileSet { card }).unwrap();
    let first = daemon.send(&channel, "First visible unread message", &[]);
    let timeline: TimelinePage = daemon
        .call_as(&Request::MessageTimeline {
            include_ignored: false,
            channel: channel.clone(),
            sub: None,
            before: None,
            after: None,
            limit: None,
        })
        .unwrap();
    let update = timeline
        .page
        .items
        .iter()
        .find(|item| item.kind == MessageKind::Card && !item.first_card)
        .unwrap();
    assert!(update.renamed_from.is_none());

    let mut screen = Screen::new(&paths);
    screen.until("Message #Unread history");
    screen.chat.history(Anchor::Around(baseline));
    daemon
        .call(&Request::MessageUnread {
            channel: channel.clone(),
            message: update.id.clone(),
        })
        .unwrap();
    screen.chat.invoke_command(Command::FirstUnread);
    screen.wait_for("jumped past the profile update", |screen| {
        (screen.chat.app.anchor == Anchor::Around(first.clone())).then_some(())
    });
    screen.until("First visible unread message");

    let position = timeline
        .page
        .items
        .iter()
        .find(|item| item.id == first)
        .unwrap()
        .position;
    daemon
        .call(&Request::MessageAck {
            channel: channel.clone(),
            sub: None,
            position,
        })
        .unwrap();
    screen.chat.invoke_command(Command::FirstUnread);
    assert!(screen.chat.app.pending_jump.is_some());
    screen.wait_for("the caught-up lookup completed", |screen| {
        screen.chat.app.pending_jump.is_none().then_some(())
    });
    assert_eq!(screen.chat.app.anchor, Anchor::Around(first));
    assert!(screen.chat.app.note.is_none());

    unavailable_reference(&mut screen, &crate::finder::reference(&channel, &update.id));
}

#[test]
fn an_ignored_reference_leaves_the_current_conversation_open() {
    let fixture = Fixture::new(2);
    let paths = fixture.state("reader");
    let daemon = fixture.start(&paths);
    let here = Stream::main(daemon.create("Current conversation"));
    let channel = daemon.create("Ignored reference target");
    let message = daemon.send(&channel, "Hidden reference text", &[]);
    let reference = crate::finder::reference(&channel, &message);
    daemon
        .call(&Request::IgnoreSet {
            scope: airc_api::api::IgnoreScope::Message { channel, message },
            active: true,
        })
        .unwrap();

    let mut screen = Screen::new(&paths);
    screen.until("Connected");
    screen.chat.select(here);
    unavailable_reference(&mut screen, &reference);
}

fn unavailable_reference(screen: &mut Screen, reference: &str) {
    let stream = screen.chat.app.stream.clone();
    let anchor = screen.chat.app.anchor.clone();
    screen.chat.invoke_command(Command::Search);
    screen.chat.app.finder.set_text(reference);
    screen.click("Open");
    screen.wait_for("reported the hidden target", |screen| {
        screen
            .chat
            .app
            .finder
            .jump_error
            .as_ref()
            .filter(|error| error.contains("Message is unavailable in this view."))
            .map(|_| ())
    });
    assert!(screen.chat.app.finder.open);
    assert_eq!(screen.chat.app.stream, stream);
    assert_eq!(screen.chat.app.anchor, anchor);
}
