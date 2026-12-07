use airc_crypto::{KemPublicKey, PublicKey, Registry};
use serde::{Deserialize, Serialize};

use crate::encoding::check_max;
use crate::encoding::{decode_strict, encode};
use crate::{
    ChannelId, Delegation, Envelope, Error, MsgId, Result, Signable, Signed, TransportBinding,
    limits,
};

/// Version of the peer-to-peer sync format. It is the first byte of a sync
/// datagram.
pub const WIRE_VERSION: u8 = 7;

/// A control datagram a peer can read independently of the sync version.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VersionNotice(pub std::num::NonZeroU8);

impl VersionNotice {
    const PREFIX: [u8; 6] = *b"\0AIRC\x01";

    /// The notice for the sync version this build uses.
    pub const CURRENT: Self = Self(std::num::NonZeroU8::new(WIRE_VERSION).unwrap());

    /// Encodes the fixed notice independently of the normal wire codec.
    pub fn to_bytes(self) -> [u8; 7] {
        let mut bytes = [0; 7];
        bytes[..6].copy_from_slice(&Self::PREFIX);
        bytes[6] = self.0.get();
        bytes
    }

    /// Reads only a complete, recognized notice.
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let (version, prefix) = bytes.split_last()?;
        if prefix != Self::PREFIX {
            return None;
        }
        std::num::NonZeroU8::new(*version).map(Self)
    }
}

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

/// Inclusive upper bound and exclusive lower bound for a sync page.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct LogWindow {
    /// Last position belonging to the preceding page, if any.
    pub after: Option<(PublicKey, u64)>,
    /// Last position this page covers. None includes everything after the lower bound.
    pub through: Option<(PublicKey, u64)>,
}

impl LogWindow {
    /// Whether an author's log position belongs to this page.
    pub fn contains(&self, author: &PublicKey, seq: u64) -> bool {
        self.after
            .as_ref()
            .is_none_or(|(key, at)| (author, seq) > (key, *at))
            && self
                .through
                .as_ref()
                .is_none_or(|(key, at)| (author, seq) <= (key, *at))
    }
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
    /// Requested content retention cutoff in Unix milliseconds.
    pub retain_since_ms: Option<u64>,
    /// Effective retention floor already established by the receiver.
    pub retain_from_ms: Option<u64>,
    /// Part of the log covered by this summary.
    pub window: LogWindow,
    /// Whether this page requests the main stream in addition to tagged content.
    pub main: bool,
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
    /// Requests a held envelope by message ID, independent of local retention.
    Fetch {
        /// Channel containing the message.
        channel: ChannelId,
        /// Message to fetch.
        message: MsgId,
    },
    /// Answer to a fetch. The recipient may read it without retaining it.
    History(Signed<Envelope>),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_notice_keeps_a_fixed_frame_outside_the_wire_codec() {
        let frozen = *b"\0AIRC\x01\x07";
        let notice = VersionNotice(std::num::NonZeroU8::new(7).unwrap());
        assert_eq!(notice.to_bytes(), frozen);
        assert_eq!(VersionNotice::from_bytes(&frozen), Some(notice));
        assert!(Wire::from_bytes(&frozen).is_err());
        for invalid in [
            &b"\0AIRC\x01"[..],
            b"\0AIRC\x01\0",
            b"\0AIRC\x01\x07x",
            b"\0AIRC\x02\x07",
        ] {
            assert_eq!(VersionNotice::from_bytes(invalid), None);
        }
    }
}
