use crate::common::{pair, text};

#[test]
fn activity_pages_and_marks_entries_seen_across_restart() {
    let (mut alice, bob, channel) = pair(("activity-a", "activity-b"));
    let identity = text(&alice.json(&["daemon", "status"]), "identity");
    for message in ["activity first", "activity second"] {
        bob.json(&["message", "send", &channel, message, "--mention", &identity]);
        alice.until(&["activity", "--kind", "mention"], |value| {
            value["items"]
                .as_array()
                .is_some_and(|rows| rows.iter().any(|row| row["target"]["preview"] == message))
        });
    }
    let first = alice.json(&["activity", "--unread", "--limit", "1"]);
    assert_eq!(first["unread"], 2);
    let cursor = &first["next"];
    assert!(!cursor.is_null());
    let (plain, _, code) = alice.plain(&["--plain", "activity", "--unread", "--limit", "1"], None);
    assert_eq!(code, 0);
    let cursor = plain.split('\t').next().unwrap();
    let second = alice.json(&["activity", "--unread", "--before", cursor]);
    let rows = second["items"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    let event = rows[0]["cursor"]["event"].as_str().unwrap();
    assert_eq!(alice.json(&["activity", "read", event])["marked"], 1);
    assert_eq!(alice.json(&["activity", "read", event])["marked"], 0);
    assert_eq!(alice.json(&["message", "read", &channel])["cursor"], 0);

    alice.stop();
    alice.start();
    assert_eq!(alice.json(&["activity", "--unread"])["unread"], 1);
    assert_eq!(
        alice.json(&["activity", "read", "--through", cursor])["marked"],
        1
    );
    assert_eq!(alice.json(&["activity", "--unread"])["unread"], 0);
    assert!(
        alice.json(&["message", "mentions"])["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn reaction_group_marks_survive_newer_reactions_and_removals() {
    use crate::common::{Party, invite_writer};
    use airc_api::api::{self, Request};

    let (mut author, first, channel) = pair(("reaction-author", "reaction-first"));
    let mut second = Party::new("reaction-second");
    second.start();
    invite_writer(&author, &second, &channel);
    let written: api::Written = author.call(&Request::MessageSend(api::op::MessageSend {
        channel: channel.clone(),
        sub: None,
        text: "Group these reactions".into(),
        mentions: Vec::new(),
        reply_to: None,
        idem: None,
    }));
    let query = Request::ActivityList(api::op::ActivityList {
        include_mutes: false,
        kind: Some(api::ActivityKind::Reaction),
        unread_only: false,
        query: Some("Group these reactions".into()),
        before: None,
        limit: None,
    });
    for peer in [&first, &second] {
        peer.until_rpc(
            &Request::MessageHistory(api::op::MessageHistory {
                include_ignored: false,
                channel: channel.clone(),
                sub: None,
                before: None,
                limit: Some(10),
            }),
            |value| {
                value["items"]
                    .as_array()
                    .is_some_and(|rows| rows.iter().any(|row| row["id"] == written.id))
            },
        );
    }
    let react = |peer: &Party, active| {
        peer.call::<api::Written>(&Request::MessageReact(api::op::MessageReact {
            channel: channel.clone(),
            message: written.id.clone(),
            emoji: "👀".to_owned(),
            active,
            idem: None,
        }))
    };
    let read = |author: &Party, event: String| {
        author.call::<api::ActivityRead>(&Request::ActivityRead(api::op::ActivityRead {
            event: Some(event),
            through: None,
        }))
    };
    let first_reaction = react(&first, true);
    author.until_rpc(&query, |value| {
        value["items"][0]["cursor"]["event"] == first_reaction.id
    });
    let second_reaction = react(&second, true);
    author.until_rpc(&query, |value| {
        value["items"][0]["cursor"]["event"] == second_reaction.id
    });
    assert_eq!(read(&author, first_reaction.id).marked, 1);
    let current: api::ActivityPage = author.call(&query);
    assert!(current.items[0].unread);
    assert_eq!(current.items[0].reaction.as_ref().unwrap().count, 2);
    assert_eq!(read(&author, second_reaction.id).marked, 1);
    react(&second, false);
    author.until_rpc(&query, |value| value["items"][0]["reaction"]["count"] == 1);
    author.stop();
    author.start();
    let current: api::ActivityPage = author.call(&query);
    assert!(!current.items[0].unread);
}

#[test]
fn reading_past_a_reaction_marks_it_seen() {
    use crate::common::Party;
    use airc_api::api::{self, Request};

    let (author, reactor, channel) = pair(("passed-author", "passed-reactor"));
    let history = Request::MessageHistory(api::op::MessageHistory {
        include_ignored: false,
        channel: channel.clone(),
        sub: None,
        before: None,
        limit: Some(20),
    });
    let send = |peer: &Party, text: &str| {
        peer.call::<api::Written>(&Request::MessageSend(api::op::MessageSend {
            channel: channel.clone(),
            sub: None,
            text: text.into(),
            mentions: Vec::new(),
            reply_to: None,
            idem: None,
        }))
    };
    let holds = |id: &str| {
        let id = id.to_owned();
        move |value: &serde_json::Value| {
            value["items"]
                .as_array()
                .is_some_and(|rows| rows.iter().any(|row| row["id"] == id.as_str()))
        }
    };
    let written = send(&author, "React to this");
    reactor.until_rpc(&history, holds(&written.id));
    let reaction: api::Written = reactor.call(&Request::MessageReact(api::op::MessageReact {
        channel: channel.clone(),
        message: written.id,
        emoji: "👀".to_owned(),
        active: true,
        idem: None,
    }));
    let query = Request::ActivityList(api::op::ActivityList {
        include_mutes: false,
        kind: Some(api::ActivityKind::Reaction),
        unread_only: false,
        query: None,
        before: None,
        limit: None,
    });
    author.until_rpc(&query, |value| {
        value["items"][0]["cursor"]["event"] == reaction.id && value["items"][0]["unread"] == true
    });

    let later = send(&reactor, "Written after the reaction");
    author.until_rpc(&history, holds(&later.id));
    let page: serde_json::Value = author.call(&history);
    let position = page["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == later.id.as_str())
        .unwrap()["position"]
        .as_u64()
        .unwrap();
    let _: serde_json::Value = author.call(&Request::MessageAck(api::op::MessageAck {
        channel: channel.clone(),
        sub: None,
        position,
    }));
    let current: api::ActivityPage = author.call(&query);
    assert!(!current.items[0].unread);
    assert_eq!(current.unread, 0);
}
