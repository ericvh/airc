//! The introducer attests to a one-use key. Only the chosen identity
//! signs the contact and its endpoint. No primary delegation is included.
//!
//! Two versions of the chosen contact exist (ADR 0094). Version 1,
//! [`Contact`], is the endpoint and keys. Version 2, [`HintedContact`],
//! adds route hints: relay URLs signed with the rest. A contact without
//! route hints is version 1, so version 2 always names at least one. The
//! relay packet carries the version, 1 or 2, and binds it in the
//! encryption's associated data. A contact has no field for a direct
//! socket address.
use super::{Binding, Choice, Leg, Offer};
use crate::encoding::check_max;
use crate::keys::{open_once, seal_once};
use crate::text::AddressFault;
use crate::{
    Error, Result, Signable, Signed, TransportBinding, TransportKind, decode_strict, encode, limits,
};
use airc_crypto::{Entropy, KemCiphertext, KemPublicKey, KemSecretKey, PublicKey, Registry};
use serde::{Deserialize, Serialize};

const CONTEXT: &str = "airc introduction relay v1";

/// Signed by the selected contact identity, including its delivery key
/// and the one-use exchange key. The endpoint is a claim. Authenticate
/// the peer independently when connecting.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Contact {
    /// Chosen signing identity, endpoint and exclusive expiry.
    pub route: TransportBinding,
    /// Key for the direct channel, confirmed by the contact signature.
    pub kem_key: KemPublicKey,
    /// Single-use key named in this participant's approved offer.
    pub exchange: KemPublicKey,
}

impl Signable for Contact {
    const DOMAIN: &'static str = "airc/introduction/chosen-contact/v1";
    const MAX_PAYLOAD_BYTES: usize = limits::MAX_INTRODUCTION_BYTES;

    fn signer(&self) -> &PublicKey {
        &self.route.identity
    }

    fn validate(&self, registry: &Registry) -> Result<()> {
        self.route.validate(registry)?;
        if self.route.not_after_ms == 0
            || (self.route.transport == TransportKind::Iroh && self.route.node_id.len() != 32)
        {
            return Err(Error::Invalid("invalid introduction endpoint or deadline"));
        }
        let id = self.route.identity.suite;
        if self.kem_key.suite != id || self.exchange.suite != id || self.kem_key == self.exchange {
            return Err(Error::Invalid("invalid introduction contact keys"));
        }
        let suite = registry.get(id)?;
        suite.validate_signing_key(&self.route.identity)?;
        suite.validate_kem_key(&self.kem_key)?;
        suite.validate_kem_key(&self.exchange)?;
        Ok(())
    }
}

/// Version 2 of the chosen contact: version 1 and its route hints, signed
/// together by the chosen identity. The hints are claims, as the endpoint
/// is. Released only under a request whose [`Request::route_hints`] is set.
///
/// [`Request::route_hints`]: super::Request::route_hints
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HintedContact {
    /// The version 1 statement.
    pub contact: Contact,
    /// Distinct `http` or `https` relay URLs with a host: at least one, at
    /// most [`limits::MAX_ROUTE_HINTS`], each at most
    /// [`limits::MAX_ROUTE_HINT_BYTES`].
    pub route_hints: Vec<String>,
}

impl HintedContact {
    /// Checks one route hint as [`Signable::validate`] does: at most
    /// [`limits::MAX_ROUTE_HINT_BYTES`], an `http` or `https` URL in lower
    /// case with a host and without user information, query or fragment.
    pub fn check_hint(hint: &str) -> Result<()> {
        check_max("route hint", limits::MAX_ROUTE_HINT_BYTES, hint.len())?;
        crate::text::http_address(hint).map_err(|fault| match fault {
            AddressFault::Scheme => Error::Invalid("route hint is not HTTP or HTTPS"),
            AddressFault::Shape => Error::Invalid("route hint is not a plain relay address"),
        })
    }

    /// Checks a list of route hints as [`Signable::validate`] does, except
    /// that the list may be empty: at most [`limits::MAX_ROUTE_HINTS`],
    /// distinct, each as [`HintedContact::check_hint`] checks it.
    pub fn check_hints(route_hints: &[String]) -> Result<()> {
        check_max("route hints", limits::MAX_ROUTE_HINTS, route_hints.len())?;
        for (i, hint) in route_hints.iter().enumerate() {
            Self::check_hint(hint)?;
            if route_hints[..i].contains(hint) {
                return Err(Error::Invalid("duplicate route hint"));
            }
        }
        Ok(())
    }
}

impl Signable for HintedContact {
    const DOMAIN: &'static str = "airc/introduction/chosen-contact/v2";
    const MAX_PAYLOAD_BYTES: usize = limits::MAX_INTRODUCTION_BYTES;

    fn signer(&self) -> &PublicKey {
        &self.contact.route.identity
    }

    fn validate(&self, registry: &Registry) -> Result<()> {
        self.contact.validate(registry)?;
        if self.route_hints.is_empty() {
            return Err(Error::Invalid("a hinted contact names no route hint"));
        }
        Self::check_hints(&self.route_hints)
    }
}

/// A version of the chosen-contact statement: [`Contact`] or
/// [`HintedContact`].
pub trait ChosenContact: Signable + sealed::Sealed {
    /// The version 1 statement.
    fn contact(&self) -> &Contact;
    /// Route hints: none in version 1.
    fn route_hints(&self) -> &[String];
}

impl ChosenContact for Contact {
    fn contact(&self) -> &Contact {
        self
    }
    fn route_hints(&self) -> &[String] {
        &[]
    }
}

impl ChosenContact for HintedContact {
    fn contact(&self) -> &Contact {
        &self.contact
    }
    fn route_hints(&self) -> &[String] {
        &self.route_hints
    }
}

mod sealed {
    pub trait Sealed {}
    impl Sealed for super::Contact {}
    impl Sealed for super::HintedContact {}
}

/// Private opening of a contact commitment. Persist only under encryption.
/// `C` is the version of the contact: [`Contact`] unless it carries route
/// hints.
#[derive(Serialize, Deserialize)]
#[serde(bound = "")]
pub struct Disclosure<C = Contact> {
    /// Exact statement signed by the selected identity.
    pub contact: Signed<C>,
    /// Fresh local secret used to commit to that statement.
    pub salt: [u8; 32],
}

impl<C: ChosenContact> Disclosure<C> {
    /// Derives the public offer without disclosing the chosen identity.
    pub fn offer(&self, registry: &Registry) -> Result<Offer> {
        let contact = self.contact.open(registry)?.value;
        Offer::new(
            contact.contact().exchange.clone(),
            &self.salt,
            &encode(&self.contact)?,
            registry,
        )
    }

    fn verify(&self, expected: &Offer, expires_ms: u64, registry: &Registry) -> Result<C> {
        let opened = self.contact.open(registry)?.value;
        let contact = opened.contact();
        if contact.exchange != expected.exchange || contact.route.not_after_ms != expires_ms {
            return Err(Error::Invalid(
                "contact belongs to a different introduction",
            ));
        }
        expected.check_contact(&self.salt, &encode(&self.contact)?, registry)?;
        Ok(opened)
    }
}

/// Opaque payload for the introducer to relay. The two signed decisions,
/// choices, link salt and routing identities are absent from the framing.
#[derive(Clone)]
pub struct Relay(Packet);

#[derive(Clone, Serialize, Deserialize)]
struct Packet {
    version: u8,
    encapsulation: KemCiphertext,
    #[serde(with = "airc_crypto::bytes")]
    ciphertext: Vec<u8>,
}

impl Relay {
    /// Bound the wire input before the canonical decoder allocates payloads.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        check_max(
            "introduction relay",
            limits::MAX_INTRODUCTION_BYTES,
            bytes.len(),
        )?;
        let packet: Packet = decode_strict(bytes)?;
        if !matches!(packet.version, 1 | 2) {
            return Err(Error::Invalid("unsupported introduction relay version"));
        }
        Ok(Self(packet))
    }

    /// Canonical versioned bytes to retain for a delivery retry.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let bytes = encode(&self.0)?;
        check_max(
            "introduction relay",
            limits::MAX_INTRODUCTION_BYTES,
            bytes.len(),
        )?;
        Ok(bytes)
    }
}

impl Leg<'_> {
    /// Seal the committed contact to the other participant after verifying
    /// the introducer's binding. The caller must first check durable consent
    /// and verify that private keys and endpoints were provisioned separately.
    /// A [`HintedContact`] needs a request with
    /// [`Request::route_hints`](super::Request::route_hints) set.
    pub fn seal_contact<C: ChosenContact>(
        &self,
        binding: &Signed<Binding>,
        disclosure: &Disclosure<C>,
        now_ms: u64,
        registry: &Registry,
        entropy: &mut dyn Entropy,
    ) -> Result<Relay> {
        let (own, peer) = self.verified_pair(binding, now_ms, registry)?;
        let opened = disclosure.verify(&own.offer, own.request.expires_ms, registry)?;
        let contact = opened.contact();
        if (own.choice == Choice::Primary) != (contact.route.identity == own.request.recipient)
            || contact.route.identity == own.request.introducer
        {
            return Err(Error::Invalid("contact differs from identity choice"));
        }
        let version = if opened.route_hints().is_empty() {
            1
        } else if own.request.route_hints {
            2
        } else {
            return Err(Error::Invalid(
                "route hints not agreed for this introduction",
            ));
        };
        let (encapsulation, ciphertext) = seal_once(
            registry.get(peer.exchange.suite)?,
            CONTEXT,
            &peer.exchange,
            &encode(&(version, &own.offer, &peer))?,
            &encode(disclosure)?,
            entropy,
        )?;
        let relay = Relay(Packet {
            version,
            encapsulation,
            ciphertext,
        });
        relay.to_bytes()?;
        Ok(relay)
    }

    /// Authenticate the opposite participant's exact signed contact and
    /// return it with its route hints: none from a version 1 relay. A
    /// version 2 relay needs a request with
    /// [`Request::route_hints`](super::Request::route_hints) set.
    /// Never infer a reference permission or initiate a connection here.
    pub fn open_contact(
        &self,
        binding: &Signed<Binding>,
        relay: &Relay,
        secret: &KemSecretKey,
        now_ms: u64,
        registry: &Registry,
    ) -> Result<(Contact, Vec<String>)> {
        let relay = &relay.0;
        let (own, peer) = self.verified_pair(binding, now_ms, registry)?;
        let suite = registry.get(own.offer.exchange.suite)?;
        if suite.kem_public(secret)? != own.offer.exchange {
            return Err(Error::Invalid("wrong introduction exchange key"));
        }
        if relay.version == 2 && !own.request.route_hints {
            return Err(Error::Invalid(
                "route hints not agreed for this introduction",
            ));
        }
        let plain = open_once(
            suite,
            CONTEXT,
            secret,
            &relay.encapsulation,
            &encode(&(relay.version, &peer, &own.offer))?,
            &relay.ciphertext,
        )?;
        let (contact, route_hints) = if relay.version == 1 {
            let disclosure: Disclosure = decode_strict(&plain)?;
            let contact = disclosure.verify(&peer, own.request.expires_ms, registry)?;
            (contact, Vec::new())
        } else {
            let disclosure: Disclosure<HintedContact> = decode_strict(&plain)?;
            let hinted = disclosure.verify(&peer, own.request.expires_ms, registry)?;
            (hinted.contact, hinted.route_hints)
        };
        if contact.route.identity == own.request.recipient
            || contact.route.identity == own.request.introducer
        {
            return Err(Error::Invalid("invalid opposite introduction identity"));
        }
        Ok((contact, route_hints))
    }
}
