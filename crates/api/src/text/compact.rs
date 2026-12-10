//! Text forms of compact invitations, contacts, and peer pins.

use std::net::SocketAddr;

use airc_crypto::{CompactSecret, KeyFingerprint, suites::Hybrid};
use airc_net::{PeerAddr, PeerId};
use airc_proto::{ChannelId, decode_strict, encode};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

const INVITE: &str = "invite:v4.";
const CONTACT: &str = "contact:v3.";
const FINGERPRINT: &str = "sha384:";

/// Largest compact token including its prefix and route hints.
pub const MAX_TOKEN_BYTES: usize = 1024;

/// The common fields of a compact invitation or contact.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capability {
    /// Endpoint of the issuer.
    pub endpoint: [u8; 32],
    /// Fingerprint of the issuer's peer authentication key.
    pub peer_auth: KeyFingerprint,
    /// Issuer's expiry, Unix milliseconds.
    pub expires_ms: u64,
    /// Bearer secret for the operation.
    pub secret: CompactSecret,
    /// Explicit relay routes, when required by the issuer.
    pub relays: Vec<String>,
    /// Explicit direct routes, when required by the issuer.
    pub direct: Vec<SocketAddr>,
}

impl Capability {
    /// The issuer's endpoint and its tentative route hints.
    pub fn address(&self) -> PeerAddr {
        PeerAddr {
            peer: PeerId(self.endpoint.to_vec()),
            relays: self.relays.clone(),
            direct: self.direct.clone(),
        }
    }
}

/// Compact invitation to a hybrid group channel.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Invitation {
    /// Issuer, expiry and secret.
    pub capability: Capability,
    /// Group channel.
    pub channel: ChannelId,
}

/// Compact capability to retrieve one exact contact bundle.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Contact {
    /// Issuer, expiry and secret.
    pub capability: Capability,
    /// Fingerprint of the bundle the issuer committed to.
    pub bundle: KeyFingerprint,
}

fn token<T: Serialize>(prefix: &str, value: &T) -> Option<String> {
    let value = URL_SAFE_NO_PAD.encode(encode(value).ok()?);
    (prefix.len() + value.len() <= MAX_TOKEN_BYTES).then(|| format!("{prefix}{value}"))
}

fn parse<T: Serialize + DeserializeOwned>(prefix: &str, text: &str) -> Option<T> {
    if text.len() > MAX_TOKEN_BYTES {
        return None;
    }
    let value = text.strip_prefix(prefix)?;
    decode_strict(&URL_SAFE_NO_PAD.decode(value).ok()?).ok()
}

/// Encodes a compact invitation, within the token size limit.
pub fn invitation(invitation: &Invitation) -> Option<String> {
    token(INVITE, invitation)
}

/// Parses a canonical compact invitation to a hybrid group.
pub fn parse_invitation(text: &str) -> Option<Invitation> {
    let invite: Invitation = parse(INVITE, text)?;
    (!invite.channel.is_direct() && invite.channel.suite() == Hybrid::ID).then_some(invite)
}

/// Whether the channel token names a group that can issue compact invitations.
pub fn supports_invitation(channel: &str) -> bool {
    super::parse_channel(channel)
        .is_some_and(|channel| !channel.is_direct() && channel.suite() == Hybrid::ID)
}

/// Whether the contact token names a hybrid signing identity.
pub fn supports_contact(token: &str) -> bool {
    super::parse_contact(token).is_some_and(|contact| contact.identity.suite == Hybrid::ID)
}

/// Encodes a compact contact, within the token size limit.
pub fn contact(contact: &Contact) -> Option<String> {
    token(CONTACT, contact)
}

/// Parses a canonical compact contact.
pub fn parse_contact(text: &str) -> Option<Contact> {
    parse(CONTACT, text)
}

/// The shareable text of a full SHA-384 key fingerprint.
pub fn fingerprint(fingerprint: KeyFingerprint) -> String {
    format!(
        "{FINGERPRINT}{}",
        URL_SAFE_NO_PAD.encode(fingerprint.to_bytes())
    )
}

/// Parses a full SHA-384 key fingerprint.
pub fn parse_fingerprint(text: &str) -> Option<KeyFingerprint> {
    let text = text.strip_prefix(FINGERPRINT)?;
    if text.len() != 64 {
        return None;
    }
    Some(KeyFingerprint::from_bytes(
        URL_SAFE_NO_PAD.decode(text).ok()?.try_into().ok()?,
    ))
}

pub(super) fn is_token(text: &str) -> bool {
    [INVITE, CONTACT, FINGERPRINT].iter().any(|prefix| {
        text.strip_prefix(prefix).is_some_and(|rest| {
            !rest.is_empty()
                && rest
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
        })
    })
}
