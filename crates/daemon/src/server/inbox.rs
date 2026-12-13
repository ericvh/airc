//! Read-only inbox snapshots and identity-scoped change waits.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::future::pending;
use std::hash::{BuildHasher, Hash, Hasher};

use airc_crypto::PublicKey;
use airc_node::{Item, ReadableStream, Stored};
use airc_proto::{Body, ChannelId, MsgId};
use serde_json::Value;
use tokio::time::Instant;

mod arrival;
pub(super) use arrival::Arrivals;

use super::connection::admission_ended;
use super::mutes::ChannelMutes;
use super::reading::interleave;
use super::waiting::{self, Wait};
use super::{Core, Shared, api, page_limit, result, text};

const REVISION_PREFIX: &str = "inbox:v1.";

/// Owner history affects ignore rules even when no addressed position moves.
/// Retain just the owner IDs across journal batches until the next flush.
#[derive(Default)]
pub(super) struct OwnerChanges(BTreeSet<airc_proto::owner::OwnerId>);

impl OwnerChanges {
    pub(super) fn record(&mut self, stored: &[Stored]) {
        self.0
            .extend(stored.iter().filter_map(|record| match record {
                Stored::OwnerHistory { owner, .. } => Some(owner.clone()),
                _ => None,
            }));
    }

    fn drain_into(&mut self, saved: &super::Saved, readers: &mut BTreeSet<PublicKey>) {
        if self.0.is_empty() {
            return;
        }
        for (key, rules) in &saved.ignores {
            if rules.iter().any(|rule| {
                matches!(rule, api::IgnoreScope::Owner { owner }
                if text::parse_owner(owner).is_some_and(|id| self.0.contains(&id)))
            }) && let Some(reader) = text::parse_identity(key)
            {
                readers.insert(reader);
            }
        }
        self.0.clear();
    }
}

struct InboxChannel {
    id: ChannelId,
    subchannels: Vec<MsgId>,
}

impl InboxChannel {
    fn streams(&self) -> impl Iterator<Item = Option<&MsgId>> {
        std::iter::once(None).chain(self.subchannels.iter().map(Some))
    }
}

fn reference(channel: &str, item: &Item) -> api::InboxEntry {
    let origin = match &item.body {
        Body::SubMention { sub, source, .. } => Some(api::InboxOrigin {
            sub: text::message(sub),
            message: text::message(source),
        }),
        _ => None,
    };
    api::InboxEntry {
        channel: channel.to_owned(),
        message: text::message(&item.id),
        position: item.position,
        sub: item.envelope.sub.as_ref().map(text::message),
        origin,
    }
}

impl Shared {
    pub(super) async fn handle_inbox_read(
        &self,
        api::op::InboxRead { limit }: api::op::InboxRead,
    ) -> Result<Value, api::Error> {
        self.inbox_read(page_limit(limit)?)
    }

    pub(super) async fn handle_inbox_arrival(
        &self,
        api::op::InboxArrival { channel, author }: api::op::InboxArrival,
    ) -> Result<Value, api::Error> {
        self.inbox_arrival(&channel, &author)
    }

    pub(super) async fn handle_inbox_wait(
        &self,
        api::op::InboxWait { revision, wait_ms }: api::op::InboxWait,
    ) -> Result<Value, api::Error> {
        let revision = revision
            .strip_prefix(REVISION_PREFIX)
            .filter(|value| value.len() == 16 && value.bytes().all(|b| b.is_ascii_hexdigit()))
            .and_then(|value| u64::from_str_radix(value, 16).ok())
            .ok_or_else(|| api::Error::argument("inbox revision"))?;
        self.inbox_wait(revision, wait_ms).await
    }

    /// Wakes inbox observers when readability or an ignore can change their
    /// view without changing the raw addressed positions.
    pub(super) fn invalidate_inboxes(
        &self,
        core: &mut Core,
        streams: &BTreeSet<ReadableStream>,
        invalidated: &BTreeSet<ChannelId>,
        addressed: &BTreeSet<PublicKey>,
        mut readers: BTreeSet<PublicKey>,
    ) {
        if !invalidated.is_empty() {
            readers.insert(self.main.clone());
            readers.extend(
                core.subs
                    .iter()
                    .filter(|(_, held)| invalidated.contains(&held.channel))
                    .map(|(key, _)| key.clone()),
            );
        }
        if !core.saved.ignores.is_empty() {
            for stream in streams {
                if let Some(rules) = core.saved.ignores.get(&text::identity(&stream.reader)) {
                    let channel = text::channel(&stream.channel);
                    if rules.iter().any(|rule| {
                        matches!(rule, api::IgnoreScope::Message { channel: ignored, .. } if ignored == &channel)
                    }) {
                        readers.insert(stream.reader.clone());
                    }
                }
            }
        }
        core.owner_changes.drain_into(&core.saved, &mut readers);
        if !readers.is_empty() {
            self.publish_inboxes(readers.into_iter().filter(|key| !addressed.contains(key)));
        }
    }

    fn inbox_channels(
        &self,
        core: &mut Core,
        mutes: &BTreeMap<ChannelId, ChannelMutes>,
    ) -> Result<Vec<InboxChannel>, api::Error> {
        if self.me != self.main {
            self.active_helper(core)?;
        }
        Ok(self
            .scoped_channels(core)?
            .into_iter()
            .filter_map(|id| {
                let mute = mutes.get(&id);
                if mute.is_some_and(ChannelMutes::mutes_channel) {
                    return None;
                }
                let mut subchannels = core
                    .node
                    .addressed_subchannels(&self.me, &id)
                    .unwrap_or_default();
                subchannels.retain(|sub| !mute.is_some_and(|rules| rules.mutes_subchannel(sub)));
                Some(InboxChannel { id, subchannels })
            })
            .collect())
    }

    fn inbox_revision(
        &self,
        core: &mut Core,
        channels: &[InboxChannel],
        mutes: &BTreeMap<ChannelId, ChannelMutes>,
    ) -> u64 {
        let mut hash = self.inbox_revisions.build_hasher();
        self.me.hash(&mut hash);
        for channel in channels {
            let ignores = self.channel_ignores(core, &channel.id);
            for sub in channel.streams() {
                // A tagged stream is either included or skipped as a whole.
                // A main-stream notice can point into a muted sub-channel.
                let mute = mutes.get(&channel.id).filter(|_| sub.is_none());
                let marker = if ignores.is_empty() && mute.is_none() {
                    core.node
                        .unread_addressed_revision_in(&self.me, &channel.id, sub)
                        .ok()
                        .flatten()
                } else {
                    #[expect(
                        clippy::disallowed_types,
                        reason = "matches the node's process-local fingerprint before computing a revision"
                    )]
                    let mut filtered = std::hash::DefaultHasher::new();
                    let mut found = false;
                    self.visit_addressed(
                        core,
                        &channel.id,
                        sub,
                        &ignores,
                        usize::MAX,
                        |_, item| {
                            if mute.is_some_and(|mute| mute.mutes_item(item)) {
                                return false;
                            }
                            found = true;
                            (item.position, &item.id).hash(&mut filtered);
                            true
                        },
                    );
                    found.then(|| filtered.finish())
                };
                if let Some(marker) = marker {
                    channel.id.hash(&mut hash);
                    sub.hash(&mut hash);
                    marker.hash(&mut hash);
                }
            }
        }
        hash.finish()
    }

    fn inbox_read(&self, limit: usize) -> Result<Value, api::Error> {
        let mut core = self.core();
        let mutes = self.inbox_mutes(&core);
        let channels = self.inbox_channels(&mut core, &mutes)?;
        let revision = self.inbox_revision(&mut core, &channels, &mutes);
        let mut found = Vec::new();
        for channel in &channels {
            let ignores = self.channel_ignores(&core, &channel.id);
            let token = text::channel(&channel.id);
            let mut streams = Vec::new();
            for sub in channel.streams() {
                let mute = mutes.get(&channel.id).filter(|_| sub.is_none());
                let mut items = VecDeque::new();
                self.visit_addressed(
                    &mut core,
                    &channel.id,
                    sub,
                    &ignores,
                    limit + 1,
                    |_, item| {
                        if mute.is_some_and(|mute| mute.mutes_item(item)) {
                            return false;
                        }
                        items.push_back(reference(&token, item));
                        true
                    },
                );
                streams.push(items);
            }
            found.push(interleave(streams, limit + 1).into());
        }
        let mut items = interleave(found, limit + 1);
        let more = items.len() > limit;
        items.truncate(limit);
        result(api::Inbox {
            revision: format!("{REVISION_PREFIX}{revision:016x}"),
            items,
            more,
        })
    }

    async fn inbox_wait(&self, after: u64, wait_ms: u64) -> Result<Value, api::Error> {
        let admission = if self.me == self.main {
            None
        } else {
            Some(self.active_helper(&mut self.core())?.admission.subscribe())
        };
        let deadline = waiting::deadline(wait_ms);
        let changes = self
            .inbox_watches
            .lock()
            .expect("inbox watches")
            .subscribe(self.me.clone());
        tokio::select! {
            outcome = waiting::until(changes, || {
                let mut core = self.core();
                let mutes = self.inbox_mutes(&core);
                let channels = self.inbox_channels(&mut core, &mutes)?;
                let revision = self.inbox_revision(&mut core, &channels, &mutes);
                let changed = revision != after;
                if changed || Instant::now() >= deadline {
                    return result(api::InboxChange {
                        revision: format!("{REVISION_PREFIX}{revision:016x}"),
                        changed,
                    }).map(Wait::Ready);
                }
                Ok(Wait::Until(deadline))
            }) => outcome,
            () = async {
                if let Some(admission) = admission {
                    admission_ended(admission).await;
                } else {
                    pending::<()>().await;
                }
            } => Err(api::Error::new(api::code::UNKNOWN_IDENTITY, "this daemon holds no active helper with that identity")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::{Saved, web};
    use crate::state::{Journal, Paths};
    use airc_crypto::{Digest, SuiteId};
    use airc_proto::owner::{OwnerId, OwnerRecordId};

    #[test]
    fn owner_ignore_wakes_once_when_web_commits_before_flush() {
        let dir = tempfile::tempdir().unwrap();
        let (mut journal, _) = Journal::open(&Paths::at(dir.path())).unwrap();
        let owner = |n| OwnerId(OwnerRecordId(Digest::new(SuiteId(1), vec![n; 32])));
        let mut saved = Saved::default();
        let mut watches = waiting::Watches::default();
        let mut subscribe = |n| {
            let reader = PublicKey::new(SuiteId(1), vec![n; 32]);
            saved.ignores.insert(
                text::identity(&reader),
                BTreeSet::from([api::IgnoreScope::Owner {
                    owner: text::owner(&owner(n)),
                }]),
            );
            watches.subscribe(reader)
        };
        let affected = subscribe(1);
        let unaffected = subscribe(2);

        let mut changes = OwnerChanges::default();
        let records = [Stored::OwnerHistory {
            owner: owner(1),
            records: Vec::new(),
        }];
        changes.record(&records);
        web::State::default().store(&mut journal, &records).unwrap();
        for _ in 0..2 {
            // The browser transaction already drained the node's records.
            changes.record(&[]);
            let mut readers = BTreeSet::new();
            changes.drain_into(&saved, &mut readers);
            watches.publish(readers);
            assert_eq!(*affected.borrow(), 1);
            assert_eq!(*unaffected.borrow(), 0);
        }
    }
}
