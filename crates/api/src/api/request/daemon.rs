//! Arguments of the browser, daemon, identity, peer, and owner operations.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::*;

/// The arguments of [`Request::WebIssue`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct WebIssue {
    /// Exact helper.
    pub identity: String,
    /// Approved HTTPS origin.
    pub origin: String,
    /// Login verification key.
    pub public_key: String,
    /// Optional shorter lifetime.
    pub ttl_ms: Option<u64>,
    /// Replace this login of the same helper atomically.
    pub replace: Option<String>,
}

/// The arguments of [`Request::WebRevoke`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct WebRevoke {
    /// Login identifier.
    pub id: String,
}

/// The arguments of [`Request::WebOffer`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct WebOffer {
    /// Group channel.
    pub channel: String,
    /// Approved HTTPS origin.
    pub origin: String,
    /// Maximum duration of each admission.
    pub ttl_ms: u64,
}

/// The arguments of [`Request::WebWithdraw`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct WebWithdraw {
    /// Group channel.
    pub channel: String,
}

/// The arguments of [`Request::DaemonActivity`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct DaemonActivity {
    /// Return observations after this sequence, starting at zero by default.
    pub after: Option<u64>,
    /// Read a bounded sample of visible participant activity in this interval.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub participants: Option<crate::api::ParticipantActivityScope>,
}

/// The arguments of [`Request::Changes`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct Changes {
    /// The counter from an earlier answer; 0 for none.
    #[serde(default)]
    pub after: u64,
    /// Longest wait in milliseconds, at most 300 000.
    #[serde(default)]
    pub wait_ms: u64,
}

/// The arguments of [`Request::DaemonBackup`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct DaemonBackup {
    /// Absolute destination in the daemon's filesystem, absent or empty.
    pub to: BackupPath,
}

/// The arguments of [`Request::SigningRelease`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct SigningRelease {
    /// Channel token or name; absent releases the whole hold.
    #[serde(default)]
    pub channel: Option<String>,
}

/// The arguments of [`Request::IdentityAdopt`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct IdentityAdopt {
    /// Signed delegation-chain token for this daemon's identity.
    pub delegation: String,
}

/// The arguments of [`Request::IdentityRotationProof`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct IdentityRotationProof {
    /// Group channel token.
    pub channel: String,
    /// Former member's public identity.
    pub former: String,
}

/// The arguments of [`Request::PeerAdd`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct PeerAdd {
    /// Address token of the peer.
    pub addr: String,
}

/// The arguments of [`Request::PeerDiscover`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct PeerDiscover {
    /// Address token of the bootstrap endpoint.
    pub addr: String,
}

/// The arguments of [`Request::PeerLookup`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct PeerLookup {
    /// Endpoint ID in hexadecimal.
    pub peer: String,
}

/// The arguments of [`Request::PeerPin`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct PeerPin {
    /// Endpoint ID in hexadecimal.
    pub peer: String,
    /// Peer authentication key as `0003:<hex>`.
    pub key: String,
}

/// The arguments of [`Request::PeerUnpin`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct PeerUnpin {
    /// Endpoint ID in hexadecimal.
    pub peer: String,
}

/// The arguments of [`Request::OwnerSubmit`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct OwnerSubmit {
    /// The owner statement file, in hexadecimal.
    pub statement: String,
    /// Owner endorsement files, in hexadecimal.
    pub endorsements: Vec<String>,
}

/// The arguments of [`Request::OwnerShow`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct OwnerShow {
    /// Owner ID, `owner:…`. Every pinned owner when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
}
