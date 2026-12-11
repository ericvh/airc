use super::*;

#[given(regex = r"^(\w+) keeps history from (\d+) seconds after setup$")]
fn cutoff(s: &mut Scenario, actor: String, seconds: u64) {
    let c = s.channel();
    let (peer, _) = &c.participants[&actor];
    let retry = c.world.fresh();
    let since = NOW + seconds * 1_000;
    let retention = c
        .world
        .node(peer)
        .set_retention(&c.id, Some(since), retry)
        .unwrap();
    assert_eq!(retention.since_ms, Some(since));
}

#[when(regex = r#"^(\w+) requests "([^"]+)" from (\w+)$"#)]
fn fetch(s: &mut Scenario, actor: String, message: String, source: String) {
    let c = s.channel();
    let (peer, _) = &c.participants[&actor];
    let (source, _) = &c.participants[&source];
    let now = c.world.now_ms;
    c.world
        .node(peer)
        .fetch_history(source, &c.id, &c.messages[&message], now)
        .unwrap();
}

#[then(regex = r#"^(\w+) reads "([^"]+)" from the history request$"#)]
fn fetched(s: &mut Scenario, reader: String, message: String) {
    let c = s.channel();
    let (peer, key) = &c.participants[&reader];
    let id = &c.messages[&message];
    let now = c.world.now_ms;
    let returned = c
        .world
        .node(peer)
        .history_entry(key, &c.id, id, now)
        .unwrap()
        .expect("history entry");
    assert_eq!(&returned.id, id);
    assert!(matches!(returned.body, Body::Chat { content, .. } if content.text == message));
}

#[then(regex = r#"^the replica for (\w+) retains "([^"]+)" without its body$"#)]
fn structural_entry(s: &mut Scenario, actor: String, message: String) {
    let c = s.channel();
    let peer = &c.participants[&actor].0;
    let id = &c.messages[&message];
    let registry = c.world.registry.clone();
    let node = c.world.node(peer);
    assert!(node.export(&c.id, id).is_none_or(|signed| {
        !Envelope::open(&signed, &registry)
            .unwrap()
            .envelope
            .has_body()
    }));
    assert!(node.valid_ids(&c.id).unwrap().contains(id));
}
