use super::*;

#[given(regex = r#"^"([^"]+)" is the root of thread (\d+)$"#)]
fn define_thread(s: &mut Scenario, message: String, thread: u64) {
    assert!(
        s.channel().messages.contains_key(&message),
        "send the root message {message:?} first"
    );
    assert!(
        s.thread_roots.insert(thread, message).is_none(),
        "thread {thread} already has a root"
    );
}

#[then(
    regex = r#"^the addressed read for (\w+) returns (no messages|these messages(?: in order)?:|"[^"]+"(?:, "[^"]+")*(?: in order)?)$"#
)]
fn addressed(
    s: &mut Scenario,
    reader: String,
    expectation: String,
    #[step] step: &cucumber::gherkin::Step,
) {
    let (messages, ordered) = match expectation.as_str() {
        "no messages" => {
            assert!(
                step.table.is_none(),
                "leave the expected addressed read empty"
            );
            (Vec::new(), false)
        }
        "these messages:" => (expected_messages(step, ""), false),
        "these messages in order:" => (expected_messages(step, ""), true),
        inline => match inline.strip_suffix(" in order") {
            Some(list) => (expected_messages(step, list), true),
            None => (expected_messages(step, inline), false),
        },
    };
    let c = s.channel();
    let mut expected: Vec<_> = messages
        .into_iter()
        .map(|text| c.messages[text].clone())
        .collect();
    let mut actual = c.addressed(&reader);
    if !ordered {
        actual.sort_unstable();
        expected.sort_unstable();
    }
    assert_eq!(actual, expected, "addressed messages for {reader}");
}

#[when(
    regex = r#"^(\w+) (starts watching|stops watching|restores the default watch for) (?:the thread at "([^"]+)"|thread (\d+))$"#
)]
fn watch(s: &mut Scenario, reader: String, action: String, message: String, thread: String) {
    let message = s.thread_root_label(message, &thread);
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

#[then(regex = r#"^(\w+) (does not read|sees a placeholder for) "([^"]+)"$"#)]
fn retracted_message(s: &mut Scenario, reader: String, visibility: String, message: String) {
    let c = s.channel();
    let (peer, key) = &c.participants[&reader];
    let entry = item(&mut c.world, peer, key, &c.id, &c.messages[&message]);
    if visibility == "does not read" {
        assert!(
            entry.is_none(),
            "{reader} reads a hidden message {message:?}"
        );
    } else {
        let placeholder =
            entry.unwrap_or_else(|| panic!("{reader}: missing placeholder for {message:?}"));
        assert!(
            placeholder.body.content().is_none(),
            "{reader}: placeholder for {message:?} has content"
        );
    }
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
