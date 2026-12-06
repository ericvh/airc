use airc_crypto::{KemPublicKey, PublicKey, Registry};
use serde::{Deserialize, Serialize};

use crate::encoding::check_max;
use crate::encoding::{decode_strict, encode};
use crate::{
    ChannelId, Delegation, Envelope, Error, MsgId, Result, Signable, Signed, TransportBinding,
    limits,
};

/// Version of the peer-to-peer message format. It is the first byte of every
/// datagram.
pub const WIRE_VERSION: u8 = 4;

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
    /// Earliest proven fork position for each known forked author.
    pub forks: std::collections::BTreeMap<PublicKey, u64>,
    /// Sub-channel IDs the sender wishes to receive.
    pub subscribed: std::collections::BTreeSet<MsgId>,
}

/// Request to be admitted to a group channel, sent to the endpoint of a
/// member that issued an invitation.
///
/// The secret is what the invitation gave out. It travels only inside the
/// encrypted connection to the inviter's endpoint.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct JoinRequest {
    /// The channel.
    pub channel: ChannelId,
    /// Identity asking to be admitted. Signs the request.
    pub identity: PublicKey,
    /// Key that channel keys are to be wrapped to.
    pub kem_key: KemPublicKey,
    /// Delegation chain of the identity, root first.
    pub chain: Vec<Signed<Delegation>>,
    /// Secret of the invitation.
    pub secret: [u8; 16],
    /// The requester's clock, Unix milliseconds.
    pub timestamp_ms: u64,
}

impl Signable for JoinRequest {
    const DOMAIN: &'static str = "airc/join/v1";

    fn signer(&self) -> &PublicKey {
        &self.identity
    }

    fn validate(&self, _registry: &Registry) -> Result<()> {
        if self.channel.is_direct() {
            return Err(Error::Invalid("join request for a direct channel"));
        }
        let suite = self.channel.suite();
        if self.identity.suite != suite || self.kem_key.suite != suite {
            return Err(Error::Invalid(
                "join request keys are not of the channel suite",
            ));
        }
        check_max(
            "delegation chain",
            limits::MAX_CHAIN_LINKS,
            self.chain.len(),
        )
    }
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
    /// Request to be admitted under an invitation.
    Join(Signed<JoinRequest>),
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
