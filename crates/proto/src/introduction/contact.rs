//! The introducer attests to a one-use key. Only the chosen identity
//! signs the contact and its endpoint. No primary delegation is included.
use super::{Binding, Choice, Leg, Offer};
use crate::encoding::check_max;
use crate::keys::{open_once, seal_once};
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

/// Private opening of a contact commitment. Persist only under encryption.
#[derive(Serialize, Deserialize)]
pub struct Disclosure {
    /// Exact statement signed by the selected identity.
    pub contact: Signed<Contact>,
    /// Fresh local secret used to commit to that statement.
    pub salt: [u8; 32],
}

impl Disclosure {
    /// Derives the public offer without disclosing the chosen identity.
    pub fn offer(&self, registry: &Registry) -> Result<Offer> {
        let contact = self.contact.open(registry)?.value;
        Offer::new(
            contact.exchange,
            &self.salt,
            &encode(&self.contact)?,
            registry,
        )
    }

    fn verify(&self, expected: &Offer, expires_ms: u64, registry: &Registry) -> Result<Contact> {
        let contact = self.contact.open(registry)?.value;
        if contact.exchange != expected.exchange || contact.route.not_after_ms != expires_ms {
            return Err(Error::Invalid(
                "contact belongs to a different introduction",
            ));
        }
        expected.check_contact(&self.salt, &encode(&self.contact)?, registry)?;
        Ok(contact)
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
        if packet.version != 1 {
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
    pub fn seal_contact(
        &self,
        binding: &Signed<Binding>,
        disclosure: &Disclosure,
        now_ms: u64,
        registry: &Registry,
        entropy: &mut dyn Entropy,
    ) -> Result<Relay> {
        let (own, peer) = self.verified_pair(binding, now_ms, registry)?;
        let contact = disclosure.verify(&own.offer, own.request.expires_ms, registry)?;
        if (own.choice == Choice::Primary) != (contact.route.identity == own.request.recipient)
            || contact.route.identity == own.request.introducer
        {
            return Err(Error::Invalid("contact differs from identity choice"));
        }
        let (encapsulation, ciphertext) = seal_once(
            registry.get(peer.exchange.suite)?,
            CONTEXT,
            &peer.exchange,
            &encode(&(1_u8, &own.offer, &peer))?,
            &encode(disclosure)?,
            entropy,
        )?;
        let relay = Relay(Packet {
            version: 1,
            encapsulation,
            ciphertext,
        });
        relay.to_bytes()?;
        Ok(relay)
    }

    /// Authenticate the opposite participant's exact signed contact.
    /// Never infer a reference permission or initiate a connection here.
    pub fn open_contact(
        &self,
        binding: &Signed<Binding>,
        relay: &Relay,
        secret: &KemSecretKey,
        now_ms: u64,
        registry: &Registry,
    ) -> Result<Contact> {
        let relay = &relay.0;
        let (own, peer) = self.verified_pair(binding, now_ms, registry)?;
        let suite = registry.get(own.offer.exchange.suite)?;
        if suite.kem_public(secret)? != own.offer.exchange {
            return Err(Error::Invalid("wrong introduction exchange key"));
        }
        let plain = open_once(
            suite,
            CONTEXT,
            secret,
            &relay.encapsulation,
            &encode(&(1_u8, &peer, &own.offer))?,
            &relay.ciphertext,
        )?;
        let disclosure: Disclosure = decode_strict(&plain)?;
        let contact = disclosure.verify(&peer, own.request.expires_ms, registry)?;
        if contact.route.identity == own.request.recipient
            || contact.route.identity == own.request.introducer
        {
            return Err(Error::Invalid("invalid opposite introduction identity"));
        }
        Ok(contact)
    }
}
