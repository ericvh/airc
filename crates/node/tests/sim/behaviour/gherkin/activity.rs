use super::*;

fn unread_count(s: &mut Scenario, reader: &str) -> usize {
    let c = s.channel();
    let (peer, key) = &c.participants[reader];
    c.world.node(peer).unread(key, &c.id)
}

#[given(regex = r"^(.+) records? the unread count$")]
#[when(regex = r"^(.+) records? the unread count$")]
fn record_unread(s: &mut Scenario, readers: String) {
    for reader in names(&readers) {
        let count = unread_count(s, reader);
        s.unread.insert(reader.into(), count);
    }
}

#[then(regex = r"^the unread count (?:stays the same|increases by (\d+)) for (.+)$")]
fn unread_change(s: &mut Scenario, increase: String, readers: String) {
    let increase = if increase.is_empty() {
        0
    } else {
        increase.parse::<usize>().unwrap()
    };
    for reader in names(&readers) {
        let expected = s.unread[reader] + increase;
        assert_eq!(unread_count(s, reader), expected, "{reader}: unread count");
    }
}

#[when(regex = r#"^(\w+) publishes a card named "([^"]+)"$"#)]
fn publish_card(s: &mut Scenario, author: String, name: String) {
    let c = s.channel();
    let (peer, key) = &c.participants[&author];
    let now = c.world.now_ms;
    let retry = c.world.fresh();
    let card = airc_proto::Card {
        display_name: name,
        kind: airc_proto::ParticipantKind::Human,
        chain: Vec::new(),
        model: None,
        skills: Vec::new(),
        about: String::new(),
        avatar: None,
    };
    c.world
        .node(peer)
        .author(key, &c.id, Body::Card(card), Some(retry), now)
        .unwrap();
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
    assert_eq!(unread_count(s, &reader), 0, "{reader}: unread count");
}

#[when(regex = r#"^(.+) (adds?|removes?) the reaction "([^"]+)" (?:to|from) "([^"]+)"$"#)]
fn react(s: &mut Scenario, actors: String, action: String, emoji: String, message: String) {
    let c = s.channel();
    let now = c.world.now_ms;
    for actor in names(&actors) {
        let (peer, key) = &c.participants[actor];
        let update = ReactionUpdate {
            target: c.messages[&message].clone(),
            emoji: emoji.clone(),
            active: action.starts_with("add"),
        };
        let retry = c.world.fresh();
        c.world
            .node(peer)
            .react(key, &c.id, update, retry, now)
            .unwrap_or_else(|error| panic!("{actor}: reaction to {message:?}: {error}"));
    }
}

#[given(regex = r"^Activity for (\w+) shows (no entries)$")]
#[then(regex = r"^Activity for (\w+) shows (no entries|these entries(?: in order)?:)$")]
fn activity_entries(
    s: &mut Scenario,
    reader: String,
    mode: String,
    #[step] step: &cucumber::gherkin::Step,
) {
    use airc_node::ActivityKind;
    let c = s.channel();
    let expected: Vec<_> = if mode == "no entries" {
        assert!(step.table.is_none(), "leave the expected Activity empty");
        Vec::new()
    } else {
        rows(step, ["Message", "Type"])
            .map(|[message, kind]| {
                let kind = match kind.as_str() {
                    "Reply" => ActivityKind::Thread,
                    "Mention" => ActivityKind::Mention,
                    "Reaction" => ActivityKind::Reaction,
                    _ => panic!("unknown Activity entry type {kind:?}"),
                };
                (c.messages[message].clone(), kind)
            })
            .collect()
    };
    let mut actual: Vec<_> = c
        .activity(&reader)
        .into_iter()
        .map(|row| (row.target, row.kind))
        .collect();
    if mode == "these entries in order:" {
        assert_eq!(actual, expected, "Activity entries for {reader}");
        return;
    }
    for entry in expected {
        let index = actual
            .iter()
            .position(|row| *row == entry)
            .unwrap_or_else(|| panic!("Activity for {reader} has no entry {entry:?}"));
        actual.swap_remove(index);
    }
    assert!(
        actual.is_empty(),
        "extra Activity entries for {reader}: {actual:?}"
    );
}

#[then(regex = r#"^Activity for (\w+) groups the "([^"]+)" reactions? from (.+) on "([^"]+)"$"#)]
fn reaction_group(
    s: &mut Scenario,
    reader: String,
    emoji: String,
    actors: String,
    message: String,
) {
    let c = s.channel();
    let rows = c.activity(&reader);
    let groups: Vec<_> = rows
        .iter()
        .filter_map(|row| Some((&row.target, &row.author, row.reaction.as_ref()?)))
        .collect();
    let [(target, latest, group)] = groups.as_slice() else {
        panic!("{reader}: expected one reaction group on {message:?}, got {groups:?}");
    };
    let mut expected: Vec<_> = names(&actors)
        .into_iter()
        .map(|actor| c.participants[actor].1.clone())
        .collect();
    expected.sort_unstable();
    let message_id = &c.messages[&message];
    assert_eq!(
        (*target, group.emoji.as_str(), group.events.len()),
        (message_id, emoji.as_str(), expected.len()),
        "{reader}: reaction group on {message:?}"
    );
    assert!(
        expected.contains(latest),
        "{reader}: unexpected latest reactor {latest:?}"
    );

    let (peer, key) = &c.participants[&reader];
    let summaries = c
        .world
        .node(peer)
        .activity(key, &c.id, None, std::slice::from_ref(message_id))
        .unwrap();
    let reactions: Vec<_> = summaries
        .into_iter()
        .flat_map(|summary| summary.reactions)
        .map(|mut reaction| {
            reaction.reactors.sort_unstable();
            (reaction.emoji, reaction.count, reaction.reactors)
        })
        .collect();
    assert_eq!(
        reactions,
        [(emoji, expected.len(), expected)],
        "{reader}: reaction summary for {message:?}"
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
    let after = c.world.node(peer).cursor(key, &c.id);
    c.check_history(&reader, None, None, after, &expected, true);
}

#[then("the node does not move the read cursor for a message in a different channel")]
fn no_cursor_change(s: &mut Scenario) {
    assert_eq!(s.mark_unread.take(), Some(None));
}

#[when(regex = r#"^(\w+) assigns "([^"]+)" to (\w+)$"#)]
fn assign_task(s: &mut Scenario, requester: String, task: String, worker: String) {
    let c = s.channel();
    let content = Content {
        text: task.clone(),
        mentions: vec![Mention {
            target: MentionTarget::Identity(c.participants[&worker].1.clone()),
            span: None,
        }],
        attachments: Vec::new(),
    };
    let (peer, key) = &c.participants[&requester];
    let now = c.world.now_ms;
    let retry = c.world.fresh();
    let id = c
        .world
        .node(peer)
        .author(
            key,
            &c.id,
            Body::Request {
                content,
                deadline_ms: None,
            },
            Some(retry),
            now,
        )
        .unwrap();
    assert!(c.messages.insert(task, id).is_none());
}

#[when(
    regex = r#"^(\w+) (updates|completes) "([^"]+)" with "([^"]+)" at (\d+) seconds? after setup$"#
)]
fn task_update(
    s: &mut Scenario,
    worker: String,
    action: String,
    task: String,
    text: String,
    seconds: u64,
) {
    let c = s.channel();
    let now = NOW + seconds * 1_000;
    c.world.advance_to(now);
    let task = c.messages[&task].clone();
    let content = Content::text(&text);
    let body = if action == "updates" {
        Body::Progress { task, content }
    } else {
        Body::Result {
            task,
            outcome: airc_proto::Outcome::Success,
            content,
        }
    };
    let (peer, key) = &c.participants[&worker];
    let retry = c.world.fresh();
    let id = c
        .world
        .node(peer)
        .author(key, &c.id, body, Some(retry), now)
        .unwrap();
    assert!(
        c.messages.insert(text, id).is_none(),
        "duplicate task update"
    );
}

#[then(regex = r#"^Activity for (\w+) shows these updates for "([^"]+)":$"#)]
fn task_activity(
    s: &mut Scenario,
    reader: String,
    task: String,
    #[step] step: &cucumber::gherkin::Step,
) {
    let c = s.channel();
    let mut expected: Vec<_> = expected_messages(step, "")
        .into_iter()
        .map(|text| (c.messages[text].clone(), text.to_owned()))
        .collect();
    expected.sort_unstable();
    let target = c.messages[&task].clone();
    let rows = c.activity(&reader);
    let (peer, key) = &c.participants[&reader];
    let mut actual: Vec<_> = rows
        .into_iter()
        .filter(|row| row.kind == airc_node::ActivityKind::Task)
        .filter_map(|row| {
            let update = item(&mut c.world, peer, key, &c.id, &row.order.event)?;
            if update.body.refers_to() != Some(&target) {
                return None;
            }
            match row.preview {
                ActivityPreview::Text(text) => Some((row.order.event, text)),
                other => panic!("unexpected task preview {other:?}"),
            }
        })
        .collect();
    actual.sort_unstable();
    assert_eq!(actual, expected, "task activity for {reader}");
}
