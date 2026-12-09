use super::*;

#[then(
    regex = r"^the addressed read for (\w+) returns (no messages|only|these messages in order:)(?: (.+))?$"
)]
fn addressed(
    s: &mut Scenario,
    reader: String,
    mode: String,
    inline: String,
    #[step] step: &cucumber::gherkin::Step,
) {
    let messages = if mode == "no messages" {
        assert!(
            step.table.is_none() && inline.is_empty(),
            "leave the expected addressed read empty"
        );
        Vec::new()
    } else {
        expected_messages(step, &inline)
    };
    let c = s.channel();
    let expected: Vec<_> = messages
        .into_iter()
        .map(|text| c.messages[text].clone())
        .collect();
    assert_eq!(
        c.addressed(&reader),
        expected,
        "addressed messages for {reader}"
    );
}

#[then(regex = r#"^"([^"]+)" does not address (\w+)$"#)]
fn does_not_address(s: &mut Scenario, message: String, reader: String) {
    let c = s.channel();
    let id = c.messages[&message].clone();
    assert!(
        !c.addressed(&reader).contains(&id),
        "{message} addressed {reader}"
    );
}

#[when(
    regex = r#"^(\w+) (starts watching|stops watching|restores the default watch for) the thread at "([^"]+)"$"#
)]
fn watch(s: &mut Scenario, reader: String, action: String, message: String) {
    let c = s.channel();
    let (peer, key) = &c.participants[&reader];
    let choice = match action.as_str() {
        "starts watching" => Some(true),
        "stops watching" => Some(false),
        _ => None,
    };
    let node = c.world.node(peer);
    let message = &c.messages[&message];
    let response = node
        .watch_thread(key, &c.id, message, choice)
        .unwrap()
        .unwrap();
    let watch = node.thread_watch(key, &c.id, message).unwrap().unwrap();
    assert_eq!(response, watch);
}

#[then(
    regex = r#"^the watch for (\w+) at "([^"]+)" has root "([^"]+)" and uses (an explicit watch|the default watch)$"#
)]
fn watch_state(s: &mut Scenario, reader: String, message: String, root: String, mode: String) {
    let c = s.channel();
    let (peer, key) = &c.participants[&reader];
    let watch = c
        .world
        .node(peer)
        .thread_watch(key, &c.id, &c.messages[&message])
        .unwrap()
        .unwrap();
    assert_eq!(watch.root, c.messages[&root]);
    assert!(watch.watched);
    assert_eq!(watch.choice, (mode == "an explicit watch").then_some(true));
}

#[then(regex = r#"^(\w+) has only the choice to stop watching "([^"]+)"$"#)]
fn stopped(s: &mut Scenario, reader: String, root: String) {
    let c = s.channel();
    let (peer, key) = &c.participants[&reader];
    assert_eq!(
        c.world.node(peer).thread_choices(key, &c.id),
        [(c.messages[&root].clone(), false)].into_iter().collect()
    );
}

#[then(regex = r"^(\w+) has no explicit watch choices$")]
fn no_choices(s: &mut Scenario, reader: String) {
    let c = s.channel();
    let (peer, key) = &c.participants[&reader];
    assert!(c.world.node(peer).thread_choices(key, &c.id).is_empty());
}

#[then(regex = r#"^(\w+) does not read "([^"]+)"$"#)]
fn missing_message(s: &mut Scenario, reader: String, message: String) {
    let c = s.channel();
    let (peer, key) = &c.participants[&reader];
    assert!(item(&mut c.world, peer, key, &c.id, &c.messages[&message]).is_none());
}

#[then(regex = r#"^(\w+) sees a placeholder for "([^"]+)"$"#)]
fn placeholder(s: &mut Scenario, reader: String, message: String) {
    let c = s.channel();
    let (peer, key) = &c.participants[&reader];
    let entry =
        item(&mut c.world, peer, key, &c.id, &c.messages[&message]).expect("placeholder missing");
    assert!(
        entry.body.content().is_none(),
        "placeholder for {message} has content"
    );
}

#[then(regex = r#"^the thread for (\w+) at "([^"]+)" keeps its root and one reply$"#)]
fn thread_root(s: &mut Scenario, reader: String, root: String) {
    let c = s.channel();
    let (peer, key) = &c.participants[&reader];
    let id = &c.messages[&root];
    let thread = c
        .world
        .node(peer)
        .thread(key, &c.id, id, None, None, 10)
        .unwrap()
        .unwrap();
    assert_eq!(&thread.root.id, id);
    assert_eq!(thread.replies.len(), 1);
}
