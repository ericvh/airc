//! Read-only inbox snapshots and identity-scoped change waits.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::future::pending;
use std::hash::{BuildHasher, Hash, Hasher};

use airc_crypto::PublicKey;
use airc_node::{Item, ReadableStream, Stored};
use airc_proto::{Body, ChannelId, MsgId};
use serde_json::Value;
use tokio::time::Instant;

use super::connection::admission_ended;
use super::mutes::ChannelMutes;
use super::reading::interleave;
use super::waiting::{self, Wait};
use super::{Core, Request, Shared, api, page_limit, result, text};

const REVISION_PREFIX: &str = "inbox:v1.";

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
    pub(super) async fn handle_inbox(&self, request: Request) -> Result<Value, api::Error> {
        match request {
            Request::InboxRead { limit } => self.inbox_read(page_limit(limit)?),
            Request::InboxWait { revision, wait_ms } => {
                let revision = revision
                    .strip_prefix(REVISION_PREFIX)
                    .filter(|value| {
                        value.len() == 16 && value.bytes().all(|b| b.is_ascii_hexdigit())
                    })
                    .and_then(|value| u64::from_str_radix(value, 16).ok())
                    .ok_or_else(|| api::Error::argument("inbox revision"))?;
                self.inbox_wait(revision, wait_ms).await
            }
            _ => unreachable!(),
        }
    }

    /// Wakes inbox observers when readability or an ignore can change their
    /// view without changing the raw addressed positions.
    pub(super) fn invalidate_inboxes(
        &self,
        core: &Core,
        stored: &[Stored],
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
            let histories: BTreeSet<_> = stored
                .iter()
                .filter_map(|record| match record {
                    Stored::OwnerHistory { owner, .. } => Some(owner),
                    _ => None,
                })
                .collect();
            if !histories.is_empty() {
                readers.extend(core.saved.ignores.iter().filter_map(|(key, rules)| {
                    let changed = rules.iter().any(|rule| match rule {
                        api::IgnoreScope::Owner { owner } => {
                            text::parse_owner(owner).is_some_and(|owner| histories.contains(&owner))
                        }
                        _ => false,
                    });
                    if changed {
                        text::parse_identity(key)
                    } else {
                        None
                    }
                }));
            }
        }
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
            } => Err(api::Error::new("unknown_identity", "this daemon holds no active helper with that identity")),
        }
    }
}
