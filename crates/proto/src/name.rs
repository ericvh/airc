//! Advertised names: an identity's signed display name, carried in contact
//! tokens, invitations, and the name advertisement frame.

use airc_crypto::{PublicKey, Registry, SecretKey, Signature};
use serde::{Deserialize, Serialize};

use crate::encoding::{Family, check_name, encode};
use crate::{Error, Result, signing_input};

/// Signing domain of [`SignedName`].
pub const NAME_DOMAIN: &str = "airc/peer-name/v1";

/// Largest name advertisement frame, prefix included.
pub const MAX_NAME_FRAME_BYTES: usize = 8 * 1024;

const FRAMES: Family = Family {
    prefix: b"\0AIRC\x05",
    version: 1,
    max: MAX_NAME_FRAME_BYTES,
    what: "name advertisement frame",
    unsupported: "unsupported name advertisement frame",
};

/// An identity's display name, signed by the identity. A claim: not unique,
/// not verified, and never an address.
///
/// A name in a contact token or an invitation is signed without an endpoint
/// key; a name in a [`NameAdvertisement`] is signed with the sender's
/// endpoint key, so neither verifies in place of the other.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct SignedName {
    /// The identity that signed the name.
    pub identity: PublicKey,
    /// The name: what [`SignedName::check_name`] accepts.
    pub name: String,
    /// Revision of the card the name was taken from. A receiver keeps the
    /// highest revision per identity.
    pub revision: u64,
    /// Signature over the [`NameStatement`] in [`NAME_DOMAIN`].
    pub signature: Signature,
}

/// What a [`SignedName`] signs. Built by each end; never transmitted.
#[derive(Serialize)]
struct NameStatement<'a> {
    identity: &'a PublicKey,
    name: &'a str,
    revision: u64,
    /// The sender's endpoint key in a frame; absent in a token.
    endpoint: Option<&'a [u8]>,
}

impl SignedName {
    /// Checks a name as a card's display name is checked, at most
    /// [`crate::limits::MAX_NAME_BYTES`] bytes and not empty, and also
    /// refuses characters for which [`crate::text::acts`] is true, which a
    /// card accepts. A card whose display name fails this check is not
    /// advertised.
    pub fn check_name(name: &str) -> Result<()> {
        check_name("name", "name is empty", name)?;
        if name.chars().any(crate::text::acts) {
            return Err(Error::Invalid(
                "name contains a control or invisible character",
            ));
        }
        Ok(())
    }

    /// Signs `name` as `identity`, whose secret key is `secret`. `endpoint`
    /// is the sender's endpoint key for a frame and `None` for a token.
    pub fn sign(
        secret: &SecretKey,
        identity: &PublicKey,
        name: &str,
        revision: u64,
        endpoint: Option<&[u8]>,
        registry: &Registry,
    ) -> Result<Self> {
        Self::check_name(name)?;
        let input = Self::input(identity, name, revision, endpoint)?;
        let signature = registry
            .get(identity.suite)?
            .sign_as(secret, identity, &input)?
            .ok_or(Error::SignerMismatch)?;
        Ok(Self {
            identity: identity.clone(),
            name: name.to_owned(),
            revision,
            signature,
        })
    }

    /// Checks the name and verifies the signature, with `endpoint` as
    /// [`SignedName::sign`] takes it.
    pub fn verify(&self, endpoint: Option<&[u8]>, registry: &Registry) -> Result<()> {
        Self::check_name(&self.name)?;
        if self.signature.suite != self.identity.suite {
            return Err(Error::Invalid("name signature uses another suite"));
        }
        let suite = registry.get(self.identity.suite)?;
        suite.validate_signing_key(&self.identity)?;
        let input = Self::input(&self.identity, &self.name, self.revision, endpoint)?;
        suite.verify(&self.identity, &input, &self.signature)?;
        Ok(())
    }

    fn input(
        identity: &PublicKey,
        name: &str,
        revision: u64,
        endpoint: Option<&[u8]>,
    ) -> Result<Vec<u8>> {
        let statement = NameStatement {
            identity,
            name,
            revision,
            endpoint,
        };
        Ok(signing_input(NAME_DOMAIN, &encode(&statement)?))
    }
}

/// The name advertisement frame: the sender's endpoint key and its primary
/// identity's [`SignedName`], whose signature by the identity also covers
/// that endpoint key.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct NameAdvertisement {
    /// Endpoint key of the sender.
    #[serde(with = "airc_crypto::bytes")]
    pub endpoint: Vec<u8>,
    /// The name, signed with `endpoint`.
    pub name: SignedName,
}

impl NameAdvertisement {
    /// True for this frame family, including versions this build cannot
    /// open.
    pub fn recognizes(bytes: &[u8]) -> bool {
        FRAMES.recognizes(bytes)
    }

    /// Encodes one canonical bounded frame.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        FRAMES.encode(self)
    }

    /// Decodes one complete frame of the supported version and bounds.
    /// Nothing in it is authenticated until [`NameAdvertisement::open`].
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        FRAMES.decode(bytes)
    }

    /// The name, when the frame names `from`, the endpoint the transport
    /// authenticated, and its signature verifies over that endpoint key.
    pub fn open(&self, from: &[u8], registry: &Registry) -> Result<&SignedName> {
        if self.endpoint != from {
            return Err(Error::Invalid("name advertisement names another endpoint"));
        }
        self.name.verify(Some(&self.endpoint), registry)?;
        Ok(&self.name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use airc_crypto::suites::{Classic, Hybrid};
    use airc_crypto::{SeededEntropy, Suite};

    fn keys(seed: &[u8]) -> (SecretKey, PublicKey) {
        Classic.sig_keygen(&mut SeededEntropy::new(seed)).unwrap()
    }

    fn signed(endpoint: Option<&[u8]>) -> (SignedName, Registry) {
        let registry = Registry::default();
        let (secret, identity) = keys(b"name");
        let name = SignedName::sign(&secret, &identity, "Ada", 3, endpoint, &registry).unwrap();
        (name, registry)
    }

    #[test]
    fn a_name_verifies_only_for_its_endpoint_key_and_contents() {
        let (name, registry) = signed(None);
        name.verify(None, &registry).unwrap();
        assert!(name.verify(Some(&[1; 32]), &registry).is_err());

        let (framed, registry) = signed(Some(&[1; 32]));
        framed.verify(Some(&[1; 32]), &registry).unwrap();
        assert!(framed.verify(Some(&[2; 32]), &registry).is_err());
        assert!(framed.verify(None, &registry).is_err());

        for changed in [
            SignedName {
                name: "Eve".into(),
                ..name.clone()
            },
            SignedName {
                revision: 4,
                ..name.clone()
            },
            SignedName {
                identity: keys(b"other").1,
                ..name
            },
        ] {
            assert!(changed.verify(None, &registry).is_err());
        }
    }

    #[test]
    fn a_signature_in_another_domain_does_not_verify() {
        let registry = Registry::default();
        let (secret, identity) = keys(b"name");
        let (name, _) = signed(None);
        let statement = NameStatement {
            identity: &identity,
            name: "Ada",
            revision: 3,
            endpoint: None,
        };
        let payload = encode(&statement).unwrap();
        // The same statement in its own domain verifies.
        let own = Classic
            .sign(&secret, &signing_input(NAME_DOMAIN, &payload))
            .unwrap();
        SignedName {
            signature: own,
            ..name.clone()
        }
        .verify(None, &registry)
        .unwrap();
        for domain in ["airc/peer-name/v2", crate::PEER_AUTH_DOMAIN] {
            let signature = Classic
                .sign(&secret, &signing_input(domain, &payload))
                .unwrap();
            let forged = SignedName {
                signature,
                ..name.clone()
            };
            assert!(forged.verify(None, &registry).is_err(), "{domain}");
        }
    }

    #[test]
    fn names_failing_card_validation_are_refused() {
        let registry = Registry::default();
        let (secret, identity) = keys(b"name");
        let long = "a".repeat(crate::limits::MAX_NAME_BYTES + 1);
        for bad in ["", long.as_str(), "Ada\u{202e}", "A\nda", "\u{200b}Ada"] {
            assert!(
                SignedName::sign(&secret, &identity, bad, 1, None, &registry).is_err(),
                "{bad:?}"
            );
        }
        let longest = "é".repeat(crate::limits::MAX_NAME_BYTES / 2);
        SignedName::sign(&secret, &identity, &longest, 1, None, &registry).unwrap();

        // A received name is checked as well as its signature.
        let (mut name, registry) = signed(None);
        name.name = "Ada\u{0}".into();
        assert!(name.verify(None, &registry).is_err());
    }

    #[test]
    fn signing_needs_the_identity_s_own_key() {
        let registry = Registry::default();
        let (secret, _) = keys(b"name");
        let (_, other) = keys(b"other");
        assert_eq!(
            SignedName::sign(&secret, &other, "Ada", 1, None, &registry),
            Err(Error::SignerMismatch)
        );
    }

    #[test]
    fn a_frame_opens_only_for_the_authenticated_endpoint() {
        let registry = Registry::default();
        let (secret, identity) = Hybrid
            .sig_keygen(&mut SeededEntropy::new(b"hybrid"))
            .unwrap();
        let endpoint = vec![9; 32];
        let frame = NameAdvertisement {
            name: SignedName::sign(&secret, &identity, "Ada", 1, Some(&endpoint), &registry)
                .unwrap(),
            endpoint: endpoint.clone(),
        };
        let bytes = frame.to_bytes().unwrap();
        assert_eq!(&bytes[..7], b"\0AIRC\x05\x01");
        assert!(bytes.len() <= MAX_NAME_FRAME_BYTES);
        assert!(NameAdvertisement::recognizes(&bytes));
        let decoded = NameAdvertisement::from_bytes(&bytes).unwrap();
        assert_eq!(decoded.open(&endpoint, &registry).unwrap(), &frame.name);
        assert!(decoded.open(&[8; 32], &registry).is_err());

        // A frame that claims another endpoint for the same signed name.
        let moved = NameAdvertisement {
            endpoint: vec![8; 32],
            ..frame
        };
        assert!(moved.open(&[8; 32], &registry).is_err());

        let mut other_version = bytes.clone();
        other_version[6] = 2;
        assert!(NameAdvertisement::recognizes(&other_version));
        assert!(NameAdvertisement::from_bytes(&other_version).is_err());
        let mut trailing = bytes;
        trailing.push(0);
        assert!(NameAdvertisement::from_bytes(&trailing).is_err());
    }
}
