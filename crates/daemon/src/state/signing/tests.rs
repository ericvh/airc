use super::*;
use crate::state::{Journal, create_state_dir};
use airc_proto::Content;
use airc_runtime::fixtures::{retry_key, seeded_node};

fn state(name: &str) -> (tempfile::TempDir, Paths) {
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::at(dir.path().join(name));
    create_state_dir(&paths.dir).unwrap();
    // The marker records which file the journal is.
    drop(Journal::open(&paths).unwrap());
    (dir, paths)
}

/// A node whose identity wrote a channel's genesis and `messages` more.
fn node_with(messages: u64) -> (Node, PublicKey, ChannelId) {
    let (mut node, me) = seeded_node(b"signing marker");
    let channel = node
        .create_channel(&me, "marked", &[], retry_key(1), 1)
        .unwrap();
    for n in 0..messages {
        node.send(
            &me,
            &channel,
            Content::text("entry"),
            None,
            retry_key(2 + n),
            2,
        )
        .unwrap();
    }
    (node, me, channel)
}

fn send(node: &mut Node, me: &PublicKey, channel: &ChannelId, n: u64) -> airc_node::Result<()> {
    node.send(
        me,
        channel,
        Content::text("after"),
        None,
        retry_key(100 + n),
        3,
    )
    .map(drop)
}

#[test]
fn a_first_start_and_a_current_journal_place_no_hold() {
    let (_dir, paths) = state("first");
    let (mut node, me, channel) = node_with(2);
    check(&paths, &mut node, Scope::Full, 10)
        .unwrap()
        .write(&paths)
        .unwrap();
    assert!(node.signing_hold().is_none());
    let (_, heads) = read(&paths).unwrap().unwrap();
    assert_eq!(heads.get(&(me.clone(), channel.clone())), Some(&2));

    // The next start finds the same journal and the same positions.
    let (mut again, _, _) = node_with(2);
    check(&paths, &mut again, Scope::Full, 11)
        .unwrap()
        .write(&paths)
        .unwrap();
    assert!(again.signing_hold().is_none());
    assert!(
        again
            .take_stored()
            .iter()
            .all(|record| !matches!(record, airc_node::Stored::SigningHold(_)))
    );
    send(&mut again, &me, &channel, 0).unwrap();
}

#[test]
fn an_older_journal_holds_signing_until_released() {
    let (_dir, paths) = state("older");
    let (mut node, me, channel) = node_with(3);
    check(&paths, &mut node, Scope::Full, 10)
        .unwrap()
        .write(&paths)
        .unwrap();

    // The journal is restored to a copy with one entry fewer.
    let (mut restored, _, _) = node_with(2);
    check(&paths, &mut restored, Scope::Full, 11)
        .unwrap()
        .write(&paths)
        .unwrap();
    let hold = restored.signing_hold().unwrap();
    assert_eq!(hold.reason, HoldReason::OlderJournal);
    assert_eq!(hold.floors.get(&(me.clone(), channel.clone())), Some(&3));
    assert_eq!(
        send(&mut restored, &me, &channel, 0),
        Err(airc_node::Error::SigningHeld)
    );
    assert!(
        restored
            .take_stored()
            .iter()
            .any(|record| matches!(record, airc_node::Stored::SigningHold(Some(_))))
    );
    // The marker keeps the higher position.
    let (_, heads) = read(&paths).unwrap().unwrap();
    assert_eq!(heads.get(&(me.clone(), channel.clone())), Some(&3));

    assert_eq!(
        restored.release_signing(Some(&channel)),
        [(me.clone(), channel.clone())]
    );
    assert!(restored.signing_hold().is_some());
    send(&mut restored, &me, &channel, 1).unwrap();
    restored.release_signing(None);
    assert!(restored.signing_hold().is_none());
}

#[cfg(unix)]
#[test]
fn another_journal_file_holds_signing() {
    let (_dir, paths) = state("moved");
    let (mut node, me, channel) = node_with(1);
    check(&paths, &mut node, Scope::Full, 10)
        .unwrap()
        .write(&paths)
        .unwrap();

    // The state directory is copied: the journal is a new file.
    let copy = paths.dir.join("journal.copy");
    fs::copy(paths.journal(), &copy).unwrap();
    fs::rename(&copy, paths.journal()).unwrap();
    let (mut restored, _, _) = node_with(1);
    check(&paths, &mut restored, Scope::Location, 11)
        .unwrap()
        .write(&paths)
        .unwrap();
    assert_eq!(restored.signing_hold().unwrap().reason, HoldReason::Moved);
    assert_eq!(
        send(&mut restored, &me, &channel, 0),
        Err(airc_node::Error::SigningHeld)
    );
    // The marker now names the new file: the next start places no new hold.
    let (mut next, _, _) = node_with(1);
    check(&paths, &mut next, Scope::Full, 12)
        .unwrap()
        .write(&paths)
        .unwrap();
    assert!(next.signing_hold().is_none());
}

#[test]
fn recorded_positions_follow_the_node_and_drop_untracked_channels() {
    let (_dir, paths) = state("record");
    let (mut node, me, channel) = node_with(1);
    check(&paths, &mut node, Scope::Full, 10)
        .unwrap()
        .write(&paths)
        .unwrap();
    let mut last = None;
    record(&paths, &node, &mut last).unwrap();
    send(&mut node, &me, &channel, 0).unwrap();
    record(&paths, &node, &mut last).unwrap();
    let (_, heads) = read(&paths).unwrap().unwrap();
    assert_eq!(heads.get(&(me.clone(), channel.clone())), Some(&2));

    let mut fresh = None;
    let (blank, _) = seeded_node(b"another identity");
    record(&paths, &blank, &mut fresh).unwrap();
    assert!(read(&paths).unwrap().unwrap().1.is_empty());
}

#[test]
fn a_newer_marker_is_refused() {
    let (_dir, paths) = state("newer");
    fs::write(
        paths.signing(),
        br#"{"version":2,"journal":null,"heads":[]}"#,
    )
    .unwrap();
    let (mut node, _, _) = node_with(0);
    assert!(matches!(
        check(&paths, &mut node, Scope::Full, 1),
        Err(Error::NewerVersion { .. })
    ));
}

#[test]
fn a_device_number_alone_changing_places_no_hold() {
    let (_dir, paths) = state("remount");
    let (mut node, _, _) = node_with(1);
    check(&paths, &mut node, Scope::Full, 10)
        .unwrap()
        .write(&paths)
        .unwrap();
    // A volume mounted again can report another device number.
    let mut marker: serde_json::Value =
        serde_json::from_slice(&fs::read(paths.signing()).unwrap()).unwrap();
    if marker["journal"].is_null() {
        return;
    }
    marker["journal"]["device"] = serde_json::json!(12345);
    fs::write(paths.signing(), serde_json::to_vec(&marker).unwrap()).unwrap();
    let (mut again, _, _) = node_with(1);
    check(&paths, &mut again, Scope::Full, 11)
        .unwrap()
        .write(&paths)
        .unwrap();
    assert!(again.signing_hold().is_none());
}

#[test]
fn a_release_over_an_older_journal_places_no_hold_on_the_next_start() {
    let (_dir, paths) = state("release-restart");
    let (mut node, _, _) = node_with(3);
    check(&paths, &mut node, Scope::Full, 10)
        .unwrap()
        .write(&paths)
        .unwrap();
    let (mut restored, _, _) = node_with(1);
    let marker = check(&paths, &mut restored, Scope::Full, 11).unwrap();
    // The caller journals the hold record before it writes the marker.
    assert!(
        restored
            .take_stored()
            .iter()
            .any(|record| matches!(record, airc_node::Stored::SigningHold(Some(_))))
    );
    marker.write(&paths).unwrap();
    let released = restored.release_signing(None);
    lower(&paths, &restored, &released).unwrap();

    let (mut next, _, _) = node_with(1);
    check(&paths, &mut next, Scope::Full, 12)
        .unwrap()
        .write(&paths)
        .unwrap();
    assert!(next.signing_hold().is_none());
}
