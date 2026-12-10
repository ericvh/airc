//! Signed, channel-scoped mailbox registrations, independent of author logs.

use std::net::SocketAddr;

use airc_crypto::suites::Hybrid;
use airc_crypto::{Digest, PublicKey, Registry};
use serde::{Deserialize, Serialize};

use crate::encoding::{check_max, family};
use crate::{ChannelId, Error, MsgId, Result, Signable, Signed, TransportKind, limits};

family! {
    FRAMES: b"\0AIRC\x06", 1, limits::MAX_MAILBOX_FRAME_BYTES, "mailbox registration frame";
    STATISTICS: b"\0AIRC\x07", 1, 512, "mailbox statistics frame";
}

/// A mailbox's group-local storage and transfer observations.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MailboxStatistics {
    /// The time of the last processed channel sync summary at the mailbox.
    pub last_sync_ms: u64,
    /// Envelopes held with a signature and body, including channel controls.
    pub retained_envelopes: u64,
    /// Ciphertext bytes in retained envelopes.
    pub ciphertext_bytes: u64,
    /// Envelopes accepted in the current and previous minute buckets.
    pub received_envelopes: u64,
    /// Envelopes offered in channel sync in those same minute buckets.
    pub offered_envelopes: u64,
    /// Whether the mailbox is refusing new content at its storage ceiling.
    pub stalled: bool,
}

/// Group-local statistics sent over an authenticated mailbox connection.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MailboxStatisticsFrame {
    /// Group the observations describe.
    pub channel: ChannelId,
    /// Exact registration authorizing the report's recipient.
    pub registration: Digest,
    /// Mailbox observations about the group.
    pub statistics: MailboxStatistics,
}

impl MailboxStatisticsFrame {
    /// Whether the datagram uses the mailbox statistics frame family.
    pub fn recognizes(bytes: &[u8]) -> bool {
        STATISTICS.recognizes(bytes)
    }

    /// Encodes the observations as a bounded control datagram.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        STATISTICS.encode(self)
    }

    /// Decodes the report. The receiver checks the connection and registration.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        STATISTICS.decode(bytes)
    }
}

/// Routes and the peer authentication key for an enabled mailbox.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MailboxAddress {
    /// Key that the mailbox proves on its peer connection.
    pub peer_auth_key: PublicKey,
    /// Relay URLs advertised by the mailbox.
    pub relays: Vec<String>,
    /// Socket addresses advertised by the mailbox.
    pub direct: Vec<SocketAddr>,
}

/// One sponsor's registration or withdrawal of a mailbox in a group channel.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MailboxRegistration {
    /// Group whose ciphertext the mailbox may store.
    pub channel: ChannelId,
    /// Primary identity that signs the registration.
    pub sponsor: PublicKey,
    /// ACL operation that admitted the sponsor.
    pub admission: MsgId,
    /// ACL operation that began the sponsor's current period as a writer.
    pub authority: MsgId,
    /// One of the bounded set of registrations a sponsor can maintain.
    pub slot: u8,
    /// Increasing revision of this slot under the same authority.
    pub revision: u64,
    /// Transport of the mailbox's endpoint.
    pub transport: TransportKind,
    /// Transport key of the mailbox.
    #[serde(with = "airc_crypto::bytes")]
    pub endpoint: Vec<u8>,
    /// Routes and key for an active registration, or none to withdraw it.
    pub address: Option<MailboxAddress>,
}

impl Signable for MailboxRegistration {
    const DOMAIN: &'static str = "airc/mailbox-registration/v1";
    const MAX_PAYLOAD_BYTES: usize = limits::MAX_MAILBOX_FRAME_BYTES / 2;

    fn signer(&self) -> &PublicKey {
        &self.sponsor
    }

    fn validate(&self, registry: &Registry) -> Result<()> {
        let suite = self.channel.suite();
        if self.channel.is_direct()
            || self.sponsor.suite != suite
            || self.admission.0.suite != suite
            || self.authority.0.suite != suite
            || self.revision == 0
            || self.slot >= limits::MAX_MAILBOX_REGISTRATIONS
            || self.endpoint.is_empty()
            || (self.transport == TransportKind::Iroh && self.endpoint.len() != 32)
        {
            return Err(Error::Invalid("invalid mailbox registration"));
        }
        check_max(
            "mailbox endpoint",
            limits::MAX_NODE_ID_BYTES,
            self.endpoint.len(),
        )?;
        if let Some(address) = &self.address {
            if self.transport == TransportKind::Iroh && address.peer_auth_key.suite != Hybrid::ID {
                return Err(Error::Invalid("invalid mailbox peer authentication suite"));
            }
            registry
                .get(address.peer_auth_key.suite)?
                .validate_signing_key(&address.peer_auth_key)?;
            check_max(
                "mailbox direct addresses",
                limits::MAX_MAILBOX_ADDRESSES,
                address.direct.len(),
            )?;
            check_max(
                "mailbox relay addresses",
                limits::MAX_MAILBOX_ADDRESSES,
                address.relays.len(),
            )?;
            for relay in &address.relays {
                check_max(
                    "mailbox relay address",
                    limits::MAX_MAILBOX_RELAY_BYTES,
                    relay.len(),
                )?;
            }
        }
        Ok(())
    }
}

/// A mailbox registration frame. Older peers can ignore it without losing
/// author-log ancestry or changing sync versions.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MailboxRegistrationFrame(pub Signed<MailboxRegistration>);

impl MailboxRegistrationFrame {
    /// Whether the datagram uses the mailbox registration frame family.
    pub fn recognizes(bytes: &[u8]) -> bool {
        FRAMES.recognizes(bytes)
    }

    /// Encodes the signed registration as a bounded control datagram.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        FRAMES.encode(self)
    }

    /// Decodes the frame. The registration signature is verified separately.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        FRAMES.decode(bytes)
    }
}
