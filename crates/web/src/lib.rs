//! Version one of the browser protocol. It has no local API types.
use airc_crypto::{OsEntropy, PublicKey, Registry, SecretKey, Signature, suites::PostQuantum};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as BASE64};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

/// Random identifier assigned by the daemon.
pub type LoginId = [u8; 16];

/// Private signing key. Never serialized as part of a request.
pub struct Token {
    /// Public identifier.
    pub id: LoginId,
    secret: SecretKey,
}

impl Token {
    /// Creates a fresh seed. A regular issuer fills in the ID after registration.
    pub fn generate(id: LoginId) -> airc_crypto::Result<Self> {
        let (secret, _) = Registry::default()
            .get(PostQuantum::ID)?
            .sig_keygen(&mut OsEntropy)?;
        Ok(Self { id, secret })
    }

    /// Imports exactly one canonical browser token.
    pub fn parse(input: &str) -> Option<Self> {
        if input.len() != 71 {
            return None;
        }
        let mut raw = Zeroizing::new([0; 48]);
        BASE64
            .decode_slice(input.strip_prefix("web:v1.")?, raw.as_mut())
            .ok()?;
        Some(Self {
            id: raw[..16].try_into().ok()?,
            secret: SecretKey::new(PostQuantum::ID, raw[16..].to_vec()),
        })
    }

    /// Exports the token for confidential delivery.
    pub fn export(&self) -> Zeroizing<String> {
        let mut raw = Zeroizing::new([0; 48]);
        raw[..16].copy_from_slice(&self.id);
        raw[16..].copy_from_slice(self.secret.expose());
        let mut token = Zeroizing::new(String::with_capacity(71));
        token.push_str("web:v1.");
        BASE64.encode_string(raw.as_slice(), &mut token);
        token
    }

    /// Public verification key sent at registration.
    pub fn public(&self) -> airc_crypto::Result<String> {
        Ok(BASE64.encode(
            &Registry::default()
                .get(PostQuantum::ID)?
                .sig_public(&self.secret)?
                .bytes,
        ))
    }

    /// Signs for the actual page origin. Guest proofs include the local key.
    pub fn prove(&self, origin: &str, challenge: &Challenge) -> airc_crypto::Result<String> {
        if challenge.id != self.id {
            return Err(airc_crypto::Error::InvalidKey);
        }
        let message = challenge.statement(origin, &self.public()?);
        Ok(BASE64.encode(
            Registry::default()
                .get(PostQuantum::ID)?
                .sign(&self.secret, &message)?
                .bytes,
        ))
    }
}

fn verification_key(key: &str) -> Option<PublicKey> {
    let public = PublicKey::new(PostQuantum::ID, BASE64.decode(key).ok()?);
    Registry::default()
        .get(PostQuantum::ID)
        .ok()?
        .validate_signing_key(&public)
        .ok()?;
    Some(public)
}

/// Whether a registration carries a canonical login verification key.
pub fn valid_key(key: &str) -> bool {
    verification_key(key).is_some()
}

/// Public terms of a guest offer at the time of reservation.
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Offer {
    /// Opaque offer identifier.
    pub id: LoginId,
    /// Fresh on replacement.
    pub revision: LoginId,
    /// Exact group token.
    pub group: String,
}

/// One connection's challenge. The server owns and consumes its own copy.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Challenge {
    /// Registered or reserved login.
    pub id: LoginId,
    /// Fresh connection nonce.
    pub nonce: [u8; 32],
    /// Present only when creating a guest.
    pub guest: Option<Offer>,
}

impl Challenge {
    fn statement(&self, origin: &str, key: &str) -> Vec<u8> {
        let mut out = b"airc/web-login/v1\0".to_vec();
        let purpose = if self.guest.is_some() {
            "guest-register"
        } else {
            "login"
        };
        let mut fields = vec![
            serde_json::json!(1),
            serde_json::json!(origin),
            serde_json::json!(purpose),
            serde_json::json!(self.id),
            serde_json::json!(self.nonce),
        ];
        if let Some(offer) = &self.guest {
            fields.extend([
                serde_json::json!(offer.id),
                serde_json::json!(offer.revision),
                serde_json::json!(offer.group),
                serde_json::json!(key),
            ]);
        }
        serde_json::to_writer(&mut out, &fields).expect("JSON primitives");
        out
    }

    /// Verifies one attempt against server-held fields and the approved origin.
    pub fn verify(self, origin: &str, key: &str, proof: &str) -> bool {
        let (Some(public), Ok(bytes)) = (verification_key(key), BASE64.decode(proof)) else {
            return false;
        };
        let signature = Signature::new(PostQuantum::ID, bytes);
        Registry::default().get(PostQuantum::ID).is_ok_and(|suite| {
            suite
                .verify(&public, &self.statement(origin, key), &signature)
                .is_ok()
        })
    }
}

mod wire;
pub use wire::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_is_canonical_and_separate_from_contact_and_invite() {
        let token = Token::generate([4; 16]).unwrap();
        let text = token.export();
        assert_eq!(text.len(), 71);
        assert_eq!(Token::parse(&text).unwrap().public(), token.public());
        for bad in [
            format!("{}=", text.as_str()),
            text[..70].to_owned(),
            text.replace("v1", "v2"),
            text.replace("web:v1.", "invite:"),
            text.replace("web:v1.", "contact:"),
            format!("{}+", &text[..70]),
        ] {
            assert!(Token::parse(&bad).is_none());
        }
    }

    #[test]
    fn v1_statements_match_the_wire_bytes() {
        let mut challenge = Challenge {
            id: std::array::from_fn(|i| i as u8),
            nonce: [255; 32],
            guest: None,
        };
        let origin = "https://chat.example:8443";
        let key = "AQ-_";
        let login = concat!(
            "airc/web-login/v1\0",
            r#"[1,"https://chat.example:8443","login",[0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15],"#,
            "[255,255,255,255,255,255,255,255,255,255,255,255,255,255,255,255,",
            "255,255,255,255,255,255,255,255,255,255,255,255,255,255,255,255]]",
        );
        assert_eq!(challenge.statement(origin, key), login.as_bytes());
        challenge.guest = Some(Offer {
            id: [5; 16],
            revision: [6; 16],
            group: "group".into(),
        });
        let guest = concat!(
            "airc/web-login/v1\0",
            r#"[1,"https://chat.example:8443","guest-register",[0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15],"#,
            "[255,255,255,255,255,255,255,255,255,255,255,255,255,255,255,255,",
            "255,255,255,255,255,255,255,255,255,255,255,255,255,255,255,255],",
            "[5,5,5,5,5,5,5,5,5,5,5,5,5,5,5,5],[6,6,6,6,6,6,6,6,6,6,6,6,6,6,6,6],",
            r#""group","AQ-_"]"#,
        );
        assert_eq!(challenge.statement(origin, key), guest.as_bytes());
    }

    #[test]
    fn proofs_bind_every_field_and_the_purpose() {
        let token = Token::parse(&format!("web:v1.{}", "A".repeat(64))).unwrap();
        let key = token.public().unwrap();
        let other = Token::generate(token.id).unwrap().public().unwrap();
        let origin = "https://chat.example";
        let login = Challenge {
            id: token.id,
            nonce: [3; 32],
            guest: None,
        };
        let guest = Challenge {
            guest: Some(Offer {
                id: [5; 16],
                revision: [6; 16],
                group: "group".into(),
            }),
            ..login
        };
        for c in [&login, &guest] {
            let proof = token.prove(origin, c).unwrap();
            assert!(c.clone().verify(origin, &key, &proof));
            assert!(!c.clone().verify(origin, &other, &proof));
            assert!(!c.clone().verify("https://other.example", &key, &proof));
            let mut changed = c.clone();
            changed.nonce[0] ^= 1;
            assert!(!changed.verify(origin, &key, &proof));
            let mut changed = c.clone();
            changed.id[0] ^= 1;
            assert!(!changed.verify(origin, &key, &proof));
            if let Some(offer) = &c.guest {
                assert!(!login.clone().verify(origin, &key, &proof));
                for o in [
                    Offer {
                        id: [7; 16],
                        ..offer.clone()
                    },
                    Offer {
                        revision: [7; 16],
                        ..offer.clone()
                    },
                    Offer {
                        group: "other".into(),
                        ..offer.clone()
                    },
                ] {
                    assert!(
                        !Challenge {
                            guest: Some(o),
                            ..*c
                        }
                        .verify(origin, &key, &proof)
                    );
                }
            }
        }
    }
}
