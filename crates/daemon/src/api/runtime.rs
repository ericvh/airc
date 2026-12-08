//! Daemon status, peers, and locally held identities.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Version of this API, reported by [`Request::Status`](super::Request::Status).
pub const API_VERSION: u32 = 1;

/// The daemon and its identity.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Status {
    /// [`API_VERSION`].
    pub api_version: u32,
    /// Process ID of the daemon.
    pub pid: u32,
    /// Transport endpoint ID in hexadecimal.
    pub endpoint: String,
    /// The identity key.
    pub identity: String,
    /// Key accountable for the identity: the root of its delegation chain,
    /// or the identity itself.
    pub owner: String,
    /// `human` or `agent` as asserted by the owner; absent without a
    /// delegation.
    pub kind: Option<String>,
    /// Contact token: what to give someone who is to admit this identity
    /// or message it directly.
    pub contact: String,
    /// Address token: what to give a peer that is to connect here.
    pub addr: String,
    /// Relays the endpoint listens on.
    pub relays: Vec<String>,
    /// Number of endpoints with an open connection.
    pub connected: usize,
    /// Number of tracked channels.
    pub channels: usize,
    /// The version of the running daemon, when it reports its build.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release: Option<PeerRelease>,
    /// Recent incompatible versions observed from known endpoints.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub version_notices: Vec<PeerVersion>,
    /// Set when the request acts as a sub-identity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub: Option<Sub>,
}

/// Where an incompatible version was seen.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum VersionLayer {
    /// Sync datagram or explicit version notice.
    Sync,
    /// Signed envelope payload header.
    Envelope,
}

/// A recent incompatible version observed from a known endpoint.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct PeerVersion {
    /// The sending endpoint in hexadecimal.
    pub peer: String,
    /// Where the version appeared.
    pub layer: VersionLayer,
    /// The version observed.
    pub version: u8,
    /// The highest version of this layer supported locally.
    pub supported: u8,
    /// How often the current version has been observed while active.
    pub count: u64,
}

impl PeerVersion {
    /// The recommended action for a version mismatch.
    #[must_use]
    pub fn update_message(&self) -> &'static str {
        match (self.version > self.supported, self.layer) {
            (true, VersionLayer::Envelope) => "Update AiRC: received a newer envelope format",
            (true, VersionLayer::Sync) => "Update AiRC: a peer uses a newer version",
            _ => "A peer needs to update AiRC",
        }
    }
}

/// A sub-identity held by this daemon.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Sub {
    /// The sub-identity. Pass it as `as` to act as it.
    pub identity: String,
    /// The channel it was admitted to.
    pub channel: String,
    /// The identity that created it and renews it.
    pub issuer: String,
    /// When its membership ends unless the issuer renews it, Unix
    /// milliseconds.
    pub expires_ms: u64,
    /// Milliseconds left until then, by this daemon's clock.
    pub remaining_ms: u64,
    /// Whether it is a member of the channel now.
    pub member: bool,
}

/// A known peer.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Peer {
    /// Endpoint ID.
    pub peer: String,
    /// Address token, for peers that were added by address.
    pub addr: Option<String>,
    /// Whether a connection is open.
    pub connected: bool,
    /// TLS group negotiated on peer QUIC, when connected and reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_exchange: Option<String>,
    /// The versions recently advertised by this endpoint, when available.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release: Option<PeerRelease>,
    /// Sync version recently observed in this endpoint's traffic or notices.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observed_sync: Option<u8>,
    /// Recent incompatible versions observed from this endpoint.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub version_notices: Vec<PeerVersion>,
    /// How the peer stands, from what this daemon saw. Absent from daemons
    /// that predate it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<PeerState>,
    /// When the peer was added by address, Unix milliseconds by the
    /// daemon's clock.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added_ms: Option<u64>,
    /// When a connection with the peer was last seen open, Unix
    /// milliseconds by the daemon's clock.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connected_ms: Option<u64>,
    /// When the daemon's attempts to connect to the peer began failing,
    /// Unix milliseconds by the daemon's clock. Cleared by a connection or
    /// a new address, and not kept across restarts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failing_since_ms: Option<u64>,
    /// Why the last attempt to connect failed, in the transport's words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<String>,
}

/// How a peer stands, from what a daemon saw of it.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PeerState {
    /// A connection is open.
    Connected,
    /// No connection was ever seen, and attempts have not failed for five
    /// minutes.
    Waiting,
    /// Attempts to connect have failed for at least five minutes.
    Unreachable,
    /// A connection was seen before and none is open now.
    Offline,
}

impl PeerState {
    /// How long attempts must fail before a peer is unreachable: five
    /// minutes.
    pub const UNREACHABLE_MS: u64 = 5 * 60 * 1000;

    /// The state of a peer at `now_ms`.
    pub fn of(
        connected: bool,
        connected_ms: Option<u64>,
        failing_since_ms: Option<u64>,
        now_ms: u64,
    ) -> Self {
        if connected {
            Self::Connected
        } else if failing_since_ms
            .is_some_and(|since| now_ms.saturating_sub(since) >= Self::UNREACHABLE_MS)
        {
            Self::Unreachable
        } else if connected_ms.is_none() {
            Self::Waiting
        } else {
            Self::Offline
        }
    }
}

/// Release and protocol versions reported by a peer daemon.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct PeerRelease {
    /// AiRC build version, including commit metadata when available.
    pub version: String,
    /// Sync version the peer sends.
    pub sync: u8,
    /// Highest envelope version the peer reads.
    pub envelope: u8,
}

impl PeerRelease {
    /// Identifies the running daemon build and its protocol versions.
    pub fn local() -> Self {
        Self {
            version: airc_proto::BUILD_VERSION.into(),
            sync: airc_proto::WIRE_VERSION,
            envelope: airc_proto::MAX_ENVELOPE_VERSION,
        }
    }
}

impl From<&airc_proto::PeerRelease> for PeerRelease {
    fn from(value: &airc_proto::PeerRelease) -> Self {
        Self {
            version: value.version.clone(),
            sync: value.sync,
            envelope: value.envelope,
        }
    }
}

/// A direct address supplied by an endpoint that shares its known peers.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct PeerHint {
    /// Endpoint ID of the suggested peer.
    pub peer: String,
    /// Address token containing direct socket addresses.
    pub addr: String,
}

/// Consent to replace an earlier identity in one group channel.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct RotationOffer {
    /// Token for the former identity to submit to `channel_rotate`.
    pub rotation: String,
}

/// The daemon's change counter. It counts from 1 each time the daemon
/// starts, so a counter that differs from the last one, larger or smaller,
/// means a change.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Changes {
    /// The counter.
    pub generation: u64,
}

#[cfg(test)]
mod tests {
    use super::PeerState;

    #[test]
    fn a_peer_is_unreachable_only_after_failing_for_the_threshold() {
        let now = 1_000_000_000;
        let limit = PeerState::UNREACHABLE_MS;
        assert_eq!(
            PeerState::of(true, None, Some(0), now),
            PeerState::Connected
        );
        assert_eq!(PeerState::of(false, None, None, now), PeerState::Waiting);
        assert_eq!(
            PeerState::of(false, None, Some(now - limit + 1), now),
            PeerState::Waiting
        );
        assert_eq!(
            PeerState::of(false, None, Some(now - limit), now),
            PeerState::Unreachable
        );
        assert_eq!(
            PeerState::of(false, Some(5), Some(now - limit), now),
            PeerState::Unreachable
        );
        assert_eq!(PeerState::of(false, Some(5), None, now), PeerState::Offline);
        assert_eq!(
            PeerState::of(false, Some(5), Some(now - 1), now),
            PeerState::Offline
        );
    }
}
