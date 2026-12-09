use super::*;

#[then(regex = r"^Activity for (\w+) shows (a watch|no watch) for these messages:(?: (.+))?$")]
fn activity_watch(
    s: &mut Scenario,
    reader: String,
    watch: String,
    messages: String,
    #[step] step: &cucumber::gherkin::Step,
) {
    let c = s.channel();
    let (peer, key) = &c.participants[&reader];
    let messages: Vec<_> = expected_messages(step, &messages)
        .into_iter()
        .map(|text| c.messages[text].clone())
        .collect();
    let rows = c
        .world
        .node(peer)
        .activity(key, &c.id, None, &messages)
        .unwrap();
    assert_eq!(rows.len(), messages.len());
    for row in rows {
        assert_eq!(
            row.watched,
            Some(watch == "a watch"),
            "activity for {reader}"
        );
    }
}

#[given(regex = r"^(\w+) records the unread count$")]
fn record_unread(s: &mut Scenario, reader: String) {
    let c = s.channel();
    let (peer, key) = &c.participants[&reader];
    let count = c.world.node(peer).unread(key, &c.id);
    s.unread.insert(reader, count);
}

#[then(regex = r"^the unread count for (\w+) (?:stays the same|increases by (\d+))$")]
fn unread_change(s: &mut Scenario, reader: String, increase: String) {
    let increase = if increase.is_empty() {
        0
    } else {
        increase.parse::<usize>().unwrap()
    };
    let expected = s.unread[&reader] + increase;
    let c = s.channel();
    let (peer, key) = &c.participants[&reader];
    assert_eq!(c.world.node(peer).unread(key, &c.id), expected);
}

#[when(regex = r"^(\w+) marks all entries as read$")]
fn mark_read(s: &mut Scenario, reader: String) {
    let c = s.channel();
    let (peer, key) = &c.participants[&reader];
    let node = c.world.node(peer);
    let position = node
        .read(key, &c.id, 0, usize::MAX)
        .unwrap()
        .last()
        .unwrap()
        .position;
    node.ack(key, &c.id, position);
}

#[then(regex = r"^(\w+) has no unread entries$")]
fn no_unread(s: &mut Scenario, reader: String) {
    let c = s.channel();
    let (peer, key) = &c.participants[&reader];
    assert_eq!(c.world.node(peer).unread(key, &c.id), 0);
}

#[when(regex = r#"^(\w+) (adds|removes) the reaction "([^"]+)" on "([^"]+)"$"#)]
fn react(s: &mut Scenario, actor: String, action: String, emoji: String, message: String) {
    let c = s.channel();
    let (peer, key) = &c.participants[&actor];
    let update = ReactionUpdate {
        target: c.messages[&message].clone(),
        emoji,
        active: action == "adds",
    };
    let retry = c.world.fresh();
    c.world
        .node(peer)
        .react(key, &c.id, update, retry, NOW)
        .unwrap();
}

#[given(regex = r"^Activity for (\w+) has no entries$")]
fn empty_activity(s: &mut Scenario, reader: String) {
    assert!(s.channel().activity(&reader).is_empty());
}

#[then(regex = r"^Activity for (\w+) lists the newest entries first$")]
fn activity_order(s: &mut Scenario, reader: String) {
    assert!(
        s.channel()
            .activity(&reader)
            .windows(2)
            .all(|pair| pair[0].order > pair[1].order)
    );
}

#[then(regex = r#"^Activity for (\w+) shows a (mention|reply) for "([^"]+)"$"#)]
fn activity_entry(s: &mut Scenario, reader: String, kind: String, message: String) {
    let c = s.channel();
    let target = c.messages[&message].clone();
    let kind = if kind == "mention" {
        airc_node::ActivityKind::Mention
    } else {
        airc_node::ActivityKind::Thread
    };
    assert!(
        c.activity(&reader)
            .iter()
            .any(|row| row.target == target && row.kind == kind),
        "Activity for {reader} has no {kind:?} for {message:?}"
    );
}

#[then(regex = r#"^Activity for (\w+) groups (\d+) reactions to "([^"]+)"$"#)]
fn group(s: &mut Scenario, reader: String, count: usize, message: String) {
    let c = s.channel();
    let rows = c.activity(&reader);
    let groups: Vec<_> = rows
        .iter()
        .filter_map(|row| Some((&row.target, row.reaction.as_ref()?.events.len())))
        .collect();
    assert_eq!(groups, [(&c.messages[&message], count)]);
}

#[then(regex = r#"^Activity for (\w+) shows only the reaction from (\w+) on "([^"]+)"$"#)]
fn remaining_reactor(s: &mut Scenario, reader: String, actor: String, message: String) {
    let c = s.channel();
    let rows = c.activity(&reader);
    let group = rows.iter().find(|row| row.reaction.is_some()).unwrap();
    let (peer, key) = &c.participants[&reader];
    let actor = &c.participants[&actor].1;
    assert_eq!(
        (&group.author, group.reaction.as_ref().unwrap().events.len()),
        (actor, 1)
    );
    let summary = c
        .world
        .node(peer)
        .activity(key, &c.id, None, &[c.messages[&message].clone()])
        .unwrap();
    assert_eq!(
        summary[0].reactions[0].reactors,
        std::slice::from_ref(actor)
    );
}

#[when(regex = r#"^(\w+) marks "([^"]+)" as unread$"#)]
fn mark_unread(s: &mut Scenario, reader: String, message: String) {
    let c = s.channel();
    let (peer, key) = &c.participants[&reader];
    let result = c
        .world
        .node(peer)
        .mark_unread(key, &c.id, &c.messages[&message])
        .unwrap();
    s.mark_unread = Some(result);
}

#[when(regex = r#"^(\w+) sends "([^"]+)" in a different channel$"#)]
fn send_elsewhere(s: &mut Scenario, sender: String, text: String) {
    let c = s.channel();
    let (peer, key) = &c.participants[&sender];
    let retry = c.world.fresh();
    let other = c
        .world
        .node(peer)
        .create_channel(key, "other", &[], retry, NOW)
        .unwrap();
    let id = c.world.say(peer, key, &other, &text);
    assert!(c.messages.insert(text, id).is_none());
}

#[then(regex = r#"^the read cursor for (\w+) is just before "([^"]+)"$"#)]
fn read_cursor(s: &mut Scenario, reader: String, next: String) {
    let c = s.channel();
    let (peer, key) = &c.participants[&reader];
    let entry = item(&mut c.world, peer, key, &c.id, &c.messages[&next]).expect("message missing");
    let position = entry.position - 1;
    assert_eq!(c.world.node(peer).cursor(key, &c.id), position);
    if let Some(result) = s.mark_unread.take() {
        assert_eq!(result, Some((None, position)));
    }
}

#[then(regex = r"^(\w+) reads these messages after the cursor in order:(?: (.+))?$")]
fn read_after_cursor(
    s: &mut Scenario,
    reader: String,
    messages: String,
    #[step] step: &cucumber::gherkin::Step,
) {
    let expected = expected_messages(step, &messages);
    let c = s.channel();
    let (peer, key) = &c.participants[&reader];
    let node = c.world.node(peer);
    let after = node.cursor(key, &c.id);
    let held: Vec<_> = node
        .read(key, &c.id, after, usize::MAX)
        .unwrap()
        .into_iter()
        .filter(|entry| c.messages.values().any(|id| id == &entry.id))
        .map(|entry| entry.id)
        .collect();
    let ids: Vec<_> = expected
        .iter()
        .map(|text| c.messages[*text].clone())
        .collect();
    assert_eq!(held, ids, "{reader}: messages after cursor");
}

#[then("the node does not move the read cursor for a message in a different channel")]
fn no_cursor_change(s: &mut Scenario) {
    assert_eq!(s.mark_unread.take(), Some(None));
}
