//! Pull detached owner histories on authenticated endpoint connections.

use std::collections::{BTreeMap, BTreeSet};

use airc_net::{Datagram, PeerId};
use airc_proto::limits;
use airc_proto::owner::{OwnerExchange, OwnerId, OwnerRecordId};

use super::Node;
use crate::OwnerResolution;

const RESPONSES_PER_SYNC: u8 = 8;
const SHARE_WINDOW_MS: u64 = 1_000;
const PULL_TIMEOUT_MS: u64 = 60_000;
const MAX_BUFFERED_BYTES: usize = 2 * limits::MAX_OWNER_TRANSFER_BYTES;

#[derive(Default)]
pub(super) struct Exchanges {
    pulls: BTreeMap<PeerId, PeerWatches>,
    shares: BTreeMap<PeerId, Share>,
}

#[derive(Default)]
struct PeerWatches {
    owners: BTreeMap<OwnerId, Watch>,
    next: usize,
}

struct Watch {
    pull: Pull,
    remaining: u8,
    last_progress_ms: u64,
    offered: Vec<OwnerRecordId>,
}

impl Watch {
    fn request(&mut self, owner: &OwnerId, have: Vec<OwnerRecordId>) -> OwnerExchange {
        match &self.pull {
            Pull::List { after } => {
                self.offered = have.clone();
                OwnerExchange::List {
                    owner: owner.clone(),
                    after: after.clone(),
                    have,
                }
            }
            Pull::Read {
                tip,
                prefix,
                records,
                ..
            } => OwnerExchange::Read {
                owner: owner.clone(),
                tip: tip.clone(),
                offset: read_offset(prefix.as_ref(), records.len()),
            },
        }
    }
}

#[derive(Default)]
struct Share {
    owners: BTreeSet<OwnerId>,
    window_ms: u64,
    responses: u8,
}

impl Exchanges {
    fn follow_response(&mut self, peer: &PeerId, owner: &OwnerId) -> Option<&mut Watch> {
        self.pulls
            .get_mut(peer)?
            .owners
            .get_mut(owner)
            .filter(|watch| watch.remaining > 0)
    }

    pub(super) fn paired(&self, peer: &PeerId) -> bool {
        self.pulls.contains_key(peer) || self.shares.contains_key(peer)
    }

    fn allow_share(&mut self, peer: &PeerId, owner: &OwnerId, now_ms: u64) -> bool {
        let Some(share) = self
            .shares
            .get_mut(peer)
            .filter(|share| share.owners.contains(owner))
        else {
            return false;
        };
        if now_ms.saturating_sub(share.window_ms) >= SHARE_WINDOW_MS {
            share.window_ms = now_ms;
            share.responses = 0;
        }
        if share.responses >= RESPONSES_PER_SYNC {
            return false;
        }
        share.responses += 1;
        true
    }

    fn buffered_bytes(&self) -> usize {
        self.pulls
            .values()
            .flat_map(|peer| peer.owners.values())
            .map(|watch| match &watch.pull {
                Pull::List { .. } => 0,
                Pull::Read { bytes, .. } => *bytes,
            })
            .sum()
    }

    pub(super) fn expire(&mut self, now_ms: u64) {
        for watch in self
            .pulls
            .values_mut()
            .flat_map(|peer| peer.owners.values_mut())
        {
            if now_ms.saturating_sub(watch.last_progress_ms) >= PULL_TIMEOUT_MS {
                watch.pull = Pull::List { after: None };
                watch.remaining = 0;
            }
        }
    }
}

enum Pull {
    List {
        after: Option<OwnerRecordId>,
    },
    Read {
        tip: OwnerRecordId,
        prefix: Option<Prefix>,
        records: Vec<Vec<u8>>,
        bytes: usize,
    },
}

struct Prefix {
    id: OwnerRecordId,
    length: u32,
}

fn read_offset(prefix: Option<&Prefix>, received: usize) -> u32 {
    prefix.map_or(0, |prefix| prefix.length) + received as u32
}

impl Node {
    /// Requests updates for an already pinned owner at an authenticated peer
    /// endpoint. The driver must register the route again after restart.
    pub fn watch_owner_at(&mut self, endpoint: PeerId, owner: OwnerId) -> crate::Result<()> {
        if matches!(self.owner_contact(&owner), OwnerResolution::Unknown) {
            return Err(airc_proto::Error::Invalid("owner enrollment is not pinned").into());
        }
        self.owner_exchanges
            .pulls
            .entry(endpoint)
            .or_default()
            .owners
            .entry(owner)
            .or_insert(Watch {
                pull: Pull::List { after: None },
                remaining: 0,
                last_progress_ms: 0,
                offered: Vec::new(),
            });
        Ok(())
    }

    /// Offers a locally held owner's signed history to one authenticated
    /// endpoint. The driver must register the permission again after restart.
    pub fn share_owner_with(&mut self, endpoint: PeerId, owner: OwnerId) -> crate::Result<()> {
        if !self.holds_owner_signer(&owner) {
            return Err(airc_proto::Error::Invalid("owner has no local signing key").into());
        }
        self.owner_exchanges
            .shares
            .entry(endpoint)
            .or_default()
            .owners
            .insert(owner);
        Ok(())
    }

    /// Requests updates from a watched endpoint without sending channel summaries.
    pub fn sync_owner_contact(&mut self, peer: &PeerId, now_ms: u64) -> crate::Result<()> {
        self.owner_exchanges.expire(now_ms);
        let Some(watches) = self.owner_exchanges.pulls.get_mut(peer) else {
            return Ok(());
        };
        let owners: Vec<_> = watches.owners.keys().cloned().collect();
        let count = owners.len().min(usize::from(RESPONSES_PER_SYNC));
        for owner in owners.iter().cycle().skip(watches.next).take(count) {
            let watch = watches.owners.get_mut(owner).expect("watch is registered");
            let bytes = watch
                .request(owner, self.contacts.preferred_prefixes(owner))
                .to_bytes()?;
            if matches!(watch.pull, Pull::List { .. }) {
                watch.last_progress_ms = now_ms;
            }
            watch.remaining = RESPONSES_PER_SYNC;
            self.outbox.push(Datagram {
                from: self.peer.clone(),
                to: peer.clone(),
                bytes,
            });
        }
        watches.next = (watches.next + count) % owners.len();
        Ok(())
    }

    fn send_owner_frame(&mut self, peer: &PeerId, frame: OwnerExchange) {
        if let Ok(bytes) = frame.to_bytes() {
            self.outbox.push(Datagram {
                from: self.peer.clone(),
                to: peer.clone(),
                bytes,
            });
        }
    }

    pub(super) fn on_owner_exchange(&mut self, peer: &PeerId, frame: OwnerExchange, now_ms: u64) {
        self.owner_exchanges.expire(now_ms);
        let response = match frame {
            OwnerExchange::List { owner, after, have } => {
                if !self.owner_exchanges.allow_share(peer, &owner, now_ms) {
                    return;
                }
                let Some(listed) = self.local_owner_listing(owner, after, have) else {
                    return;
                };
                listed
            }
            OwnerExchange::Read { owner, tip, offset } => {
                if !self.owner_exchanges.allow_share(peer, &owner, now_ms) {
                    return;
                }
                let Some(path) = self.local_owner_records(&owner, &tip) else {
                    return;
                };
                let remaining = path
                    .and_then(|records| records.get(offset as usize..))
                    .unwrap_or_default();
                let count = remaining.len().min(limits::MAX_OWNER_PAGE_RECORDS);
                OwnerExchange::Page {
                    owner,
                    tip,
                    offset,
                    last: count == remaining.len(),
                    records: remaining[..count].to_vec(),
                }
            }
            OwnerExchange::Tip {
                owner,
                after,
                tip,
                shared,
            } => {
                let Some(watch) = self.owner_exchanges.follow_response(peer, &owner) else {
                    return;
                };
                if !matches!(&watch.pull, Pull::List { after: pending } if *pending == after) {
                    return;
                }
                if shared
                    .as_ref()
                    .is_some_and(|prefix| !watch.offered.contains(prefix))
                {
                    return;
                }
                let Some(tip) = tip else {
                    watch.pull = Pull::List { after: None };
                    watch.remaining = 0;
                    return;
                };
                if after.is_some_and(|after| tip <= after) {
                    return;
                }
                let prefix = shared.and_then(|id| {
                    let length = self.contacts.known_prefix(&owner, &id)?.len();
                    u32::try_from(length + limits::MAX_OWNER_TRANSFER_RECORDS).ok()?;
                    Some(Prefix {
                        id,
                        length: length as u32,
                    })
                });
                watch.pull = if self.contacts.holds_tip(&owner, &tip) {
                    Pull::List { after: Some(tip) }
                } else {
                    Pull::Read {
                        tip,
                        prefix,
                        records: Vec::new(),
                        bytes: 0,
                    }
                };
                watch.last_progress_ms = now_ms;
                watch.remaining -= 1;
                if watch.remaining == 0 {
                    return;
                }
                watch.request(&owner, self.contacts.preferred_prefixes(&owner))
            }
            OwnerExchange::Page {
                owner,
                tip,
                offset,
                last,
                records,
            } => {
                let buffered = self.owner_exchanges.buffered_bytes();
                let Some(watch) = self.owner_exchanges.follow_response(peer, &owner) else {
                    return;
                };
                let pull = &mut watch.pull;
                let Pull::Read {
                    tip: pending,
                    prefix,
                    records: held,
                    bytes,
                } = pull
                else {
                    return;
                };
                if *pending != tip || read_offset(prefix.as_ref(), held.len()) != offset {
                    return;
                }
                let additional = records.iter().map(Vec::len).sum::<usize>();
                let size = *bytes + additional;
                let mut complete = None;
                if records.is_empty()
                    || size > limits::MAX_OWNER_TRANSFER_BYTES
                    || held.len() + records.len() > limits::MAX_OWNER_TRANSFER_RECORDS
                    || buffered + additional > MAX_BUFFERED_BYTES
                {
                    *pull = Pull::List {
                        after: Some(tip.clone()),
                    };
                } else {
                    held.extend(records);
                    *bytes = size;
                    watch.last_progress_ms = now_ms;
                    if last {
                        complete = Some((prefix.take(), std::mem::take(held)));
                        *pull = Pull::List {
                            after: Some(tip.clone()),
                        };
                    }
                }
                watch.remaining -= 1;
                if let Some((prefix, mut records)) = complete {
                    if let Some(prefix) = prefix {
                        let Some(known) = self.contacts.known_prefix(&owner, &prefix.id) else {
                            return;
                        };
                        let mut combined = Vec::with_capacity(known.len() + records.len());
                        combined.extend_from_slice(known);
                        combined.append(&mut records);
                        records = combined;
                    }
                    let _ = self.learn_owner_path(&owner, &tip, records);
                }
                // A finished proof may be the best prefix for the next tip.
                let Some(watch) = self.owner_exchanges.follow_response(peer, &owner) else {
                    return;
                };
                watch.request(&owner, self.contacts.preferred_prefixes(&owner))
            }
        };
        self.send_owner_frame(peer, response);
    }
}
