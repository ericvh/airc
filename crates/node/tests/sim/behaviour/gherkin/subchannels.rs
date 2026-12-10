use super::*;
use airc_proto::{ChannelChange, ForgeLink, ForgeProvider, SubChange};

#[given(regex = r#"^(\w+) creates the sub-channel "([^"]+)"(?: under "([^"]+)")?$"#)]
#[when(regex = r#"^(\w+) creates the sub-channel "([^"]+)"(?: under "([^"]+)")?$"#)]
fn create_subchannel(s: &mut Scenario, actor: String, name: String, parent: String) {
    let parent_id = (!parent.is_empty()).then(|| s.subchannels[&parent].clone());
    let c = s.channel();
    let (peer, key) = &c.participants[&actor];
    let now = c.world.now_ms;
    let retry = c.world.fresh();
    let id = c
        .world
        .node(peer)
        .create_subchannel(
            key,
            &c.id,
            SubchannelDraft {
                parent: parent_id,
                name: name.clone(),
                description: String::new(),
            },
            retry,
            now,
        )
        .unwrap();
    let path = if parent.is_empty() {
        name
    } else {
        format!("{parent}.{name}")
    };
    assert!(s.subchannels.insert(path, id).is_none());
}

fn forge(provider: &str, url: String, repository: String) -> ForgeLink {
    ForgeLink {
        provider: match provider {
            "GitHub" => ForgeProvider::Github,
            "GitLab" => ForgeProvider::Gitlab,
            _ => unreachable!("provider restricted by the step pattern"),
        },
        base_url: url,
        repository: Some(repository),
    }
}

impl Scenario {
    fn set_forge(
        &mut self,
        actor: &str,
        sub: &str,
        forge: Option<ForgeLink>,
    ) -> Result<MsgId, Error> {
        let sub = (!sub.is_empty()).then(|| self.subchannels[sub].clone());
        let c = self.channel();
        let (peer, key) = &c.participants[actor];
        let now = c.world.now_ms;
        let retry = c.world.fresh();
        let node = c.world.node(peer);
        match sub {
            Some(id) => node.edit_subchannel(key, &c.id, &id, SubChange::Forge(forge), retry, now),
            None => node.edit_channel(key, &c.id, ChannelChange::Forge(forge), retry, now),
        }
    }

    fn forge(&mut self, reader: &str, sub: &str) -> Option<ForgeLink> {
        let sub = (!sub.is_empty()).then(|| self.subchannels[sub].clone());
        let c = self.channel();
        let (peer, key) = &c.participants[reader];
        let node = c.world.node(peer);
        match sub {
            Some(id) => node.subchannel(key, &c.id, &id).unwrap().forge,
            None => node.channel_settings(key, &c.id).unwrap().forge,
        }
    }
}

#[when(
    regex = r#"^(\w+) sets the (GitHub|GitLab) link "([^"]+)" for "([^"]+)" on the (?:channel|sub-channel "([^"]+)")$"#
)]
fn set_link(
    s: &mut Scenario,
    actor: String,
    provider: String,
    url: String,
    repository: String,
    sub: String,
) {
    let result = s.set_forge(&actor, &sub, Some(forge(&provider, url, repository)));
    s.last_request = Some((Request::ForgeLink, result));
}

#[then("the node accepts the link change")]
fn accepted_link(s: &mut Scenario) {
    let (operation, result) = s.last_request.take().expect("set the link first");
    assert_eq!(operation, Request::ForgeLink);
    result.unwrap();
}

#[then(
    regex = r#"^(\w+) reads the (GitHub|GitLab) link "([^"]+)" for "([^"]+)" on the (?:channel|sub-channel "([^"]+)")$"#
)]
fn read_link(
    s: &mut Scenario,
    reader: String,
    provider: String,
    url: String,
    repository: String,
    sub: String,
) {
    assert_eq!(
        s.forge(&reader, &sub),
        Some(forge(&provider, url, repository))
    );
}

#[when(regex = r#"^(\w+) removes the link on the (?:channel|sub-channel "([^"]+)")$"#)]
fn remove_link(s: &mut Scenario, actor: String, sub: String) {
    s.set_forge(&actor, &sub, None).unwrap();
}

#[then(regex = r#"^(\w+) reads no link on the (?:channel|sub-channel "([^"]+)")$"#)]
fn absent_link(s: &mut Scenario, reader: String, sub: String) {
    assert!(s.forge(&reader, &sub).is_none());
}

#[given(regex = r#"^(\w+) subscribes to "([^"]+)"$"#)]
#[when(regex = r#"^(\w+) subscribes to "([^"]+)"$"#)]
fn subscribe(s: &mut Scenario, reader: String, path: String) {
    let c = s.channel();
    let (peer, key) = &c.participants[&reader];
    let retry = c.world.fresh();
    c.world
        .node(peer)
        .set_subscriptions(
            key,
            &c.id,
            retry,
            [airc_node::Subscription::Pattern(path)].into(),
        )
        .unwrap();
}

#[given(regex = r#"^(\w+) sends "([^"]+)" in sub-channel "([^"]+)"(?: with a mention of (\w+))?$"#)]
#[when(regex = r#"^(\w+) sends "([^"]+)" in sub-channel "([^"]+)"(?: with a mention of (\w+))?$"#)]
fn send_in(s: &mut Scenario, actor: String, message: String, sub: String, mention: String) {
    let sub = s.subchannels[&sub].clone();
    let mention = (!mention.is_empty()).then_some(mention.as_str());
    s.channel()
        .send_in(&actor, &message, mention, None, Some(&sub))
        .unwrap();
}

#[then(regex = r#"^(\w+) reads "([^"]+)" in sub-channel "([^"]+)"$"#)]
fn read_in(s: &mut Scenario, reader: String, message: String, sub: String) {
    let sub = s.subchannels[&sub].clone();
    let c = s.channel();
    let (peer, key) = &c.participants[&reader];
    let messages = c
        .world
        .node(peer)
        .read_in(key, &c.id, Some(&sub), 0, usize::MAX)
        .unwrap();
    let actual: Vec<_> = messages
        .iter()
        .filter(|item| matches!(&item.body, Body::Chat { .. }))
        .map(|item| &item.id)
        .collect();
    assert_eq!(
        actual,
        [&c.messages[&message]],
        "{reader}: sub-channel messages"
    );
}

#[then(regex = r#"^the replica for (\w+) has no copy of "([^"]+)"$"#)]
fn no_copy(s: &mut Scenario, reader: String, message: String) {
    let c = s.channel();
    let (peer, _) = &c.participants[&reader];
    assert!(
        c.world
            .node(peer)
            .export(&c.id, &c.messages[&message])
            .is_none()
    );
}

#[then(regex = r#"^(\w+) receives an addressed sub-channel notice for "([^"]+)"$"#)]
fn mention_notice(s: &mut Scenario, reader: String, message: String) {
    let c = s.channel();
    let (peer, key) = &c.participants[&reader];
    let messages = c
        .world
        .node(peer)
        .read_addressed(key, &c.id, 0, usize::MAX)
        .unwrap();
    let notices: Vec<_> = messages
        .iter()
        .filter_map(|item| match &item.body {
            Body::SubMention { source, .. } => Some(source),
            _ => None,
        })
        .collect();
    assert_eq!(
        notices,
        [&c.messages[&message]],
        "{reader}: sub-channel notices"
    );
}
