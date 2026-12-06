//! Checkpoint replica indexes and replay only subsequent journal records.

use std::collections::{BTreeMap, BTreeSet};

use airc_crypto::PublicKey;
use airc_proto::{ChannelId, IdemKey, MsgId, decode_strict, encode};
use serde::{Deserialize, Serialize};

use super::{Node, subchannels::ChannelSubscriptions};
use crate::channel::{Channel, Retention};

const VERSION: u8 = 2;

#[derive(Serialize, Deserialize)]
struct Checkpoint<Channels, Cursors, Renewing, Subscriptions, RetentionRetries> {
    version: u8,
    mailbox: bool,
    channels: Channels,
    cursors: Cursors,
    renewing: Renewing,
    subscriptions: Subscriptions,
    retention_retries: RetentionRetries,
}

type Snapshot = Checkpoint<
    BTreeMap<ChannelId, Channel>,
    BTreeMap<(PublicKey, ChannelId, Option<MsgId>), u64>,
    BTreeSet<(PublicKey, ChannelId, MsgId)>,
    BTreeMap<ChannelId, ChannelSubscriptions>,
    BTreeMap<(ChannelId, IdemKey), Retention>,
>;

impl Node {
    /// Encodes replica indexes and signed envelopes, excluding local secret keys,
    /// decrypted bodies, and transient network state.
    pub fn checkpoint(&self) -> crate::Result<Vec<u8>> {
        Ok(encode(&Checkpoint {
            version: VERSION,
            mailbox: self.mailbox,
            channels: &self.channels,
            cursors: &self.cursors,
            renewing: &self.renewing,
            subscriptions: &self.subscriptions,
            retention_retries: &self.retention_retries,
        })?)
    }

    /// Loads this node's trusted local checkpoint after adding its identities
    /// and before restoring records appended since the checkpoint.
    pub fn restore_checkpoint(&mut self, bytes: &[u8]) -> crate::Result<()> {
        if bytes.first() != Some(&VERSION) {
            return Err(airc_proto::Error::Invalid("incompatible replica checkpoint").into());
        }
        let snapshot: Snapshot = decode_strict(bytes)?;
        if snapshot.mailbox != self.mailbox {
            return Err(airc_proto::Error::Invalid("incompatible replica checkpoint").into());
        }
        self.channels.extend(snapshot.channels);
        self.cursors = snapshot.cursors;
        self.renewing = snapshot.renewing;
        self.subscriptions = snapshot.subscriptions;
        self.retention_retries = snapshot.retention_retries;
        for replica in self.channels.values_mut() {
            replica.restore_keys(&self.kem_secrets, &self.registry);
        }
        Ok(())
    }
}
