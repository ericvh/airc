//! Text forms of compact invitations, contacts, and peer pins.

use std::borrow::Cow;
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

/// Removes bearer tokens and staged references from unstructured diagnostics.
pub fn redact_bearers(text: &str) -> Cow<'_, str> {
    let mut redacted = String::new();
    let mut copied = 0;
    for (colon, _) in text.match_indices(':') {
        let Some(prefix) = ["invite", "contact", "contact-ref", "invite-ref"]
            .into_iter()
            .find(|prefix| text[..colon].ends_with(prefix))
        else {
            continue;
        };
        let tail = &text[colon + 1..];
        let (payload, replacement) = match prefix {
            "contact-ref" => (tail, "[redacted contact reference]"),
            "invite-ref" => (tail, "[redacted invitation approval]"),
            "invite"
                if tail
                    .as_bytes()
                    .get(..32)
                    .is_some_and(|prefix| prefix.iter().all(u8::is_ascii_hexdigit)) =>
            {
                (tail, "[redacted invitation]")
            }
            _ => {
                let Some(versioned) = tail.strip_prefix('v') else {
                    continue;
                };
                let version_end = versioned.trim_start_matches(|c: char| c.is_ascii_digit());
                let Some(payload) = version_end
                    .strip_prefix('.')
                    .filter(|_| version_end.len() < versioned.len())
                else {
                    continue;
                };
                (payload, "[redacted compact token]")
            }
        };
        let suffix = payload.trim_start_matches(|c: char| {
            c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '=')
        });
        if suffix.len() == payload.len() {
            continue;
        }
        redacted.push_str(&text[copied..(colon - prefix.len()).max(copied)]);
        redacted.push_str(replacement);
        copied = text.len() - suffix.len();
    }
    if copied == 0 {
        return Cow::Borrowed(text);
    }
    redacted.push_str(&text[copied..]);
    Cow::Owned(redacted)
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
    fn diagnostics_remove_compact_tokens_but_keep_surrounding_text() {
        assert!(matches!(
            redact_bearers("unknown channel"),
            Cow::Borrowed(_)
        ));
        let message = format!("η: '{INVITATION}', then '{CONTACT_TOKEN}'.");
        assert_eq!(
            redact_bearers(&message),
            "η: '[redacted compact token]', then '[redacted compact token]'."
        );
        assert_eq!(
            redact_bearers("unknown version contact:v120.TEST-KEY_=="),
            "unknown version [redacted compact token]"
        );
        assert_eq!(
            redact_bearers("invite:v4. and invite:v"),
            "invite:v4. and invite:v"
        );
        assert_eq!(
            redact_bearers("invite:ab12ab12ab12ab12ab12ab12ab12ab12cdef and invite-ref:123abc"),
            "[redacted invitation] and [redacted invitation approval]"
        );
    }

    #[test]
    fn api_debug_keeps_operations_but_omits_bearers() {
        use crate::api::{Call, ContactReference, Error, Invite, Request, Response, op};

        let join = Request::ChannelJoin(op::ChannelJoin {
            channel: INVITATION.to_owned(),
        });
        let resolve = Request::ContactResolve(op::ContactResolve {
            token: CONTACT_TOKEN.to_owned(),
        });
        assert_eq!(format!("{join:?}"), "Request { op: \"channel_join\", .. }");
        assert_eq!(
            format!("{resolve:?}"),
            "Request { op: \"contact_resolve\", .. }"
        );

        let malformed = Call {
            acting: Some(CONTACT_TOKEN.to_owned()),
            request: join,
        };
        assert!(!format!("{malformed:?}").contains(CONTACT_TOKEN));

        let issued = Invite {
            invite: INVITATION.to_owned(),
            channel: "ch:sample".to_owned(),
            expires_ms: 3,
            uses: 1,
        };
        assert!(!format!("{issued:?}").contains(INVITATION));
        let result = serde_json::to_value(&issued).unwrap();
        assert_eq!(result["invite"], INVITATION);
        let response = Response::from(Ok(result));
        assert!(!format!("{response:?}").contains(INVITATION));
        let failure = Error::invalid(format!("unknown argument {CONTACT_TOKEN}"));
        assert_eq!(failure.message, "unknown argument [redacted compact token]");
        let reference = ContactReference {
            reference: "contact-ref:synthetic_reference".to_owned(),
            expires_ms: 500,
        };
        assert_eq!(
            format!("{reference:?}"),
            "ContactReference { expires_ms: 500, .. }"
        );
        let failure = Error::invalid(format!("unknown argument '{}'", reference.reference));
        assert_eq!(
            failure.message,
            "unknown argument '[redacted contact reference]'"
        );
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
        let encoded_invite = invitation(&invite).unwrap();
        let encoded_contact = contact(&lookup).unwrap();
        assert_eq!(encoded_invite, INVITATION);
        assert_eq!(encoded_contact, CONTACT_TOKEN);
        assert!(encoded_invite.len() <= 320 && encoded_contact.len() <= 320);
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

    #[test]
    fn an_invitation_fits_exactly_at_the_compact_input_limit() {
        let mut invite = Invitation {
            channel: ChannelId::Group(Digest::from_slice(Hybrid::ID, &[5; 48])),
            capability: capability(),
        };
        let raw_limit = (MAX_TOKEN_BYTES - INVITE.len()) * 3 / 4;
        let relay = "https://relay.example/";
        let hint_len = raw_limit - encode(&invite).unwrap().len() - 2; // the hint's length prefix
        invite
            .capability
            .relays
            .push(format!("{relay}{}", "a".repeat(hint_len - relay.len())));
        let within = invitation(&invite).unwrap();
        assert_eq!(within.len(), MAX_TOKEN_BYTES);
        assert_eq!(parse_invitation(&within), Some(invite.clone()));
        invite.capability.relays[0].push('a');
        assert!(invitation(&invite).is_none());
        let over = format!(
            "{INVITE}{}",
            URL_SAFE_NO_PAD.encode(encode(&invite).unwrap())
        );
        assert!(parse_invitation(&over).is_none());
    }
}
