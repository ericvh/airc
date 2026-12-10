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

#[then(regex = r#"^the replica for (\w+) does not hold "([^"]+)"$"#)]
fn not_held(s: &mut Scenario, actor: String, message: String) {
    let c = s.channel();
    let (peer, _) = &c.participants[&actor];
    assert!(
        c.world
            .node(peer)
            .export(&c.id, &c.messages[&message])
            .is_none()
    );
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
