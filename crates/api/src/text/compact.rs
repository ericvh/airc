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

/// Whether a compact invitation or contact names an unsupported numeric version.
pub fn unsupported_version(text: &str) -> bool {
    let Some((kind, rest)) = text.split_once(":v") else {
        return false;
    };
    let supported = match kind {
        "invite" => INVITE,
        "contact" => CONTACT,
        _ => return false,
    };
    rest.split_once('.').is_some_and(|(version, _)| {
        !text.starts_with(supported)
            && !version.is_empty()
            && version.bytes().all(|byte| byte.is_ascii_digit())
    })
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

#[cfg(test)]
mod tests {
    use super::*;
    use airc_crypto::Digest;

    const INVITATION: &str = concat!(
        "invite:v4.AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQECAgICAgICAgICAgICAgICAg",
        "ICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgIDBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBA",
        "QEBAQEBAQAAAADMAUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQ",
        "UFBQ",
    );
    const CONTACT_TOKEN: &str = concat!(
        "contact:v3.AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQECAgICAgICAgICAgICAgICA",
        "gICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgIDBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEB",
        "AQEBAQEBAQAAAYGBgYGBgYGBgYGBgYGBgYGBgYGBgYGBgYGBgYGBgYGBgYGBgYGBgYGBgYGBgYGB",
        "g",
    );

    fn capability() -> Capability {
        Capability {
            endpoint: [1; 32],
            peer_auth: KeyFingerprint::from_bytes([2; 48]),
            expires_ms: 3,
            secret: decode_strict(&[4; 32]).unwrap(),
            relays: Vec::new(),
            direct: Vec::new(),
        }
    }

    #[test]
    fn compact_tokens_keep_their_canonical_text_forms() {
        let invite = Invitation {
            channel: ChannelId::Group(Digest::from_slice(Hybrid::ID, &[5; 48])),
            capability: capability(),
        };
        let lookup = Contact {
            capability: capability(),
            bundle: KeyFingerprint::from_bytes([6; 48]),
        };
        assert_eq!(invitation(&invite).as_deref(), Some(INVITATION));
        assert_eq!(contact(&lookup).as_deref(), Some(CONTACT_TOKEN));
        assert_eq!(parse_invitation(INVITATION), Some(invite));
        assert_eq!(parse_contact(CONTACT_TOKEN), Some(lookup));
        assert!(parse_invitation(CONTACT_TOKEN).is_none());
        assert!(parse_contact(INVITATION).is_none());
        assert!(parse_invitation(&format!("{INVITATION}=")).is_none());
        let future_contact = CONTACT_TOKEN.replacen("v3.", "v4.", 1);
        assert!(parse_contact(&future_contact).is_none());
        assert!(unsupported_version(&future_contact));
        assert!(!unsupported_version(INVITATION));
        assert!(!unsupported_version("invite:v.abcdef"));

        // An overlong encoding of the otherwise identical expiry.
        let mut bytes = URL_SAFE_NO_PAD
            .decode(CONTACT_TOKEN.strip_prefix(CONTACT).unwrap())
            .unwrap();
        bytes.splice(80..81, [0x83, 0x00]);
        assert!(parse_contact(&format!("{CONTACT}{}", URL_SAFE_NO_PAD.encode(bytes))).is_none());
    }

    #[test]
    fn the_compact_input_limit_also_bounds_issuance() {
        let mut lookup = Contact {
            capability: capability(),
            bundle: KeyFingerprint::from_bytes([6; 48]),
        };
        let relay = "https://relay.example/";
        lookup.capability.relays.push(relay.to_owned());
        // A 2-byte length prefix for the hint gives exactly 759 encoded
        // bytes, which use 1012 base64url characters plus the token marker.
        lookup.capability.relays[0].push_str(&"a".repeat(594 - relay.len()));
        let within = contact(&lookup).unwrap();
        assert_eq!(within.len(), MAX_TOKEN_BYTES - 1);
        assert_eq!(parse_contact(&within), Some(lookup.clone()));
        lookup.capability.relays[0].push('a');
        let over = format!(
            "{CONTACT}{}",
            URL_SAFE_NO_PAD.encode(encode(&lookup).unwrap())
        );
        assert!(over.len() > MAX_TOKEN_BYTES);
        assert!(parse_contact(&over).is_none());
        assert!(contact(&lookup).is_none());
    }
}
