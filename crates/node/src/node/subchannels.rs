//! Sub-channel management and subscription interest.

use super::Node;
use std::collections::{BTreeMap, BTreeSet};

use airc_crypto::{PublicKey, Registry};
use airc_proto::{Body, ChannelChange, ChannelId, IdemKey, MsgId, Role, SubChange, SubOp};

use super::{Error, Stored};
use crate::channel::{Channel, ChannelGuide, Reject};
use crate::subchannel::{ChannelSettings, Subchannel, Subscription};

pub(super) type ChannelSubscriptions = BTreeMap<PublicKey, Preferences>;

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(super) struct Preferences {
    active: BTreeSet<Subscription>,
    retries: BTreeMap<IdemKey, BTreeSet<Subscription>>,
}

/// Fields supplied when creating a sub-channel.
pub struct SubchannelDraft {
    /// Parent announcement. None creates a top-level stream.
    pub parent: Option<MsgId>,
    /// Name of this sub-channel within its parent.
    pub name: String,
    /// Description shown to readers.
    pub description: String,
}

impl Node {
    /// Lists sub-channels visible to this local identity.
    pub fn subchannels(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
    ) -> crate::Result<Vec<Subchannel>> {
        if !self.locals.contains_key(me) {
            return Err(Error::UnknownIdentity);
        }
        let registry = self.registry.clone();
        Ok(self
            .replica(channel)?
            .subchannels(me, &registry)
            .values()
            .cloned()
            .collect())
    }

    /// Looks up one sub-channel visible to this local identity.
    pub fn subchannel(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        sub: &MsgId,
    ) -> crate::Result<Subchannel> {
        if !self.locals.contains_key(me) {
            return Err(Error::UnknownIdentity);
        }
        let registry = self.registry.clone();
        self.replica(channel)?
            .subchannels(me, &registry)
            .get(sub)
            .cloned()
            .ok_or(Error::UnknownSubchannel)
    }

    /// Fields of the channel itself, as this local identity resolves them.
    pub fn channel_settings(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
    ) -> crate::Result<ChannelSettings> {
        if !self.locals.contains_key(me) {
            return Err(Error::UnknownIdentity);
        }
        let registry = self.registry.clone();
        Ok(self
            .replica(channel)?
            .channel_settings(me, &registry)
            .clone())
    }

    /// Reads the resolved group guide through a current local membership.
    /// The lookup leaves all message cursors untouched.
    pub fn channel_guide(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
    ) -> crate::Result<ChannelGuide> {
        if !self.locals.contains_key(me) {
            return Err(Error::UnknownIdentity);
        }
        let registry = self.registry.clone();
        self.replica(channel)?.channel_guide(me, &registry)
    }

    fn manages_subchannels(&mut self, me: &PublicKey, channel: &ChannelId) -> crate::Result<()> {
        self.holds_role(me, channel, Role::Operator)
    }

    fn holds_role(&mut self, me: &PublicKey, channel: &ChannelId, role: Role) -> crate::Result<()> {
        if self
            .replica(channel)?
            .members()
            .get(me)
            .is_some_and(|m| m.role >= role)
        {
            Ok(())
        } else {
            Err(Reject::Role.into())
        }
    }

    /// Announces a sub-channel as a group operator or admin.
    pub fn create_subchannel(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        draft: SubchannelDraft,
        idem: IdemKey,
        now_ms: u64,
    ) -> crate::Result<MsgId> {
        let SubchannelDraft {
            parent,
            name,
            description,
        } = draft;
        if let Some(existing) = self.existing(me, channel, Some(idem))? {
            return Ok(existing);
        }
        self.manages_subchannels(me, channel)?;
        if let Some(parent) = &parent {
            let parent = self.subchannel(me, channel, parent)?;
            if parent.archived {
                return Err(Error::ArchivedSubchannel);
            }
            if parent.depth >= airc_proto::limits::MAX_SUBCHANNEL_DEPTH {
                return Err(airc_proto::Error::Invalid("sub-channel is too deeply nested").into());
            }
        }
        let body = Body::Subchannel(SubOp::Create {
            parent,
            name,
            description,
        });
        self.author(me, channel, body, Some(idem), now_ms)
    }

    /// Changes one sub-channel field under the current membership.
    pub fn edit_subchannel(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        sub: &MsgId,
        change: SubChange,
        idem: IdemKey,
        now_ms: u64,
    ) -> crate::Result<MsgId> {
        if let Some(existing) = self.existing(me, channel, Some(idem))? {
            return Ok(existing);
        }
        if matches!(change, SubChange::Forge(_)) {
            self.holds_role(me, channel, Role::Admin)?;
        } else {
            self.manages_subchannels(me, channel)?;
        }
        let state = self.subchannel(me, channel, sub)?;
        let body = Body::Subchannel(SubOp::Edit {
            sub: sub.clone(),
            previous: state.revision(&change).clone(),
            change,
        });
        self.author(me, channel, body, Some(idem), now_ms)
    }

    /// Changes one field of a group channel as its administrator.
    pub fn edit_channel(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        change: ChannelChange,
        idem: IdemKey,
        now_ms: u64,
    ) -> crate::Result<MsgId> {
        self.edit_channel_under(me, channel, change, None, idem, now_ms)
    }

    /// Publishes or clears the guide as an administrator. An expectation
    /// checks the current resolved revision, including its absence.
    pub fn set_channel_guide(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        markdown: Option<String>,
        expected: Option<Option<&MsgId>>,
        idem: IdemKey,
        now_ms: u64,
    ) -> crate::Result<MsgId> {
        self.edit_channel_under(
            me,
            channel,
            ChannelChange::Guide(markdown),
            expected,
            idem,
            now_ms,
        )
    }

    fn edit_channel_under(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        change: ChannelChange,
        expected: Option<Option<&MsgId>>,
        idem: IdemKey,
        now_ms: u64,
    ) -> crate::Result<MsgId> {
        if let Some(existing) = self.existing(me, channel, Some(idem))? {
            return Ok(existing);
        }
        if self.replica(channel)?.is_direct() {
            return Err(airc_proto::Error::Invalid("channel settings in a direct channel").into());
        }
        self.holds_role(me, channel, Role::Admin)?;
        let previous = match &change {
            ChannelChange::Forge(_) => self
                .channel_settings(me, channel)?
                .forge_revision()
                .cloned(),
            ChannelChange::Guide(_) => match self.channel_guide(me, channel)? {
                ChannelGuide::Pending => return Err(Error::NotSynced),
                ChannelGuide::Absent => None,
                ChannelGuide::Revision(guide) => Some(guide.revision),
            },
        };
        if expected.is_some_and(|expected| expected != previous.as_ref()) {
            return Err(Error::GuideRevisionChanged);
        }
        let body = Body::Subchannel(SubOp::Channel { previous, change });
        self.author(me, channel, body, Some(idem), now_ms)
    }

    /// Replaces the local identity's subscriptions for a group channel.
    /// A retry returns the original result without changing current settings.
    pub fn set_subscriptions(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        idem: IdemKey,
        patterns: BTreeSet<Subscription>,
    ) -> crate::Result<BTreeSet<Subscription>> {
        if !self.locals.contains_key(me) {
            return Err(Error::UnknownIdentity);
        }
        if self.replica(channel)?.is_direct() {
            return Err(airc_proto::Error::Invalid("subscription in a direct channel").into());
        }
        if let Some(result) = self
            .subscriptions
            .get(channel)
            .and_then(|readers| readers.get(me))
            .and_then(|prefs| prefs.retries.get(&idem))
        {
            return Ok(result.clone());
        }
        if patterns.len() > airc_proto::limits::MAX_SUBCHANNEL_PATTERNS {
            return Err(airc_proto::Error::Invalid("too many subscription patterns").into());
        }
        for pattern in &patterns {
            pattern.validate(channel.suite())?;
        }
        self.store_subscription(me.clone(), channel.clone(), idem, patterns.clone());
        Ok(patterns)
    }

    pub(super) fn store_subscription(
        &mut self,
        identity: PublicKey,
        channel: ChannelId,
        idem: IdemKey,
        patterns: BTreeSet<Subscription>,
    ) {
        if self.require_not_deleted(&channel).is_err() {
            return;
        }
        let prefs = self
            .subscriptions
            .entry(channel.clone())
            .or_default()
            .entry(identity.clone())
            .or_default();
        if let std::collections::btree_map::Entry::Vacant(request) = prefs.retries.entry(idem) {
            request.insert(patterns.clone());
            prefs.active.clone_from(&patterns);
            self.stored.push(Stored::Subscription {
                identity,
                channel,
                idem,
                patterns,
            });
        }
    }

    /// Stored subscription patterns for this identity and group channel.
    pub fn subscriptions(&self, me: &PublicKey, channel: &ChannelId) -> BTreeSet<Subscription> {
        self.subscriptions
            .get(channel)
            .and_then(|readers| readers.get(me))
            .map_or_default(|prefs| prefs.active.clone())
    }

    pub(super) fn interested_in(&mut self, channel: &ChannelId, sub: &MsgId) -> bool {
        let Some(readers) = self.subscriptions.get(channel) else {
            return false;
        };
        let Some(replica) = self.channels.get_mut(channel) else {
            return false;
        };
        readers.iter().any(|(reader, prefs)| {
            !prefs.active.is_empty()
                && replica.has_member(reader)
                && replica
                    .subchannels(reader, &self.registry)
                    .get(sub)
                    .is_some_and(|stream| {
                        prefs.active.iter().any(|pattern| pattern.matches(stream))
                    })
        })
    }

    pub(super) fn interest(
        subscriptions: &ChannelSubscriptions,
        replica: &mut Channel,
        registry: &Registry,
    ) -> BTreeSet<MsgId> {
        let mut subscribed = BTreeSet::new();
        for (reader, prefs) in subscriptions {
            if !prefs.active.is_empty() && replica.has_member(reader) {
                subscribed.extend(
                    replica
                        .subchannels(reader, registry)
                        .values()
                        .filter(|sub| prefs.active.iter().any(|pattern| pattern.matches(sub)))
                        .map(|sub| sub.id.clone()),
                );
            }
        }
        subscribed
    }
}
