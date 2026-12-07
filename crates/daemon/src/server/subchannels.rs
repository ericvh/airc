//! Sub-channel announcements, metadata edits, and subscriptions.

use std::collections::BTreeSet;

use airc_node::Subscription;
use airc_proto::SubChange;
use serde_json::{Value, json};

use super::{Request, Shared, api, channel, idem, message, now, result, text};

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
                channel: token,
                parent,
                name,
                description,
                idem: key,
            } => {
                let id = channel(&token)?;
                let parent = parent.as_deref().map(message).transpose()?;
                let written = self.core().node.create_subchannel(
                    me,
                    &id,
                    airc_node::SubchannelDraft {
                        parent,
                        name,
                        description,
                    },
                    idem(key.as_deref())?,
                    now(),
                )?;
                Self::written(&written, &id)
            }
            Request::SubchannelList { channel: token } => {
                let id = channel(&token)?;
                let subchannels: Vec<_> = self
                    .core()
                    .node
                    .subchannels(me, &id)?
                    .into_iter()
                    .map(|sub| api::Subchannel {
                        id: text::message(&sub.id),
                        parent: sub.parent.as_ref().map(text::message),
                        name: sub.name,
                        path: sub.path,
                        description: sub.description,
                        archived: sub.archived,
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
            Request::SubchannelSubscribe {
                channel: token,
                patterns,
                idem: key,
            } => {
                let id = channel(&token)?;
                let patterns = patterns
                    .into_iter()
                    .map(|pattern| {
                        if pattern.starts_with("msg:") {
                            message(&pattern).map(Subscription::Exact)
                        } else {
                            Ok(Subscription::Pattern(pattern))
                        }
                    })
                    .collect::<Result<_, _>>()?;
                let accepted =
                    self.core()
                        .node
                        .set_subscriptions(me, &id, idem(key.as_deref())?, patterns)?;
                result(subscription_out(accepted))
            }
            Request::SubchannelSubscriptions { channel: token } => {
                let id = channel(&token)?;
                let mut core = self.core();
                core.node.members(&id)?;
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
        let id = channel(channel_token)?;
        let sub = message(sub_token)?;
        let written =
            self.core()
                .node
                .edit_subchannel(&self.me, &id, &sub, change, idem(key)?, now())?;
        Self::written(&written, &id)
    }
}
