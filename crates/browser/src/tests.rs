use super::*;

fn writer() -> Status {
    Status {
        group: "group".into(),
        identity: "writer".into(),
        issuer: "issuer".into(),
        writer: true,
        guest: false,
        expires_ms: 1000,
        archived: false,
    }
}

fn page(cursor: &str) -> Event {
    Event::Page(Page {
        cursor: cursor.into(),
        messages: Vec::new(),
        more: false,
    })
}

#[test]
fn refused_navigation_cannot_unlock_a_send_or_clear_a_later_draft() {
    let mut view = View {
        status: Some(writer()),
        draft: "first".into(),
        ..View::default()
    };
    view.read(Some("anchor".into()));
    assert!(view.post([1; 16]).is_none());
    assert!(matches!(
        view.update(Event::Refused),
        Some(Operation::Status {})
    ));
    assert!(matches!(
        view.access(writer()),
        Some(Operation::Read { before: None, .. })
    ));
    assert!(view.busy());
    view.update(page("latest"));
    assert_eq!(view.draft, "first");
    assert!(view.post([2; 16]).is_some());
    // A response from the superseded follow can precede Sent.
    assert!(view.update(Event::Refused).is_some());
    assert!(view.busy());
    assert!(view.update(Event::Sent).is_none());
    assert!(matches!(
        view.access(writer()),
        Some(Operation::Read { before: None, .. })
    ));
    assert!(view.draft.is_empty());
    view.update(page("after send"));
    assert!(!view.busy());
    view.draft.push_str("next");
    assert!(view.update(Event::Sent).is_none());
    assert_eq!(view.draft, "next");
}

#[test]
fn refused_reply_preserves_the_draft_and_follows_the_latest_page() {
    let mut view = View {
        status: Some(writer()),
        draft: "keep this".into(),
        reply: Some("gone".into()),
        ..View::default()
    };
    assert!(matches!(view.post([1; 16]), Some(Operation::Send { .. })));
    assert!(view.update(page("retraction")).is_none());
    assert!(view.busy());
    assert!(matches!(
        view.update(Event::Refused),
        Some(Operation::Status {})
    ));
    assert!(matches!(
        view.access(writer()),
        Some(Operation::Read {
            before: None,
            sub: None
        })
    ));
    assert!(
        matches!(view.update(page("latest")), Some(Operation::Follow { cursor, before: None, sub: None }) if cursor == "latest")
    );
    assert!(!view.busy());
    assert!(view.refused);
    assert_eq!(view.draft, "keep this");
    assert_eq!(view.reply.as_deref(), Some("gone"));
    view.update(page("new chat"));
    assert_eq!(view.page.unwrap().cursor, "new chat");
}

#[test]
fn lost_follow_anchor_falls_back_once() {
    let mut view = View::default();
    view.access(writer());
    view.update(page("latest"));
    view.read(Some("anchor".into()));
    assert!(matches!(
        view.update(page("older")),
        Some(Operation::Status {})
    ));
    assert!(matches!(
        view.access(writer()),
        Some(Operation::Follow {
            before: Some(_),
            ..
        })
    ));
    assert!(matches!(
        view.update(Event::Refused),
        Some(Operation::Read { before: None, .. })
    ));
    assert!(view.update(Event::Refused).is_none());
    assert!(!view.busy());
}

#[test]
fn latest_follow_in_flight_cannot_complete_earlier_navigation() {
    let mut view = View {
        status: Some(writer()),
        draft: "post once".into(),
        ..View::default()
    };
    assert!(matches!(
        view.update(page("latest")),
        Some(Operation::Follow { .. })
    ));
    view.read(Some("A".into()));
    let response = view.update(page("latest after retraction"));
    assert!(view.post([1; 16]).is_none());
    assert!(matches!(response, Some(Operation::Status {})));
    assert_eq!(view.page.as_ref().unwrap().cursor, "latest");
    assert!(view.update(Event::Refused).is_none());
    assert!(view.post([1; 16]).is_none());
    assert!(matches!(
        view.access(writer()),
        Some(Operation::Read { before: None, .. })
    ));
    assert!(view.busy());
    view.update(page("recovered"));
    assert!(
        matches!(view.post([1; 16]), Some(Operation::Send { text, .. }) if text == "post once")
    );
    assert!(matches!(
        view.update(Event::Sent),
        Some(Operation::Read { .. })
    ));
    assert!(view.draft.is_empty());
}

#[test]
fn navigation_follows_only_the_requested_page() {
    let mut view = View::default();
    view.access(writer());
    view.update(page("latest"));
    view.read(Some("A".into()));
    assert!(matches!(
        view.update(page("changed latest")),
        Some(Operation::Status {})
    ));
    assert!(view.update(page("older")).is_none());
    assert!(view.busy());
    assert!(
        matches!(view.access(writer()), Some(Operation::Follow { cursor, before: Some(anchor), .. }) if cursor == "older" && anchor == "A")
    );
    assert!(!view.busy());

    view.read(None);
    assert!(matches!(
        view.update(Event::Refused),
        Some(Operation::Status {})
    ));
    assert!(view.update(page("back")).is_none());
    assert!(
        matches!(view.access(writer()), Some(Operation::Follow { cursor, before: None, .. }) if cursor == "back")
    );
    assert!(!view.refused);
}

#[test]
fn changed_access_discards_unconfirmed_navigation() {
    let mut view = View::default();
    view.access(writer());
    view.update(page("latest"));
    view.draft.push_str("pending");
    view.read(Some("A".into()));
    assert!(matches!(
        view.update(page("changed latest")),
        Some(Operation::Status {})
    ));
    let reader = Status {
        writer: false,
        ..writer()
    };
    assert!(matches!(
        view.access(reader.clone()),
        Some(Operation::Status {})
    ));
    assert!(view.page.is_none());
    assert!(view.draft.is_empty());
    // The queued read can finish before its old confirmation.
    assert!(view.update(page("older")).is_none());
    assert!(view.page.is_none());
    // The old confirmation and the new Status can both arrive.
    assert!(matches!(
        view.access(reader.clone()),
        Some(Operation::Read { before: None, .. })
    ));
    assert!(view.access(reader.clone()).is_none());
    assert!(view.busy());
    assert!(matches!(
        view.update(page("fresh")),
        Some(Operation::Status {})
    ));
    assert!(
        matches!(view.access(reader), Some(Operation::Follow { cursor, before: None, .. }) if cursor == "fresh")
    );
}

#[test]
fn refused_follow_and_send_keep_the_editor_locked_until_refresh() {
    let mut view = View::default();
    view.access(writer());
    view.update(page("latest"));
    view.draft.push_str("keep");
    view.post([3; 16]).unwrap();
    assert!(matches!(
        view.update(Event::Refused),
        Some(Operation::Status {})
    ));
    assert!(view.update(Event::Refused).is_none());
    assert!(view.post([4; 16]).is_none());
    assert!(matches!(
        view.access(writer()),
        Some(Operation::Read { before: None, .. })
    ));
    assert!(view.busy());
    view.update(page("refreshed"));
    assert!(!view.busy());
    assert_eq!(view.draft, "keep");
}

#[test]
fn archive_before_older_page_cannot_present_it_as_latest() {
    let mut view = View::default();
    view.access(writer());
    view.update(page("latest"));
    view.read(Some("A".into()));
    let archive = Status {
        archived: true,
        writer: false,
        ..writer()
    };
    let request = view.access(archive.clone());
    let stale = view.update(page("older"));
    assert!(view.busy());
    assert!(view.page.is_none());
    assert!(stale.is_none());
    assert!(matches!(request, Some(Operation::Status {})));
    assert!(matches!(
        view.access(archive.clone()),
        Some(Operation::Read {
            before: None,
            sub: None
        })
    ));
    assert!(matches!(
        view.update(page("fresh")),
        Some(Operation::Status {})
    ));
    assert!(view.busy());
    assert!(
        matches!(view.access(archive), Some(Operation::Follow { cursor, before: None, sub: None }) if cursor == "fresh")
    );
    assert!(!view.busy());
}

#[test]
fn follow_surviving_access_check_cannot_replace_latest() {
    let mut view = View::default();
    view.access(writer());
    view.update(page("latest"));
    view.read(Some("A".into()));
    view.update(page("older"));
    assert!(matches!(
        view.access(writer()),
        Some(Operation::Follow {
            before: Some(_),
            ..
        })
    ));
    let archive = Status {
        archived: true,
        writer: false,
        ..writer()
    };
    view.access(archive.clone());
    view.access(archive.clone());
    // The daemon kept Follow(A) until receiving the replacement Read.
    assert!(matches!(
        view.update(page("changed older")),
        Some(Operation::Status {})
    ));
    assert!(view.page.is_none());
    assert!(view.busy());
    assert!(view.update(page("latest in archive")).is_none());
    assert!(
        matches!(view.access(archive), Some(Operation::Follow { cursor, before: None, .. }) if cursor == "latest in archive")
    );
}
