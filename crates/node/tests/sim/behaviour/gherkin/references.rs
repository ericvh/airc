//! Participant references in direct messages (ADR 0078) and what the
//! simulated network carries for the participant named.
use super::*;

#[given(regex = r#"^(.+) share a group "([^"]+)"$"#)]
#[when(regex = r#"^(.+) share a group "([^"]+)"$"#)]
fn share_group(s: &mut Scenario, members: String, name: String) {
    let c = s.channel();
    let members = names(&members);
    for member in &members {
        if !c.participants.contains_key(*member) {
            c.add(member);
        }
    }
    let (creator, others) = members.split_first().expect("name the members");
    let (peer, key) = c.participants[*creator].clone();
    let (node, retry, now) = c.world.fresh_request(&peer);
    let id = node.create_channel(&key, &name, &[], retry, now).unwrap();
    for other in others {
        let (other_peer, other_key) = c.participants[*other].clone();
        c.world.grant(
            &peer,
            &key,
            &id,
            &other_key,
            Role::Writer,
            HistoryAccess::Full,
        );
        c.world.node(&other_peer).join(&id);
    }
    assert!(s.channels.insert(name, id).is_none(), "duplicate group");
}

#[when("the network records every datagram")]
fn record(s: &mut Scenario) {
    s.channel().world.recorded = Some(Vec::new());
}

/// Only the two named nodes start sync rounds. Every datagram any node
/// then sends, including one to a third endpoint, still goes on the
/// network.
#[when(regex = r"^(\w+) and (\w+) synchronize alone$")]
fn sync_pair(s: &mut Scenario, first: String, second: String) {
    let c = s.channel();
    let a = c.participants[&first].0.clone();
    let b = c.participants[&second].0.clone();
    for _ in 0..4 {
        let now = c.world.now_ms;
        for (from, to) in [(&a, &b), (&b, &a)] {
            c.world.node(from).announce_release(to);
            c.world.node(from).sync(to, now).unwrap();
        }
        c.world.run();
    }
}

/// Byte strings that identify `name` to another participant.
fn identifiers(c: &Channel, name: &str) -> [(&'static str, Vec<u8>); 3] {
    let (peer, key) = &c.participants[name];
    [
        ("identity key", key.bytes.to_vec()),
        (
            "author name",
            airc_proto::author_name(key).to_bytes().to_vec(),
        ),
        ("endpoint", peer.0.clone()),
    ]
}

fn holds(bytes: &[u8], needle: &[u8]) -> bool {
    bytes.windows(needle.len()).any(|window| window == needle)
}

#[then(regex = r#"^(\w+)'s copy of "([^"]+)" refers to (nobody|.+)$"#)]
fn referenced(s: &mut Scenario, reader: String, message: String, expected: String) {
    let direct = s.direct.clone().expect("send a direct message first");
    let c = s.channel();
    let (peer, key) = c.participants[&reader].clone();
    let id = c.messages[&message].clone();
    let entry = revisions::item(&mut c.world, &peer, &key, &direct, &id)
        .unwrap_or_else(|| panic!("{reader} has no copy of {message:?}"));
    let Body::Chat { content, .. } = &entry.body else {
        panic!("expected a chat message for {message:?}")
    };
    let mut actual: Vec<&str> = content
        .mentions
        .iter()
        .map(|mention| match &mention.target {
            MentionTarget::Identity(target) => c
                .participants
                .iter()
                .find(|(_, (_, known))| known == target)
                .map(|(name, _)| name.as_str())
                .expect("a reference to an unknown identity"),
            other => panic!("unexpected reference {other:?}"),
        })
        .collect();
    actual.sort_unstable();
    let mut wanted = if expected == "nobody" {
        Vec::new()
    } else {
        names(&expected)
    };
    wanted.sort_unstable();
    assert_eq!(
        actual, wanted,
        "references in {reader}'s copy of {message:?}"
    );
    // The decoded body names no one else, in any field.
    let decoded = airc_proto::encode(&entry.body).unwrap();
    for (name, (_, other)) in &c.participants {
        if wanted.contains(&name.as_str()) || *other == key || *other == entry.envelope.author {
            continue;
        }
        for (what, needle) in identifiers(c, name).into_iter().take(2) {
            assert!(
                !holds(&decoded, &needle),
                "{reader}'s copy of {message:?} holds {name}'s {what}"
            );
        }
    }
}

#[then(regex = r"^the recorded datagrams show this of (\w+):$")]
fn recorded(s: &mut Scenario, subject: String, #[step] step: &cucumber::gherkin::Step) {
    let c = s.channel();
    let datagrams = c
        .world
        .recorded
        .as_ref()
        .expect("record the datagrams first");
    assert!(!datagrams.is_empty(), "no datagram was recorded");
    let endpoint = &c.participants[&subject].0;
    let identifiers = identifiers(c, &subject);
    for [observation, count] in rows(step, ["Observation", "Datagrams"]) {
        let matching = datagrams
            .iter()
            .filter(|datagram| match observation.as_str() {
                "addressed to or from the endpoint" => {
                    &datagram.to == endpoint || &datagram.from == endpoint
                }
                carrying => {
                    let what = carrying
                        .strip_prefix("carrying the ")
                        .unwrap_or_else(|| panic!("unknown observation {carrying:?}"));
                    let (_, needle) = identifiers
                        .iter()
                        .find(|(name, _)| *name == what)
                        .unwrap_or_else(|| panic!("unknown identifier {what:?}"));
                    holds(&datagram.bytes, needle)
                }
            })
            .count();
        match count.as_str() {
            "none" => assert_eq!(
                matching,
                0,
                "{matching} of {} datagrams {observation} of {subject}",
                datagrams.len()
            ),
            "some" => assert!(matching > 0, "no datagram {observation} of {subject}"),
            _ => panic!("give the datagrams as none or some, not {count:?}"),
        }
    }
}
