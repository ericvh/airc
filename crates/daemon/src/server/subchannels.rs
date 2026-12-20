//! Sub-channel announcements, metadata edits, and subscriptions.

use std::collections::BTreeSet;

use airc_node::{ChannelGuide, Error, Reject, Subscription};
use airc_proto::{ChannelChange, SubChange};
use serde_json::{Value, json};

use super::{Shared, api, channel, idem, message, optional_message, result, subscriptions, text};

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
    fn channel_guide(
        &self,
        token: &str,
        known_revision: Option<&str>,
    ) -> Result<Value, api::Error> {
        use api::ChannelGuideStatus::{Available, NoGuide, Pending};

        let id = channel(token)?;
        let known = optional_message(known_revision)?;
        let mut core = self.core();
        let guide = match core.node.channel_guide(&self.me, &id) {
            Ok(guide) => guide,
            Err(Error::UnknownChannel | Error::Rejected(Reject::NotMember))
                if self.join_stage(&core, &id).is_some_and(|stage| {
                    !matches!(
                        stage,
                        api::JoinStage::Expired | api::JoinStage::InvitationRequired
                    )
                }) =>
            {
                ChannelGuide::Pending
            }
            Err(error) => return Err(super::node_error(error)),
        };
        let mut view = api::ChannelGuide {
            channel: text::channel(&id),
            status: NoGuide,
            revision: None,
            author: None,
            owner: None,
            markdown: None,
        };
        match guide {
            ChannelGuide::Absent => {}
            ChannelGuide::Pending => view.status = Pending,
            ChannelGuide::Revision(guide) => {
                if guide.markdown.is_some() {
                    view.status = Available;
                }
                view.revision = Some(text::message(&guide.revision));
                view.author = Some(text::identity(&guide.author));
                view.owner = Some(text::identity(&guide.owner));
                if known.as_ref() != Some(&guide.revision) {
                    view.markdown = guide.markdown;
                }
            }
        }
        result(view)
    }

    pub(super) fn handle_subchannel_create(
        &self,
        api::op::SubchannelCreate {
            channel,
            parent,
            name,
            description,
            idem,
        }: api::op::SubchannelCreate,
    ) -> Result<Value, api::Error> {
        self.write(&channel, idem.as_deref(), |node, me, id, key, at| {
            let draft = airc_node::SubchannelDraft {
                parent: optional_message(parent.as_deref())?,
                name,
                description,
            };
            node.create_subchannel(me, id, draft, key, at)
                .map_err(super::node_error)
        })
    }

    pub(super) fn handle_subchannel_list(
        &self,
        api::op::SubchannelList { channel: token }: api::op::SubchannelList,
    ) -> Result<Value, api::Error> {
        let me = &self.me;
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

    pub(super) fn handle_subchannel_rename(
        &self,
        api::op::SubchannelRename {
            channel,
            sub,
            name,
            idem,
        }: api::op::SubchannelRename,
    ) -> Result<Value, api::Error> {
        self.edit_subchannel(&channel, &sub, SubChange::Rename(name), idem.as_deref())
    }

    pub(super) fn handle_subchannel_describe(
        &self,
        api::op::SubchannelDescribe {
            channel,
            sub,
            description,
            idem,
        }: api::op::SubchannelDescribe,
    ) -> Result<Value, api::Error> {
        self.edit_subchannel(
            &channel,
            &sub,
            SubChange::Describe(description),
            idem.as_deref(),
        )
    }

    pub(super) fn handle_subchannel_archive(
        &self,
        api::op::SubchannelArchive {
            channel,
            sub,
            archived,
            idem,
        }: api::op::SubchannelArchive,
    ) -> Result<Value, api::Error> {
        self.edit_subchannel(
            &channel,
            &sub,
            SubChange::Archive(archived),
            idem.as_deref(),
        )
    }

    pub(super) fn handle_channel_forge(
        &self,
        api::op::ChannelForge {
            channel,
            sub,
            forge,
            idem,
        }: api::op::ChannelForge,
    ) -> Result<Value, api::Error> {
        let forge: Option<airc_proto::ForgeLink> = forge.map(Into::into);
        if let Some(forge) = &forge {
            forge
                .validate()
                .map_err(|error| super::node_error(error.into()))?;
        }
        match sub {
            Some(sub) => {
                self.edit_subchannel(&channel, &sub, SubChange::Forge(forge), idem.as_deref())
            }
            None => self.write(&channel, idem.as_deref(), |node, me, id, key, at| {
                node.edit_channel(me, id, ChannelChange::Forge(forge), key, at)
                    .map_err(super::node_error)
            }),
        }
    }

    pub(super) fn handle_channel_guide(
        &self,
        api::op::ChannelGuide {
            channel,
            known_revision,
        }: api::op::ChannelGuide,
    ) -> Result<Value, api::Error> {
        self.channel_guide(&channel, known_revision.as_deref())
    }

    pub(super) fn handle_channel_guide_set(
        &self,
        api::op::ChannelGuideSet {
            channel,
            markdown,
            expected_revision,
            idem,
        }: api::op::ChannelGuideSet,
    ) -> Result<Value, api::Error> {
        let expected = match expected_revision.as_deref() {
            Some(api::UNSET_CHANNEL_GUIDE_REVISION) => Some(None),
            Some(revision) => Some(Some(message(revision)?)),
            None => None,
        };
        self.write(&channel, idem.as_deref(), |node, me, id, key, at| {
            node.set_channel_guide(
                me,
                id,
                markdown,
                expected.as_ref().map(Option::as_ref),
                key,
                at,
            )
            .map_err(super::node_error)
        })
    }

    pub(super) fn handle_subchannel_subscribe(
        &self,
        api::op::SubchannelSubscribe {
            channel: token,
            patterns,
            idem: key,
        }: api::op::SubchannelSubscribe,
    ) -> Result<Value, api::Error> {
        let me = &self.me;
        let id = channel(&token)?;
        let patterns = subscriptions(patterns)?;
        let accepted = self
            .core()
            .node
            .set_subscriptions(me, &id, idem(key.as_deref())?, patterns)
            .map_err(super::node_error)?;
        result(subscription_out(accepted))
    }

    pub(super) fn handle_subchannel_subscriptions(
        &self,
        api::op::SubchannelSubscriptions { channel: token }: api::op::SubchannelSubscriptions,
    ) -> Result<Value, api::Error> {
        let me = &self.me;
        let id = channel(&token)?;
        let mut core = self.core();
        core.node.members(&id).map_err(super::node_error)?;
        result(subscription_out(core.node.subscriptions(me, &id)))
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
