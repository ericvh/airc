use super::*;

#[when(regex = r"^(\w+) tries to open a direct channel with (\w+)$")]
fn open_direct(s: &mut Scenario, actor: String, recipient: String) {
    let c = s.channel();
    let (peer, key) = &c.participants[&actor];
    let (_, recipient) = &c.participants[&recipient];
    s.direct_open = Some(c.world.node(peer).direct(key, recipient));
}

#[then("the node cannot confirm the recipient's key")]
fn unconfirmed(s: &mut Scenario) {
    assert_eq!(s.direct_open.take(), Some(Err(Error::UnconfirmedKey)));
}

#[then("the node opens the direct channel")]
fn direct_opened(s: &mut Scenario) {
    assert!(s.direct.is_none());
    s.direct = Some(s.direct_open.take().unwrap().unwrap());
}

#[when(regex = r#"^(\w+) sends "(.*?)" directly to (\w+)$"#)]
fn send_direct(s: &mut Scenario, author: String, text: String, recipient: String) {
    let c = s.channel();
    let (peer, key) = &c.participants[&author];
    let (_, recipient) = &c.participants[&recipient];
    let kem = c.world.kems[recipient].clone();
    let now = c.world.now_ms;
    let idem = c.world.fresh();
    let (channel, id) = c
        .world
        .node(peer)
        .dm(key, recipient, Some(&kem), Content::text(&text), idem, now)
        .unwrap();
    assert!(c.messages.insert(text, id).is_none());
    if let Some(opened) = &s.direct {
        assert_eq!(&channel, opened, "direct channel changed");
    }
    s.direct = Some(channel);
}

#[then(regex = r"^(\w+) reads these direct messages:$")]
fn read_direct(s: &mut Scenario, reader: String, #[step] step: &cucumber::gherkin::Step) {
    let channel = s.direct.clone().expect("send a direct message first");
    s.channel()
        .check_history(&reader, &channel, &expected_messages(step, ""), true);
}

#[then(regex = r"^the replica for (\w+) has no copy of the direct channel$")]
fn no_direct_copy(s: &mut Scenario, actor: String) {
    let channel = s.direct.clone().unwrap();
    let c = s.channel();
    let (peer, _) = &c.participants[&actor];
    assert!(!c.world.node(peer).channels().any(|id| *id == channel));
}

#[when(regex = r"^(\w+) goes offline$")]
fn offline(s: &mut Scenario, actor: String) {
    let c = s.channel();
    let node = c
        .world
        .nodes
        .remove(&c.participants[&actor].0)
        .expect("actor already offline");
    assert!(s.offline.insert(actor, node).is_none());
}

#[when(regex = r"^(\w+) comes online$")]
fn online(s: &mut Scenario, actor: String) {
    let node = s.offline.remove(&actor).expect("actor already online");
    let c = s.channel();
    assert!(
        c.world
            .nodes
            .insert(c.participants[&actor].0.clone(), node)
            .is_none()
    );
}

#[when(regex = r"^(\w+) restarts from the journal$")]
fn restart(s: &mut Scenario, actor: String) {
    let c = s.channel();
    let (peer, identity) = &c.participants[&actor];
    let journal = c.world.node(peer).take_stored();
    let keys = Identity::named(&c.world.registry, c.world.suite, &actor);
    let mut node = common::node(c.world.registry.clone(), &peer.0, actor.as_bytes());
    assert_eq!(
        node.add_identity(keys.secret, keys.kem, &[], c.world.now_ms)
            .unwrap(),
        *identity
    );
    for entry in journal {
        node.restore(entry).unwrap();
    }
    node.restored();
    c.world.nodes.insert(peer.clone(), node);
}

#[given(regex = r#"^(\w+) creates a private channel "([^"]+)"$"#)]
fn private_channel(s: &mut Scenario, actor: String, name: String) {
    let c = s.channel();
    let (peer, key) = &c.participants[&actor];
    let now = c.world.now_ms;
    let retry = c.world.fresh();
    let id = c
        .world
        .node(peer)
        .create_channel(key, &name, &[], retry, now)
        .unwrap();
    assert!(s.channels.insert(name, id).is_none());
}

#[given(regex = r#"^(\w+) sends "([^"]+)" in channel "([^"]+)"$"#)]
#[when(regex = r#"^(\w+) sends "([^"]+)" in channel "([^"]+)"$"#)]
fn send_in_channel(s: &mut Scenario, actor: String, text: String, channel: String) {
    let channel = s.channels[&channel].clone();
    let c = s.channel();
    let (peer, key) = &c.participants[&actor];
    let id = c.world.say(peer, key, &channel, &text);
    assert!(c.messages.insert(text, id).is_none());
}

#[when(
    regex = r#"^(\w+) forwards "([^"]+)"(?: from channel "([^"]+)")? with the comment "([^"]+)"$"#
)]
fn forward(s: &mut Scenario, actor: String, text: String, source: String, comment: String) {
    let source = (!source.is_empty()).then(|| s.channels[&source].clone());
    let c = s.channel();
    let (peer, key) = &c.participants[&actor];
    let now = c.world.now_ms;
    let retry = c.world.fresh();
    let id = c
        .world
        .node(peer)
        .forward(
            key,
            &c.id,
            None,
            ForwardMessage {
                source: source.as_ref().unwrap_or(&c.id),
                message: c.messages[&text].clone(),
                comment: Content::text(&comment),
            },
            retry,
            now,
        )
        .unwrap();
    assert!(c.messages.insert(comment, id).is_none());
}

#[then(regex = r#"^(\w+) reads the forward "([^"]+)" for "([^"]+)" from channel "([^"]+)"$"#)]
fn read_forward(
    s: &mut Scenario,
    reader: String,
    comment: String,
    original: String,
    channel: String,
) {
    let source = s.channels[&channel].clone();
    let c = s.channel();
    let (peer, key) = &c.participants[&reader];
    let entry =
        item(&mut c.world, peer, key, &c.id, &c.messages[&comment]).expect("missing forward");
    assert_eq!(
        entry.body,
        Body::Forward {
            channel: source,
            message: c.messages[&original].clone(),
            content: Content::text(comment),
        }
    );
}

#[then(regex = r#"^(\w+) cannot open "([^"]+)" in channel "([^"]+)"$"#)]
fn cannot_open_original(s: &mut Scenario, reader: String, text: String, channel: String) {
    let channel = s.channels[&channel].clone();
    let c = s.channel();
    let (peer, key) = &c.participants[&reader];
    assert!(
        c.world
            .node(peer)
            .message_position(key, &channel, &c.messages[&text])
            .is_err()
    );
}
