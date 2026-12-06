use airc_crypto::PublicKey;
use serde::{Deserialize, Serialize};

use crate::encoding::{decode_strict, encode};
use crate::{ChannelId, Envelope, Error, MsgId, Result, Signed, TransportBinding};

/// Version of the peer-to-peer message format. It is the first byte of every
/// datagram.
pub const WIRE_VERSION: u8 = 1;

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

impl Wire {
    /// Encodes the message as a datagram: the version byte, then the
    /// canonical encoding.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut bytes = vec![WIRE_VERSION];
        bytes.extend(encode(self)?);
        Ok(bytes)
    }

    /// Decodes a datagram. A datagram of another version is refused, so a
    /// later format can be told apart from a malformed message.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        match bytes.split_first() {
            Some((&WIRE_VERSION, rest)) => decode_strict(rest),
            Some(_) => Err(Error::Invalid("unsupported wire version")),
            None => Err(Error::Invalid("empty datagram")),
        }
    }
}
