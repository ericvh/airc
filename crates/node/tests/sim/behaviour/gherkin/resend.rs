use super::*;
use airc_node::AttachmentUpload;

#[when(regex = r"^(\w+) sets the cutover boundary(?: known to (.+))?$")]
fn draft(s: &mut Scenario, creator: String, members: String) {
    let c = s.channel();
    let (peer, owner) = &c.participants[&creator];
    let drafted = migration::DraftedCutover::new(&mut c.world, peer, owner, &c.id);
    for member in names(&members).into_iter().filter(|name| !name.is_empty()) {
        drafted.pin_on(&mut c.world, &c.participants[member].0);
    }
    assert!(s.draft.replace((creator, drafted)).is_none());
}

#[when(regex = r"^(\w+) applies the cutover on all replicas$")]
fn apply(s: &mut Scenario, creator: String) {
    let (author, drafted) = s.draft.take().expect("set the cutover boundary first");
    assert_eq!(author, creator);
    let c = s.channel();
    let peers: Vec<_> = c.world.nodes.keys().cloned().collect();
    let peers: Vec<_> = peers.iter().collect();
    let successor = drafted.apply(&mut c.world, &key(&creator).0, &peers);
    assert!(s.channels.insert("successor".into(), successor).is_none());
}

#[when(regex = r#"^(\w+) sends "([^"]+)" with the file "([^"]+)" that contains "([^"]+)"$"#)]
fn attach(s: &mut Scenario, actor: String, message: String, name: String, contents: String) {
    let c = s.channel();
    let (peer, key) = &c.participants[&actor];
    let now = c.world.now_ms;
    let idem = c.world.fresh();
    let id = c
        .world
        .node(peer)
        .attach(
            key,
            &c.id,
            AttachmentUpload {
                sub: None,
                reply_to: None,
                content: Content::text(&message),
                bytes: contents.as_bytes(),
                media_type: "text/plain".into(),
                name: Some(name),
                idem,
            },
            now,
        )
        .unwrap();
    assert!(c.messages.insert(message, id).is_none());
}

#[then(regex = r#"^only "([^"]+)" is pending for (\w+) to resend$"#)]
fn pending(s: &mut Scenario, message: String, actor: String) {
    let c = s.channel();
    let (peer, key) = &c.participants[&actor];
    let pending = c.world.node(peer).pending_resends(key, &c.id).unwrap();
    assert_eq!(
        pending.iter().map(|item| &item.id).collect::<Vec<_>>(),
        [&c.messages[&message]]
    );
}

#[when(regex = r#"^(\w+) resends "([^"]+)" and retries the request$"#)]
fn resend(s: &mut Scenario, actor: String, message: String) {
    let successor = s.channels["successor"].clone();
    let c = s.channel();
    let (peer, key) = &c.participants[&actor];
    let original = &c.messages[&message];
    let now = c.world.now_ms;
    let node = c.world.node(peer);
    let result = node.resend(key, &c.id, original, now).unwrap();
    assert_eq!(
        node.resend(key, &c.id, original, now).unwrap(),
        result,
        "{actor} retries the resend of {message:?}"
    );
    assert_eq!(result.0, successor, "successor for {message:?}");
    assert_ne!(&result.1, original, "new ID for {message:?}");
    assert!(s.resent.insert(message, result.1).is_none());
}

#[then(regex = r#"^(\w+) reads one copy of the resent "([^"]+)" in the successor$"#)]
fn reads_resent(s: &mut Scenario, reader: String, message: String) {
    let successor = s.channels["successor"].clone();
    let id = s.resent[&message].clone();
    let c = s.channel();
    let (peer, key) = &c.participants[&reader];
    let entries = super::recovery::chat_entries(c.world.node(peer), key, &successor);
    let messages: Vec<_> = entries
        .into_iter()
        .filter_map(|(id, text)| (text == message).then_some(id))
        .collect();
    assert_eq!(messages, [id], "{reader} reading the resent {message:?}");
}

#[then(regex = r#"^(\w+) opens "([^"]+)" from the resent "([^"]+)" and reads "([^"]+)"$"#)]
fn opens(s: &mut Scenario, reader: String, name: String, message: String, contents: String) {
    let successor = s.channels["successor"].clone();
    let id = s.resent[&message].clone();
    let c = s.channel();
    let (peer, key) = &c.participants[&reader];
    let entry = item(&mut c.world, peer, key, &successor, &id).expect("missing resend");
    let [reference] = entry.body.content().unwrap().attachments.as_slice() else {
        panic!("expected one attachment on {message:?}");
    };
    assert_eq!(reference.name.as_deref(), Some(name.as_str()));
    let file = c
        .world
        .node(peer)
        .attachment(key, &successor, &id, &reference.hash)
        .unwrap();
    assert_eq!(file.bytes, contents.as_bytes());
}
