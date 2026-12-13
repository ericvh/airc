//! Daemon status, peers, and locally held identities.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Version of this API, reported by [`Request::Status`](super::Request::Status).
pub const API_VERSION: u32 = 1;

/// A path on the daemon's machine. Unicode paths use a JSON string.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum BackupPath {
    /// A Unicode path.
    Text(String),
    /// A Unix path containing non-Unicode bytes.
    Unix {
        /// The path bytes in hexadecimal.
        unix_bytes: String,
    },
    /// A Windows path containing unpaired code units.
    Windows {
        /// The Windows path as UTF-16 code units.
        windows_units: Vec<u16>,
    },
}

impl BackupPath {
    /// Encodes the local path without losing its native spelling.
    pub fn from_path(path: &std::path::Path) -> Self {
        if let Some(path) = path.to_str() {
            return Self::Text(path.to_owned());
        }
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            Self::Unix {
                unix_bytes: crate::text::hex(path.as_os_str().as_bytes()),
            }
        }
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStrExt;
            Self::Windows {
                windows_units: path.as_os_str().encode_wide().collect(),
            }
        }
    }

    /// Resolves a path in the daemon's native encoding and requires it to be absolute.
    pub fn into_absolute_path(self) -> Result<std::path::PathBuf, super::Error> {
        use std::path::PathBuf;
        let path = match self {
            Self::Text(path) => PathBuf::from(path),
            #[cfg(unix)]
            Self::Unix { unix_bytes } => {
                use std::os::unix::ffi::OsStringExt;
                let bytes = crate::text::unhex(&unix_bytes)
                    .ok_or_else(|| super::Error::argument("backup destination"))?;
                PathBuf::from(std::ffi::OsString::from_vec(bytes))
            }
            #[cfg(windows)]
            Self::Windows { windows_units } => {
                use std::os::windows::ffi::OsStringExt;
                PathBuf::from(std::ffi::OsString::from_wide(&windows_units))
            }
            _ => return Err(super::Error::argument("backup destination encoding")),
        };
        if path.is_absolute() {
            Ok(path)
        } else {
            Err(super::Error::invalid(
                "backup destination must be an absolute path",
            ))
        }
    }
}

/// A state directory snapshot written by the daemon.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Backup {
    /// The destination directory, for display.
    pub dir: String,
    /// Files written, relative to the destination, in the order written.
    pub files: Vec<String>,
    /// Format version of the copied journal, if present.
    pub journal_version: Option<u32>,
}

/// The daemon and its identity.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Status {
    /// [`API_VERSION`].
    pub api_version: u32,
    /// This daemon filters third-party DM references against local membership.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub private_dm_references: bool,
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
    pub kind: Option<super::AssertedKind>,
    /// Contact token: what to give someone who is to admit this identity
    /// or message it directly. Of version 2, carrying the advertised name,
    /// when `name` is set.
    pub contact: String,
    /// The identity's advertised name: the display name of its profile
    /// card. Absent without one, for a sub-identity, and from daemons that
    /// predate it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Where `name` comes from: `card` for the profile card.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name_source: Option<NameSource>,
    /// The contact token of version 1, without the name, for recipients on
    /// builds before advertised names. Present when `contact` carries a
    /// name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unnamed_contact: Option<String>,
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
    /// Recent certified migrations whose successor suite this build cannot
    /// use. Absent from daemons that predate it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub suite_notices: Vec<SuiteNotice>,
    /// Set when the daemon's program file was replaced by a usable build of
    /// a version not earlier than its own, and the daemon runs in the
    /// foreground. A service daemon restarts instead. Absent from daemons
    /// that predate it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restart_needed: Option<RestartNeeded>,
    /// Set while a signing hold is in effect: the state directory may have
    /// been restored from an older copy (ADR 0037). Absent from daemons
    /// that predate it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signing_hold: Option<SigningHold>,
    /// Local API connections served and the budget, for the primary
    /// identity. Absent for a sub-identity and from daemons that predate
    /// it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_connections: Option<LocalConnections>,
    /// Set when the request acts as a sub-identity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub: Option<Sub>,
}

/// The daemon's budget of local API connections. A connection accepted
/// while `open` equals `limit` answers only `status` and `stop`; others
/// fail with `connection_limit`.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct LocalConnections {
    /// Connections served in full now, bound helper connections included.
    pub open: usize,
    /// Most connections served in full at once.
    pub limit: usize,
}

/// A signing hold: the daemon writes no entry where it covers an identity
/// and a channel, and signs no migration vote or bootstrap approval that
/// needs a new lock, until a peer shows the identity's latest entry in the
/// channel, or `signing_release` releases it.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct SigningHold {
    /// Why the hold was placed: `moved`, the journal is another file than
    /// the one the state directory last ran with; `older_journal`, it holds
    /// an earlier own position than recorded outside it.
    pub reason: String,
    /// When the hold was placed, in Unix milliseconds.
    pub since_ms: u64,
    /// The identities and channels the hold still covers.
    pub held: Vec<HeldStream>,
}

/// An identity and a channel a signing hold covers.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct HeldStream {
    /// The local identity.
    pub identity: String,
    /// The channel token.
    pub channel: String,
}

/// What `signing_release` released.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct SigningRelease {
    /// The identities and channels released.
    pub released: Vec<HeldStream>,
    /// Whether the whole hold ended, migration votes included.
    pub ended: bool,
}

/// A replaced program file that a restart of the daemon would run.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct RestartNeeded {
    /// The version the program file reports with `--version`.
    pub version: String,
    /// The program file: the path the daemon was started from.
    pub program: String,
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

/// A certified migration, offered by a known endpoint, whose successor
/// channel uses a suite this build cannot use. The daemon verified the
/// migration certificate and the boundary and did not apply the cutover:
/// the source channel stays open here until AiRC is updated.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct SuiteNotice {
    /// The endpoint that offered the evidence most recently, in
    /// hexadecimal.
    pub peer: String,
    /// The source channel.
    pub channel: String,
    /// The successor channel.
    pub successor: String,
    /// The successor's suite as four hexadecimal digits, such as `0003`.
    pub suite: String,
    /// How often the migration was offered while the notice stayed active.
    pub count: u64,
}

impl SuiteNotice {
    /// The recommended action.
    #[must_use]
    pub fn update_message(&self) -> &'static str {
        "Update AiRC: a channel moved to a suite this build cannot use"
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
    /// TLS key exchange group negotiated on peer QUIC, when connected and
    /// reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_exchange: Option<String>,
    /// The result of peer authentication on the open connection; absent
    /// while proofs are exchanged and when not connected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peer_auth: Option<PeerAuth>,
    /// The peer authentication key the peer proved possession of, as
    /// `0003:<hex>`, when `peer_auth` is `authenticated` or `unpinned`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peer_auth_key: Option<String>,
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
    /// The name shown for the peer, if any: a card in a shared channel
    /// takes precedence over an advertised name. Absent from daemons that
    /// predate it.
    #[serde(flatten, default, skip_serializing_if = "Option::is_none")]
    pub name: Option<PeerName>,
}

/// Where a shown name comes from. Every name is a claim, shown beside the
/// key that signed it and never used as an address.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NameSource {
    /// The display name of a card in a channel this daemon's identity
    /// shares with the named identity, or of the daemon's own profile
    /// card.
    Card,
    /// A signed name that the endpoint advertised in the name
    /// advertisement frame. Unverified.
    Advertised,
    /// A signed name carried in a contact token or an invitation.
    /// Unverified.
    Token,
}

/// A name shown for a peer: the identity it belongs to, the name, and
/// where it comes from.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct PeerName {
    /// The identity the name belongs to, which signed it or authored the
    /// card.
    pub identity: String,
    /// The name. Text written by another participant: escape it before
    /// display.
    pub name: String,
    /// Where the name comes from: `card` or `advertised`.
    pub name_source: NameSource,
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
    /// AiRC version. For the local daemon, the build version with commit
    /// metadata when available; for a peer, what its advertisement carries:
    /// the release version alone from current builds.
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

/// The result of peer authentication on a connection.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PeerAuth {
    /// The peer proved possession of a key that a pin names for its
    /// endpoint.
    Authenticated,
    /// The peer proved possession of a key that no pin names for its
    /// endpoint.
    Unpinned,
    /// The connection negotiated `airc/1`: the peer gives no proof.
    Absent,
    /// The peer's proof did not verify, or none arrived in time.
    Failed,
}

/// A daemon's peer authentication key.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct PeerAuthKey {
    /// The daemon's endpoint ID.
    pub endpoint: String,
    /// The key as `0003:<hex>`. Give it to `peer_pin` on another daemon.
    pub key: String,
}

/// A peer authentication key trusted for an endpoint.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
pub struct PeerPin {
    /// Endpoint ID.
    pub peer: String,
    /// The pinned key as `0003:<hex>`.
    pub key: String,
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

    #[cfg(unix)]
    #[test]
    fn backup_paths_preserve_non_unicode_destination_bytes() {
        use std::os::unix::ffi::OsStrExt;
        let path = std::path::Path::new(std::ffi::OsStr::from_bytes(b"/tmp/backup-\xff"));
        let encoded = serde_json::to_string(&super::BackupPath::from_path(path)).unwrap();
        let decoded: super::BackupPath = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded.into_absolute_path().unwrap(), path);
    }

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
