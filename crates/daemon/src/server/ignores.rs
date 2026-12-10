//! Private per-identity filters over readable chat entries.

use std::collections::BTreeSet;

use airc_node::{Item, Node};
use airc_proto::{Body, ChannelId};
use serde_json::Value;

use super::{Core, Request, Shared, api, channel, identity_arg, message, result, text};
use api::IgnoreScope;

impl Shared {
    pub(super) fn visible_unread(&self, core: &mut Core, channel: &ChannelId) -> usize {
        let unread = core.node.unread(&self.me, channel);
        if unread == 0 || self.ignore_rules(core).is_none() {
            return unread;
        }
        let mut after = core.node.cursor(&self.me, channel);
        let mut hidden = 0;
        while let Ok(items) = core.node.read_in(&self.me, channel, None, after, 128) {
            let Some(last) = items.last() else { break };
            after = last.position;
            hidden += items
                .iter()
                .filter(|item| item.envelope.author != self.me && self.ignores_item(core, item))
                .count();
        }
        unread.saturating_sub(hidden)
    }

    pub(super) fn handle_ignore(&self, request: Request) -> Result<Value, api::Error> {
        let mut core = self.core();
        let acting = text::identity(&self.me);
        if let Request::IgnoreSet { scope, active } = request {
            let scope = self.normalize_ignore(&mut core, scope, active)?;
            let held = core.saved.ignores.get(&acting);
            if held.is_some_and(|held| held.contains(&scope)) != active {
                core.update_saved(&self.paths, |saved| {
                    let rules = saved.ignores.entry(acting.clone()).or_default();
                    if active {
                        rules.insert(scope);
                    } else {
                        rules.remove(&scope);
                        if rules.is_empty() {
                            saved.ignores.remove(&acting);
                        }
                    }
                })?;
                self.publish_addresses([self.me.clone()]);
            }
        }
        result(api::Ignores {
            items: core
                .saved
                .ignores
                .get(&acting)
                .into_iter()
                .flatten()
                .cloned()
                .collect(),
        })
    }

    fn normalize_ignore(
        &self,
        core: &mut Core,
        scope: IgnoreScope,
        active: bool,
    ) -> Result<IgnoreScope, api::Error> {
        let channel_token = match &scope {
            IgnoreScope::Message { channel, .. } => Some(channel),
            IgnoreScope::Identity { channel, .. } => channel.as_ref(),
            IgnoreScope::Owner { .. } => None,
        };
        let id = channel_token.map(|token| channel(token)).transpose()?;
        if let Some(id) = &id
            && self
                .channel_scope(core)?
                .is_some_and(|allowed| allowed != id)
        {
            return Err(api::Error::new(
                "unknown_channel",
                "no channel in this identity's scope matches the argument",
            ));
        }
        Ok(match scope {
            IgnoreScope::Message { message: token, .. } => {
                let id = id.expect("message scope has a channel");
                let target = message(&token)?;
                let stored = IgnoreScope::Message {
                    channel: text::channel(&id),
                    message: text::message(&target),
                };
                if !active
                    && self
                        .ignore_rules(core)
                        .is_some_and(|rules| rules.contains(&stored))
                {
                    return Ok(stored);
                }
                let root = if active {
                    let entry = core
                        .node
                        .history_entry(&self.me, &id, &target, super::now())
                        .map_err(super::node_error)?
                        .filter(is_chat)
                        .ok_or_else(|| {
                            api::Error::new(
                                "not_found",
                                "chat message is unavailable in local history",
                            )
                        })?;
                    core.node
                        .thread_root(&self.me, &id, &entry.id)
                        .map_err(super::node_error)?
                        .unwrap_or(entry.id)
                } else {
                    core.node
                        .thread_root(&self.me, &id, &target)
                        .ok()
                        .flatten()
                        .unwrap_or(target)
                };
                IgnoreScope::Message {
                    channel: text::channel(&id),
                    message: text::message(&root),
                }
            }
            IgnoreScope::Identity { identity, .. } => IgnoreScope::Identity {
                identity: text::identity(&identity_arg(&identity, "identity")?),
                channel: id.as_ref().map(text::channel),
            },
            IgnoreScope::Owner { owner } => IgnoreScope::Owner {
                owner: text::owner(
                    &text::parse_owner(&owner).ok_or_else(|| api::Error::argument("owner"))?,
                ),
            },
        })
    }

    pub(super) fn ignore_rules<'a>(&self, core: &'a Core) -> Option<&'a BTreeSet<IgnoreScope>> {
        core.saved.ignores.get(&text::identity(&self.me))
    }

    pub(super) fn ignores_item(&self, core: &mut Core, item: &Item) -> bool {
        let Some(rules) = core.saved.ignores.get(&text::identity(&self.me)) else {
            return false;
        };
        self.ignored(&mut core.node, rules, item)
    }

    pub(super) fn ignored(
        &self,
        node: &mut Node,
        rules: &BTreeSet<IgnoreScope>,
        item: &Item,
    ) -> bool {
        let related = match &item.body {
            Body::SubMention { source, .. } => Some(source),
            Body::Reaction { target, .. } => Some(target),
            _ if is_chat(item) => None,
            _ => return false,
        };
        let channel = &item.envelope.channel;
        let channel_token = text::channel(channel);
        let mut root = None;
        let mut issuer = None;
        for rule in rules {
            match rule {
                IgnoreScope::Message {
                    channel: wanted,
                    message,
                } if wanted == &channel_token => {
                    let target = related.unwrap_or(&item.id);
                    if *message == text::message(target)
                        || *message
                            == *root.get_or_insert_with(|| {
                                node.thread_root(&self.me, channel, target)
                                    .ok()
                                    .flatten()
                                    .as_ref()
                                    .map(text::message)
                                    .unwrap_or_default()
                            })
                    {
                        return true;
                    }
                }
                IgnoreScope::Identity { identity, channel }
                    if channel
                        .as_ref()
                        .is_none_or(|wanted| wanted == &channel_token) =>
                {
                    if *identity == text::identity(&item.envelope.author)
                        || issuer
                            .get_or_insert_with(|| {
                                node.entry_issuer(item).as_ref().map(text::identity)
                            })
                            .as_ref()
                            == Some(identity)
                    {
                        return true;
                    }
                }
                IgnoreScope::Owner { owner } => {
                    if text::parse_owner(owner).is_some_and(|owner| {
                        node.owner_paths(&owner)
                            .iter()
                            .any(|(path, _)| path.signing_keys().any(|key| key == &item.owner))
                    }) {
                        return true;
                    }
                }
                _ => {}
            }
        }
        false
    }

    pub(super) fn visible_messages(
        &self,
        core: &mut Core,
        items: impl IntoIterator<Item = Item>,
        include_ignored: bool,
    ) -> (Vec<api::Message>, usize) {
        let mut omitted = 0;
        let messages = items
            .into_iter()
            .filter_map(|item| {
                let ignored = self.ignores_item(core, &item);
                if ignored && !include_ignored {
                    omitted += 1;
                    return None;
                }
                let mut message = self.message_out(&mut core.node, &item);
                message.ignored = ignored;
                message.addressed &= !ignored;
                Some(message)
            })
            .collect();
        (messages, omitted)
    }
}

fn is_chat(item: &Item) -> bool {
    matches!(
        item.body,
        Body::Chat { .. } | Body::Forward { .. } | Body::BlobChunk(_)
    ) || item.revision.retraction.is_some()
}
