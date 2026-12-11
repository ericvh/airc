use airc_node::ChannelGuide;
use airc_proto::{ChannelChange, SubOp};

use super::*;

fn change(
    s: &mut Scenario,
    actor: &str,
    text: Option<String>,
    expected: Option<Option<&MsgId>>,
) -> Result<MsgId, Error> {
    let c = s.channel();
    let (peer, key) = &c.participants[actor];
    let now = c.world.now_ms;
    let retry = c.world.fresh();
    c.world
        .node(peer)
        .set_channel_guide(key, &c.id, text, expected, retry, now)
}

#[given(regex = r#"^(\w+) publishes the channel guide "([^"]+)"(?: over "([^"]+)")?$"#)]
#[when(regex = r#"^(\w+) publishes the channel guide "([^"]+)"(?: over "([^"]+)")?$"#)]
fn publish(s: &mut Scenario, actor: String, text: String, previous: String) {
    let expected = (!previous.is_empty()).then(|| s.guides[&previous].0.clone());
    let head = expected.as_ref().map(Some);
    let id = change(s, &actor, Some(text.clone()), head).unwrap();
    assert!(s.guides.insert(text, (id, actor)).is_none());
}

#[when(regex = r#"^(\w+) tries to publish the channel guide "([^"]+)"$"#)]
fn reject_role(s: &mut Scenario, actor: String, text: String) {
    assert_eq!(
        change(s, &actor, Some(text), None),
        Err(Reject::Role.into())
    );
}

#[when(regex = r#"^(\w+) tries to replace the stale guide "([^"]+)"$"#)]
fn reject_stale(s: &mut Scenario, actor: String, text: String) {
    let expected = s.guides[&text].0.clone();
    assert_eq!(
        change(s, &actor, None, Some(Some(&expected))),
        Err(Error::GuideRevisionChanged)
    );
}

#[when(regex = r#"^(\w+) clears the channel guide$"#)]
fn clear(s: &mut Scenario, actor: String) {
    let id = change(s, &actor, None, None).unwrap();
    s.guides.insert(String::new(), (id, actor));
}

#[then(regex = r#"^(\w+) reads the channel guide "([^"]*)" signed by (\w+)$"#)]
fn read(s: &mut Scenario, reader: String, text: String, actor: String) {
    check_guide(s, &reader, &text, &actor);
}

#[then(
    regex = r#"^(\w+(?:, \w+)* and \w+) hold both revisions and read the guide with the lower revision ID of "([^"]+)" and "([^"]+)"$"#
)]
fn concurrent_guides(s: &mut Scenario, readers: String, first: String, second: String) {
    let first_id = s.guides[&first].0.clone();
    let second_id = s.guides[&second].0.clone();
    assert_ne!(
        first_id, second_id,
        "concurrent publications have different IDs"
    );
    let selected = if first_id < second_id {
        &first
    } else {
        &second
    };
    let author = s.guides[selected].1.clone();
    for reader in names(&readers) {
        let c = s.channel();
        let (peer, key) = &c.participants[reader];
        let now = c.world.now_ms;
        let node = c.world.node(peer);
        let [first_parent, second_parent] =
            [(&first, &first_id), (&second, &second_id)].map(|(text, id)| {
                let entry = node
                    .history_entry(key, &c.id, id, now)
                    .unwrap()
                    .unwrap_or_else(|| panic!("{reader} is missing guide {text:?}"));
                let Body::Subchannel(SubOp::Channel {
                    previous: Some(previous),
                    change: ChannelChange::Guide(Some(markdown)),
                }) = entry.body
                else {
                    panic!("{reader} did not read a guide replacement for {text:?}");
                };
                assert_eq!(&markdown, text);
                previous
            });
        assert_eq!(
            first_parent, second_parent,
            "the guides replace the same revision"
        );
        check_guide(s, reader, selected, &author);
    }
}

#[then(regex = r"^(\w+) cannot read the channel guide after revocation$")]
fn guide_revoked(s: &mut Scenario, reader: String) {
    let c = s.channel();
    let (peer, key) = &c.participants[&reader];
    assert_eq!(
        c.world.node(peer).channel_guide(key, &c.id),
        Err(Reject::NotMember.into())
    );
}

fn check_guide(s: &mut Scenario, reader: &str, text: &str, actor: &str) {
    let revision = s.guides[text].0.clone();
    let c = s.channel();
    let (peer, key) = &c.participants[reader];
    let author = c.participants[actor].1.clone();
    let guide = c.world.node(peer).channel_guide(key, &c.id).unwrap();
    let ChannelGuide::Revision(guide) = guide else {
        panic!("expected the selected guide for {reader}, got {guide:?}");
    };
    assert_eq!(guide.revision, revision, "{reader}'s selected revision");
    assert_eq!(guide.author, author);
    assert_eq!(guide.owner, author);
    assert_eq!(
        guide.markdown.as_deref(),
        (!text.is_empty()).then_some(text)
    );
}
