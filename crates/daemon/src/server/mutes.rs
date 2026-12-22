//! Private notification preferences and their application to the inbox.

use std::collections::{BTreeMap, BTreeSet};

use airc_node::Item;
use airc_proto::{Body, ChannelId, MsgId};
use serde_json::Value;

use super::{Core, Shared, api, channel, node_error, optional_message, result, text};

#[derive(Default)]
pub(super) struct ChannelMutes {
    entire_channel: bool,
    subchannels: BTreeSet<MsgId>,
}

impl ChannelMutes {
    pub(super) fn mutes_channel(&self) -> bool {
        self.entire_channel
    }

    pub(super) fn mutes_subchannel(&self, sub: &MsgId) -> bool {
        self.entire_channel || self.subchannels.contains(sub)
    }

    pub(super) fn mutes_item(&self, item: &Item) -> bool {
        let sub = match &item.body {
            Body::SubMention { sub, .. } => Some(sub),
            _ => item.envelope.sub.as_ref(),
        };
        self.entire_channel || sub.is_some_and(|sub| self.mutes_subchannel(sub))
    }
}

impl Shared {
    pub(super) fn handle_mute_set(&self, set: api::op::MuteSet) -> Result<Value, api::Error> {
        self.mutes(Some(set))
    }

    pub(super) fn handle_mute_list(&self) -> Result<Value, api::Error> {
        self.mutes(None)
    }

    /// Applies `set`, if given, and lists the acting identity's mutes.
    fn mutes(&self, set: Option<api::op::MuteSet>) -> Result<Value, api::Error> {
        let mut core = self.core();
        if self.me != self.main {
            self.active_helper(&mut core)?;
        }
        let acting = text::identity(&self.me);
        if let Some(api::op::MuteSet {
            channel: token,
            sub,
            active,
        }) = set
        {
            let id = channel(&token)?;
            let sub = optional_message(sub.as_deref())?;
            let rule = api::Mute {
                channel: text::channel(&id),
                sub: sub.as_ref().map(text::message),
            };
            let exists = core
                .saved
                .mutes
                .get(&acting)
                .is_some_and(|rules| rules.contains(&rule));
            if exists != active {
                if active {
                    if let Some(sub) = &sub {
                        core.node
                            .subchannel(&self.me, &id, sub)
                            .map_err(node_error)?;
                    } else if !core.node.channels().any(|held| held == &id) {
                        return Err(node_error(airc_node::Error::UnknownChannel));
                    }
                }
                core.update_saved(&self.paths, |saved| {
                    let rules = saved.mutes.entry(acting.clone()).or_default();
                    if active {
                        rules.insert(rule);
                    } else {
                        rules.remove(&rule);
                        if rules.is_empty() {
                            saved.mutes.remove(&acting);
                        }
                    }
                })?;
                if self.me == self.main {
                    let muted = self.muted_channels(&core);
                    core.node.set_push_mutes(muted);
                }
                self.recheck_arrivals(&mut core);
                self.publish_inboxes([self.me.clone()]);
                self.touch();
            }
        }
        result(listed_mutes(&core, &acting))
    }

    /// The channels the acting identity muted entirely.
    pub(super) fn muted_channels(&self, core: &Core) -> BTreeSet<ChannelId> {
        self.inbox_mutes(core)
            .into_iter()
            .filter(|(_, mutes)| mutes.mutes_channel())
            .map(|(channel, _)| channel)
            .collect()
    }

    pub(super) fn inbox_mutes(&self, core: &Core) -> BTreeMap<ChannelId, ChannelMutes> {
        let mut channels = BTreeMap::<_, ChannelMutes>::new();
        if !core.saved.mutes.is_empty() {
            for rule in core
                .saved
                .mutes
                .get(&text::identity(&self.me))
                .into_iter()
                .flatten()
            {
                if let (Some(channel), Ok(sub)) = (
                    text::parse_channel(&rule.channel),
                    optional_message(rule.sub.as_deref()),
                ) {
                    let mute = channels.entry(channel).or_default();
                    if let Some(sub) = sub {
                        mute.subchannels.insert(sub);
                    } else {
                        mute.entire_channel = true;
                    }
                }
            }
        }
        channels
    }
}

pub(super) fn listed_mutes(core: &Core, identity: &str) -> api::Mutes {
    api::Mutes {
        items: core
            .saved
            .mutes
            .get(identity)
            .into_iter()
            .flatten()
            .cloned()
            .collect(),
    }
}
