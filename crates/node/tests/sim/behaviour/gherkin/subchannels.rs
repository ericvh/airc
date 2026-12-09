use super::*;
use airc_proto::{ChannelChange, ForgeLink, ForgeProvider, SubChange};

#[when(regex = r#"^(\w+) creates the sub-channel "([^"]+)"$"#)]
fn create_subchannel(s: &mut Scenario, actor: String, name: String) {
    let c = s.channel();
    let (peer, key) = &c.participants[&actor];
    let retry = c.world.fresh();
    let id = c
        .world
        .node(peer)
        .create_subchannel(
            key,
            &c.id,
            SubchannelDraft {
                parent: None,
                name: name.clone(),
                description: String::new(),
            },
            retry,
            NOW,
        )
        .unwrap();
    assert!(s.subchannels.insert(name, id).is_none());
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
        let retry = c.world.fresh();
        let node = c.world.node(peer);
        match sub {
            Some(id) => node.edit_subchannel(key, &c.id, &id, SubChange::Forge(forge), retry, NOW),
            None => node.edit_channel(key, &c.id, ChannelChange::Forge(forge), retry, NOW),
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
    s.role_request = Some(("link change", result));
}

#[then("the node accepts the link change")]
fn accepted_link(s: &mut Scenario) {
    let (operation, result) = s.role_request.take().expect("set the link first");
    assert_eq!(operation, "link change");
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
