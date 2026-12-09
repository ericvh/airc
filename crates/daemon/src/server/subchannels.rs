//! Sub-channel announcements, metadata edits, and subscriptions.

use std::collections::BTreeSet;

use airc_node::Subscription;
use airc_proto::{ChannelChange, SubChange};
use serde_json::{Value, json};

use super::{
    Request, Shared, api, channel, idem, message, optional_message, result, subscriptions, text,
};

fn subscription_out(patterns: BTreeSet<Subscription>) -> api::Subscriptions {
    api::Subscriptions {
        patterns: patterns
            .into_iter()
            .map(|pattern| match pattern {
                Subscription::Pattern(path) => path,
                Subscription::Exact(id) => text::message(&id),
            })
            .collect(),
    }
}

impl Shared {
    pub(super) fn handle_subchannel(&self, request: Request) -> Result<Value, api::Error> {
        let me = &self.me;
        match request {
            Request::SubchannelCreate {
                channel,
                parent,
                name,
                description,
                idem,
            } => self.write(&channel, idem.as_deref(), |node, me, id, key, at| {
                let draft = airc_node::SubchannelDraft {
                    parent: optional_message(parent.as_deref())?,
                    name,
                    description,
                };
                node.create_subchannel(me, id, draft, key, at)
                    .map_err(super::node_error)
            }),
            Request::SubchannelList { channel: token } => {
                let id = channel(&token)?;
                let subchannels: Vec<_> = self
                    .core()
                    .node
                    .subchannels(me, &id)
                    .map_err(super::node_error)?
                    .into_iter()
                    .map(|sub| api::Subchannel {
                        id: text::message(&sub.id),
                        parent: sub.parent.as_ref().map(text::message),
                        name: sub.name,
                        path: sub.path,
                        description: sub.description,
                        archived: sub.archived,
                        forge: sub.forge.map(Into::into),
                    })
                    .collect();
                Ok(json!({ "subchannels": subchannels }))
            }
            Request::SubchannelRename {
                channel,
                sub,
                name,
                idem,
            } => self.edit_subchannel(&channel, &sub, SubChange::Rename(name), idem.as_deref()),
            Request::SubchannelDescribe {
                channel,
                sub,
                description,
                idem,
            } => self.edit_subchannel(
                &channel,
                &sub,
                SubChange::Describe(description),
                idem.as_deref(),
            ),
            Request::SubchannelArchive {
                channel,
                sub,
                archived,
                idem,
            } => self.edit_subchannel(
                &channel,
                &sub,
                SubChange::Archive(archived),
                idem.as_deref(),
            ),
            Request::ChannelForge {
                channel,
                sub,
                forge,
                idem,
            } => {
                let forge: Option<airc_proto::ForgeLink> = forge.map(Into::into);
                if let Some(forge) = &forge {
                    forge
                        .validate()
                        .map_err(|error| super::node_error(error.into()))?;
                }
                match sub {
                    Some(sub) => self.edit_subchannel(
                        &channel,
                        &sub,
                        SubChange::Forge(forge),
                        idem.as_deref(),
                    ),
                    None => self.write(&channel, idem.as_deref(), |node, me, id, key, at| {
                        node.edit_channel(me, id, ChannelChange::Forge(forge), key, at)
                            .map_err(super::node_error)
                    }),
                }
            }
            Request::SubchannelSubscribe {
                channel: token,
                patterns,
                idem: key,
            } => {
                let id = channel(&token)?;
                let patterns = subscriptions(patterns)?;
                let accepted = self
                    .core()
                    .node
                    .set_subscriptions(me, &id, idem(key.as_deref())?, patterns)
                    .map_err(super::node_error)?;
                result(subscription_out(accepted))
            }
            Request::SubchannelSubscriptions { channel: token } => {
                let id = channel(&token)?;
                let mut core = self.core();
                core.node.members(&id).map_err(super::node_error)?;
                result(subscription_out(core.node.subscriptions(me, &id)))
            }
            _ => unreachable!("request belongs to the subchannel dispatcher"),
        }
    }

    fn edit_subchannel(
        &self,
        channel_token: &str,
        sub_token: &str,
        change: SubChange,
        key: Option<&str>,
    ) -> Result<Value, api::Error> {
        self.write(channel_token, key, |node, me, id, key, at| {
            let sub = message(sub_token)?;
            node.edit_subchannel(me, id, &sub, change, key, at)
                .map_err(super::node_error)
        })
    }
}
