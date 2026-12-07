//! Checkpoint replica indexes and replay only subsequent journal records.
//!
//! A checkpoint has two parts: the replica state without envelopes, encoded
//! as one value, and one row per held entry. The rows change only when
//! entries do, so a store that keeps them by key writes each entry once.

use std::collections::{BTreeMap, BTreeSet};

use airc_crypto::PublicKey;
use airc_proto::{ChannelId, IdemKey, MsgId, decode_strict, encode};
use serde::{Deserialize, Serialize};

use super::{
    Node,
    contacts::{Contacts, SavedContacts},
    subchannels::ChannelSubscriptions,
};
use crate::channel::{Channel, Retention, decode_row, row_key, version_3};

const VERSION_WITH_ROWS: u8 = 4;
const VERSION: u8 = 5;

/// Saved replica state of a node, from [`Node::checkpoint`] or
/// [`Node::checkpoint_changes`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Checkpoint {
    /// Replica indexes, cursors, and local policies; no envelopes.
    pub state: Vec<u8>,
    /// Rows of held entries, by key.
    pub rows: BTreeMap<Vec<u8>, Vec<u8>>,
    /// Keys of rows that no longer exist. Applied before `rows`.
    pub removed: BTreeSet<Vec<u8>>,
}

impl Checkpoint {
    /// Converts a version 3 checkpoint to the version 4 state and row layout.
    pub fn upgrade(value: &[u8]) -> crate::Result<Self> {
        if value.first() != Some(&3) {
            return Err(airc_proto::Error::Invalid("not a version 3 replica checkpoint").into());
        }
        let mut snapshot: Snapshot = version_3(|| decode_strict(value))?;
        snapshot.version = VERSION_WITH_ROWS;
        let mut rows = BTreeMap::new();
        for replica in snapshot.channels.values() {
            rows.extend(replica.rows(true)?);
        }
        Ok(Self {
            state: encode(&snapshot)?,
            rows,
            removed: BTreeSet::new(),
        })
    }
}

#[derive(Serialize, Deserialize)]
struct State<Channels, Cursors, Renewing, Subscriptions, RetentionRetries> {
    version: u8,
    mailbox: bool,
    channels: Channels,
    cursors: Cursors,
    renewing: Renewing,
    subscriptions: Subscriptions,
    retention_retries: RetentionRetries,
}

type Snapshot = State<
    BTreeMap<ChannelId, Channel>,
    BTreeMap<(PublicKey, ChannelId, Option<MsgId>), u64>,
    BTreeSet<(PublicKey, ChannelId, MsgId)>,
    BTreeMap<ChannelId, ChannelSubscriptions>,
    BTreeMap<(ChannelId, IdemKey), Retention>,
>;

fn decode_checkpoint_state(state: &[u8]) -> crate::Result<(Snapshot, SavedContacts)> {
    match state.first().copied() {
        Some(VERSION_WITH_ROWS) => Ok((decode_strict(state)?, SavedContacts::new())),
        Some(VERSION) => Ok(decode_strict(state)?),
        _ => Err(airc_proto::Error::Invalid("incompatible replica checkpoint").into()),
    }
}

impl Node {
    /// Encodes replica indexes and every held signed envelope, excluding
    /// local secret keys, decrypted bodies, and transient network state.
    pub fn checkpoint(&self) -> crate::Result<Checkpoint> {
        self.encode_checkpoint(true)
    }

    /// As [`Node::checkpoint`], with only the rows that changed since
    /// [`Node::checkpoint_written`] was last called, and the keys of rows
    /// removed since then. Applied to the store that holds the earlier
    /// checkpoint, it gives the same result as [`Node::checkpoint`].
    pub fn checkpoint_changes(&self) -> crate::Result<Checkpoint> {
        self.encode_checkpoint(false)
    }

    /// Records that the last [`Node::checkpoint_changes`] is stored.
    pub fn checkpoint_written(&mut self) {
        for replica in self.channels.values_mut() {
            replica.saved();
        }
        self.removed_rows.clear();
    }

    /// The one value checkpoint version 3 wrote for this node. For tests of
    /// [`Checkpoint::upgrade`]: nothing else writes that version.
    #[doc(hidden)]
    pub fn checkpoint_version_3(&self) -> crate::Result<Vec<u8>> {
        Ok(version_3(|| {
            encode(&State {
                version: 3,
                mailbox: self.mailbox,
                channels: &self.channels,
                cursors: &self.cursors,
                renewing: &self.renewing,
                subscriptions: &self.subscriptions,
                retention_retries: &self.retention_retries,
            })
        })?)
    }

    fn encode_checkpoint(&self, all: bool) -> crate::Result<Checkpoint> {
        let snapshot = State {
            version: VERSION,
            mailbox: self.mailbox,
            channels: &self.channels,
            cursors: &self.cursors,
            renewing: &self.renewing,
            subscriptions: &self.subscriptions,
            retention_retries: &self.retention_retries,
        };
        let state = encode(&(snapshot, self.contacts.snapshot()))?;
        let mut rows = BTreeMap::new();
        for replica in self.channels.values() {
            rows.extend(replica.rows(all)?);
        }
        let removed = if all {
            BTreeSet::new()
        } else {
            self.removed_rows
                .iter()
                .map(row_key)
                .collect::<airc_proto::Result<_>>()?
        };
        Ok(Checkpoint {
            state,
            rows,
            removed,
        })
    }

    /// Restores only the pinned histories in trusted local checkpoint state.
    /// A caller doing a local authority check needs neither entry rows nor
    /// decryption keys. Subsequent owner history records can be replayed
    /// through `restore`.
    pub fn restore_owner_checkpoint(&mut self, state: &[u8]) -> crate::Result<()> {
        let (_, owners) = decode_checkpoint_state(state)?;
        self.contacts = Contacts::restore(owners, &self.registry)?;
        self.refresh_contact_bindings();
        Ok(())
    }

    /// Loads this node's trusted local checkpoint after adding its identities
    /// and before restoring records appended since the checkpoint.
    pub fn restore_checkpoint(&mut self, checkpoint: &Checkpoint) -> crate::Result<()> {
        let incompatible = || airc_proto::Error::Invalid("incompatible replica checkpoint");
        if !checkpoint.removed.is_empty() {
            return Err(incompatible().into());
        }
        let (mut snapshot, owners) = decode_checkpoint_state(&checkpoint.state)?;
        if snapshot.mailbox != self.mailbox {
            return Err(incompatible().into());
        }
        let contacts = Contacts::restore(owners, &self.registry)?;
        for (key, value) in &checkpoint.rows {
            let (id, entry) = decode_row(key, value)?;
            let replica = snapshot
                .channels
                .get_mut(&entry.envelope.channel)
                .ok_or_else(incompatible)?;
            replica.restore_entry(id, entry);
        }
        self.channels.extend(snapshot.channels);
        self.cursors = snapshot.cursors;
        self.renewing = snapshot.renewing;
        self.subscriptions = snapshot.subscriptions;
        self.retention_retries = snapshot.retention_retries;
        self.contacts = contacts;
        self.owner_exchanges = super::owner_exchange::Exchanges::default();
        self.refresh_contact_bindings();
        for replica in self.channels.values_mut() {
            replica.restore_keys(&self.kem_secrets, &self.registry);
        }
        Ok(())
    }
}
