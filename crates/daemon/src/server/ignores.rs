//! Private per-identity filters over readable chat entries.

use std::collections::BTreeSet;

use airc_crypto::PublicKey;
use airc_node::{Item, Node, SocialActor};
use airc_proto::{Body, ChannelId, MsgId};
use serde_json::Value;

use super::{Core, Shared, api, channel, identity_arg, message, result, text};
use api::IgnoreScope;

/// The acting identity's rules for one channel, resolved to the same keys
/// the node uses for entries, replies, and reactions.
#[derive(Default)]
pub(super) struct ChannelIgnores {
    threads: BTreeSet<MsgId>,
    identities: BTreeSet<PublicKey>,
    owners: BTreeSet<PublicKey>,
}

impl ChannelIgnores {
    pub(super) fn is_empty(&self) -> bool {
        self.threads.is_empty() && !self.filters_actors()
    }

    pub(super) fn filters_actors(&self) -> bool {
        !(self.identities.is_empty() && self.owners.is_empty())
    }

    fn ignores_actor(
        &self,
        author: &PublicKey,
        owner: &PublicKey,
        issuer_matches: impl FnOnce(&BTreeSet<PublicKey>) -> bool,
    ) -> bool {
        self.owners.contains(owner)
            || self.identities.contains(author)
            || !self.identities.is_empty() && issuer_matches(&self.identities)
    }

    pub(super) fn includes_actor(&self, actor: SocialActor<'_>) -> bool {
        !self.ignores_actor(actor.author, actor.owner, |identities| {
            actor
                .issuer
                .is_some_and(|issuer| identities.contains(issuer))
        })
    }

    pub(super) fn hides(&self, node: &mut Node, reader: &PublicKey, item: &Item) -> bool {
        if self.is_empty() {
            return false;
        }
        let target = match &item.body {
            Body::SubMention { source, .. } | Body::Reaction { target: source, .. } => source,
            _ if is_chat(item) => &item.id,
            _ => return false,
        };
        self.ignores_actor(&item.envelope.author, &item.owner, |identities| {
            node.entry_issuer(item)
                .is_some_and(|issuer| identities.contains(&issuer))
        }) || self.threads.contains(target)
            || !self.threads.is_empty()
                && node
                    .thread_root(reader, &item.envelope.channel, target)
                    .ok()
                    .flatten()
                    .is_some_and(|root| self.threads.contains(&root))
    }
}

impl Shared {
    pub(super) fn visible_unread(&self, core: &mut Core, channel: &ChannelId) -> usize {
        let unread = core.node.unread(&self.me, channel);
        if unread == 0 {
            return unread;
        }
        let ignores = self.channel_ignores(core, channel);
        if ignores.is_empty() {
            return unread;
        }
        let mut after = core.node.cursor(&self.me, channel);
        let mut hidden = 0;
        while let Ok(items) = core.node.read_in(&self.me, channel, None, after, 128) {
            let Some(last) = items.last() else { break };
            after = last.position;
            hidden += items
                .iter()
                .filter(|item| {
                    item.envelope.author != self.me && ignores.hides(&mut core.node, &self.me, item)
                })
                .count();
        }
        unread.saturating_sub(hidden)
    }

    pub(super) fn handle_ignore_set(&self, set: api::op::IgnoreSet) -> Result<Value, api::Error> {
        self.ignores(Some(set))
    }

    pub(super) fn handle_ignore_list(&self) -> Result<Value, api::Error> {
        self.ignores(None)
    }

    /// Applies `set`, if given, and lists the acting identity's ignore rules.
    fn ignores(&self, set: Option<api::op::IgnoreSet>) -> Result<Value, api::Error> {
        let mut core = self.core();
        let acting = text::identity(&self.me);
        if let Some(api::op::IgnoreSet { scope, active }) = set {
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
                self.recheck_arrivals(&mut core);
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
        if active && let Some(id) = &id {
            core.node
                .require_not_deleted(id)
                .map_err(super::node_error)?;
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
                                api::code::NOT_FOUND,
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
        self.channel_ignores(core, &item.envelope.channel)
            .hides(&mut core.node, &self.me, item)
    }

    pub(super) fn channel_ignores(&self, core: &Core, channel: &ChannelId) -> ChannelIgnores {
        let mut compiled = ChannelIgnores::default();
        let Some(rules) = self.ignore_rules(core) else {
            return compiled;
        };
        let channel_token = text::channel(channel);
        for rule in rules {
            match rule {
                IgnoreScope::Message {
                    channel: wanted,
                    message,
                } if wanted == &channel_token => {
                    compiled.threads.extend(text::parse_message(message));
                }
                IgnoreScope::Identity { identity, channel }
                    if channel
                        .as_ref()
                        .is_none_or(|wanted| wanted == &channel_token) =>
                {
                    compiled.identities.extend(text::parse_identity(identity));
                }
                IgnoreScope::Owner { owner } => {
                    if let Some(owner) = text::parse_owner(owner) {
                        for (path, _) in core.node.owner_paths(&owner) {
                            compiled.owners.extend(path.signing_keys().cloned());
                        }
                    }
                }
                _ => {}
            }
        }
        compiled
    }

    pub(super) fn chat_message_out(
        &self,
        node: &mut Node,
        item: &Item,
        ignored: bool,
    ) -> api::Message {
        let mut message = self.message_out(node, item);
        message.ignored = ignored;
        message.addressed &= !ignored;
        message
    }

    pub(super) fn visible_messages(
        &self,
        core: &mut Core,
        ignores: &ChannelIgnores,
        items: impl IntoIterator<Item = Item>,
        include_ignored: bool,
    ) -> (Vec<api::Message>, usize) {
        let mut omitted = 0;
        let messages = items
            .into_iter()
            .filter_map(|item| {
                let ignored = ignores.hides(&mut core.node, &self.me, &item);
                if ignored && !include_ignored {
                    omitted += 1;
                    return None;
                }
                Some(self.chat_message_out(&mut core.node, &item, ignored))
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
