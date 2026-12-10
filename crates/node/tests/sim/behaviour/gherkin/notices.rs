use super::*;

#[then(regex = r#"^(\w+) receives a moderation notice from (\w+) for "([^"]+)"$"#)]
fn read_notice(s: &mut Scenario, reader: String, moderator: String, message: String) {
    let c = s.channel();
    let (peer, recipient) = &c.participants[&reader];
    let (_, moderator) = &c.participants[&moderator];
    let direct = ChannelId::direct(moderator, recipient, &c.world.registry).unwrap();
    let target = &c.messages[&message];
    let entries = c
        .world
        .node(peer)
        .read(recipient, &direct, 0, usize::MAX)
        .unwrap();
    assert!(
        entries.iter().any(|entry| {
            entry.envelope.author == *moderator
                && matches!(&entry.body, Body::ModerationNotice { channel, target: original, .. }
                if *channel == c.id && original == target)
        }),
        "{reader} has no notice for {message:?}"
    );
}

#[then(regex = r#"^the node for (\w+) keeps a pending notice for (\w+) about "([^"]+)"$"#)]
fn pending_notice(s: &mut Scenario, actor: String, recipient: String, message: String) {
    let c = s.channel();
    let (peer, key) = &c.participants[&actor];
    let (_, recipient) = &c.participants[&recipient];
    let target = &c.messages[&message];
    let notices = c.world.node(peer).pending_notices();
    assert_eq!(notices.len(), 1);
    let notice = &notices[0];
    assert_eq!(
        (
            &notice.moderator,
            &notice.recipient,
            &notice.channel,
            &notice.target
        ),
        (key, recipient, &c.id, target)
    );
}

#[when(regex = r"^(\w+) processes pending notices$")]
fn process_notices(s: &mut Scenario, actor: String) {
    let c = s.channel();
    let (peer, _) = &c.participants[&actor];
    let now = c.world.now_ms;
    c.world.node(peer).tick(now);
}

#[given(
    regex = r#"^(\w+) reads "([^"]+)" and records the stream position(?: in sub-channel "([^"]+)")?$"#
)]
fn remember_position(s: &mut Scenario, reader: String, message: String, sub: String) {
    let sub = (!sub.is_empty()).then(|| s.subchannels[&sub].clone());
    let c = s.channel();
    let (peer, key) = &c.participants[&reader];
    let node = c.world.node(peer);
    let entries = node
        .read_in(key, &c.id, sub.as_ref(), 0, usize::MAX)
        .unwrap();
    assert!(
        entries.iter().any(|entry| {
            entry.id == c.messages[&message] && matches!(&entry.body, Body::Chat { .. })
        }),
        "{reader} has not read {message:?}"
    );
    s.revision_cursor = Some(node.stream_len(key, &c.id, sub.as_ref()).unwrap());
}

#[then(
    regex = r#"^(\w+) reads a (hidden|shown) retraction update for "([^"]+)"(?: in sub-channel "([^"]+)")?$"#
)]
fn revised(s: &mut Scenario, reader: String, visibility: String, message: String, sub: String) {
    let after = s.revision_cursor.expect("record the stream position first");
    let sub = (!sub.is_empty()).then(|| s.subchannels[&sub].clone());
    let c = s.channel();
    let (peer, key) = &c.participants[&reader];
    let node = c.world.node(peer);
    let through = node.stream_len(key, &c.id, sub.as_ref()).unwrap();
    let updates = node
        .revised_in(key, &c.id, sub.as_ref(), after, through)
        .unwrap();
    assert_eq!(updates.len(), 1);
    let entry = &updates[0];
    assert_eq!(entry.id, c.messages[&message]);
    assert!(entry.body.content().is_none());
    let expected = if visibility == "hidden" {
        Visibility::Hidden
    } else {
        Visibility::Shown
    };
    assert_eq!(
        entry.revision.retraction.as_ref().unwrap().visibility,
        expected
    );
}
