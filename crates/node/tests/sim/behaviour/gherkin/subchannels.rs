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

fn forge_link(provider: &str, url: &str, repository: &str) -> ForgeLink {
    assert!(
        !url.is_empty() && !repository.is_empty(),
        "give the forge URL and repository"
    );
    ForgeLink {
        provider: match provider {
            "GitHub" => ForgeProvider::Github,
            "GitLab" => ForgeProvider::Gitlab,
            _ => panic!("unknown forge provider {provider:?}"),
        },
        base_url: url.to_owned(),
        repository: Some(repository.to_owned()),
    }
}

impl Scenario {
    fn forge_subchannel(&self, target: &str) -> Option<MsgId> {
        if target == "channel" {
            return None;
        }
        let sub = target
            .strip_prefix("sub-channel \"")
            .and_then(|name| name.strip_suffix('"'))
            .unwrap_or_else(|| panic!("unknown forge link target {target:?}"));
        Some(self.subchannels[sub].clone())
    }

    fn set_forge(
        &mut self,
        actor: &str,
        target: &str,
        forge: Option<ForgeLink>,
    ) -> Result<MsgId, Error> {
        let sub = self.forge_subchannel(target);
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

    fn forge(&mut self, reader: &str, target: &str) -> Option<ForgeLink> {
        let sub = self.forge_subchannel(target);
        let c = self.channel();
        let (peer, key) = &c.participants[reader];
        let node = c.world.node(peer);
        match sub {
            Some(id) => node.subchannel(key, &c.id, &id).unwrap().forge,
            None => node.channel_settings(key, &c.id).unwrap().forge,
        }
    }
}

#[when("these participants request forge links with these results:")]
fn set_links(s: &mut Scenario, #[step] step: &cucumber::gherkin::Step) {
    for [actor, target, provider, url, repository, expected] in rows(
        step,
        [
            "Participant",
            "Target",
            "Provider",
            "URL",
            "Repository",
            "Result",
        ],
    ) {
        let result = s.set_forge(actor, target, Some(forge_link(provider, url, repository)));
        match expected.as_str() {
            "Accepted" => assert!(
                result.is_ok(),
                "{actor} sets a link on the {target}: {result:?}"
            ),
            "Rejected because of the role" => assert_eq!(
                result,
                Err(Error::Rejected(Reject::Role)),
                "{actor} sets a link on the {target}",
            ),
            _ => panic!("unknown forge link result {expected:?}"),
        }
    }
}

#[when(regex = r#"^(\w+) removes the forge link from the (channel|sub-channel "[^"]+")$"#)]
fn remove_link(s: &mut Scenario, actor: String, target: String) {
    s.set_forge(&actor, &target, None).unwrap();
}

#[then(regex = r"^(\w+) reads these forge settings:$")]
fn read_links(s: &mut Scenario, reader: String, #[step] step: &cucumber::gherkin::Step) {
    for [target, provider, url, repository] in
        rows(step, ["Target", "Provider", "URL", "Repository"])
    {
        let expected = if provider == "No link" {
            assert!(
                url.is_empty() && repository.is_empty(),
                "a cleared link has no URL or repository"
            );
            None
        } else {
            Some(forge_link(provider, url, repository))
        };
        assert_eq!(
            s.forge(&reader, target),
            expected,
            "{reader}: forge setting on the {target}"
        );
    }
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

#[then(
    regex = r#"^the addressed read for (\w+) in sub-channel "([^"]+)" returns (no messages|"[^"]+"(?:, "[^"]+")*)$"#
)]
fn addressed_subchannel(
    s: &mut Scenario,
    reader: String,
    stream: String,
    messages: String,
    #[step] step: &cucumber::gherkin::Step,
) {
    let sub = s.subchannels[&stream].clone();
    let c = s.channel();
    let (peer, key) = &c.participants[&reader];
    let expected: Vec<_> = if messages == "no messages" {
        Vec::new()
    } else {
        expected_messages(step, &messages)
            .into_iter()
            .map(|message| c.messages[message].clone())
            .collect()
    };
    let entries = c
        .world
        .node(peer)
        .read_addressed_in(key, &c.id, Some(&sub), 0, usize::MAX)
        .unwrap();
    let actual: Vec<_> = entries.into_iter().map(|item| item.id).collect();
    assert_eq!(
        actual, expected,
        "addressed messages for {reader} in {stream}"
    );
}
