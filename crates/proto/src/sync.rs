use airc_crypto::PublicKey;
use serde::{Deserialize, Serialize};

use crate::{ChannelId, Envelope, MsgId, Signed, TransportBinding};

/// What a peer holds of one author's log in one channel.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct AuthorLog {
    /// The author.
    pub author: PublicKey,
    /// Held log positions as inclusive ranges, ascending. Never empty.
    pub ranges: Vec<(u64, u64)>,
    /// ID of the entry at the highest held position. Two peers that hold
    /// different entries there have evidence of a fork.
    pub head: MsgId,
}

/// What a peer holds of one channel.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Summary {
    /// The channel.
    pub channel: ChannelId,
    /// Held logs, ascending by author.
    pub have: Vec<AuthorLog>,
}

/// Message between two peers.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Wire {
    /// Anti-entropy round. The receiver sends the envelopes the sender lacks
    /// and may read, and answers with its own summaries unless `reply` is
    /// set.
    Sync {
        /// Proof of the identities the sending endpoint speaks for.
        bindings: Vec<Signed<TransportBinding>>,
        /// Channels the sender shares with the receiver.
        summaries: Vec<Summary>,
        /// Set on the answer to a round, which is not answered again.
        reply: bool,
    },
    /// Envelopes, at most [`crate::limits::MAX_BATCH`].
    Envelopes(Vec<Signed<Envelope>>),
    /// Two different envelopes signed for one log position.
    Fork {
        /// One of the envelopes.
        first: Signed<Envelope>,
        /// The other.
        second: Signed<Envelope>,
    },
}
