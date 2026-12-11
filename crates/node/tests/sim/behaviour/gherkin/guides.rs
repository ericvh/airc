use airc_node::ChannelGuide;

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

#[given(regex = r#"^(\w+) publishes the channel guide "([^"]+)"$"#)]
#[when(regex = r#"^(\w+) publishes the channel guide "([^"]+)"$"#)]
fn publish(s: &mut Scenario, actor: String, text: String) {
    let id = change(s, &actor, Some(text.clone()), None).unwrap();
    assert!(s.guides.insert(text, id).is_none());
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
    let expected = s.guides[&text].clone();
    assert_eq!(
        change(s, &actor, None, Some(Some(&expected))),
        Err(Error::GuideRevisionChanged)
    );
}

#[when(regex = r#"^(\w+) clears the channel guide$"#)]
fn clear(s: &mut Scenario, actor: String) {
    let id = change(s, &actor, None, None).unwrap();
    s.guides.insert(String::new(), id);
}

#[then(regex = r#"^(\w+) reads the channel guide "([^"]*)" signed by (\w+)$"#)]
fn read(s: &mut Scenario, reader: String, text: String, actor: String) {
    let revision = s.guides[&text].clone();
    let c = s.channel();
    let (peer, key) = &c.participants[&reader];
    let author = c.participants[&actor].1.clone();
    let guide = c.world.node(peer).channel_guide(key, &c.id).unwrap();
    let ChannelGuide::Revision(guide) = guide else {
        panic!("expected the selected guide, got {guide:?}");
    };
    assert_eq!(guide.revision, revision);
    assert_eq!(guide.author, author);
    assert_eq!(guide.owner, author);
    assert_eq!(guide.markdown, (!text.is_empty()).then_some(text));
}
