//! Detached evidence for one private introduction (ADR 0078).
//!
//! The coordinator stores signed requests and decisions in an encrypted
//! journal row. No DM or sync frame carries them. A successful check
//! authenticates evidence only. It cannot establish that a request is still
//! pending, that an agent has owner permission or that a commit is durable.
//! The coordinator must check those facts before signing either binding.
//! Only a binding and its sealed contact may cross to the other leg.

mod consent;
mod contact;
/// Authenticated, versioned introduction traffic.
pub mod delivery;
pub use consent::{Confirmation, Permission, RefusalOutcome, RefusalReceipt, Revalidation};
pub use contact::{ChosenContact, Contact, Disclosure, HintedContact, Relay};

use airc_crypto::{Digest, KemPublicKey, PublicKey, Registry};
use serde::{Deserialize, Serialize};

use crate::encoding::{decode_flagged, domain_hash, encode_flagged, validate_digest};
use crate::{Error, Result, Signable, Signed, encode};

/// The first request privately commits to the second recipient and nonce.
/// The second request refers back to that first signed approval.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Link {
    /// Opaque commitment. Only the coordinator retains the opening.
    First(Digest),
    /// ID of the first signed approval.
    Second(Digest),
}

impl Link {
    /// Pin the intended second leg before seeking the first approval.
    /// Use an independent, fresh secret salt and never send it to either party.
    pub fn first(
        recipient: &PublicKey,
        nonce: &[u8; 32],
        salt: &[u8; 32],
        introducer: &PublicKey,
        registry: &Registry,
    ) -> Result<Self> {
        if *salt == [0; 32] || *nonce == [0; 32] || recipient == introducer {
            return Err(Error::Invalid("invalid intended introduction leg"));
        }
        registry
            .get(recipient.suite)?
            .validate_signing_key(recipient)?;
        Ok(Self::First(domain_hash(
            registry,
            introducer.suite,
            "airc/introduction/intended/v1",
            &encode(&(introducer, recipient, nonce, salt))?,
        )?))
    }
}

/// A generic introduction request, private to one recipient and the introducer.
/// No version has a preview, conversation reference or free text.
///
/// Version 1 is the request without [`Request::route_hints`]. Version 2
/// appends the flag to the version 1 payload and is signed in
/// `airc/introduction/request/v2`. A request whose flag is false is
/// version 1, with the payload, ID and signature it always had; a
/// version 2 payload that carries false is not canonical. A build that
/// predates version 2 refuses its trailing byte.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    /// Verified participant arranging the introduction.
    pub introducer: PublicKey,
    /// Sole recipient of this request.
    pub recipient: PublicKey,
    /// Fresh random identifier for this leg only.
    pub nonce: [u8; 32],
    /// Exclusive expiration time in Unix milliseconds.
    pub expires_ms: u64,
    /// Commitment to the intended second leg or the first signed acceptance.
    pub link: Link,
    /// Both recipients advertised route-hint support, so either may
    /// release a contact with route hints, a [`HintedContact`]. The
    /// introducer sets it for both requests of an exchange or for
    /// neither. Carried in the signed payload only: the plain encoding of
    /// a request is the version 1 encoding.
    #[serde(skip)]
    pub route_hints: bool,
}

impl Signable for Request {
    const DOMAIN: &'static str = "airc/introduction/request/v1";
    const MAX_PAYLOAD_BYTES: usize = crate::limits::MAX_INTRODUCTION_BYTES;
    fn signer(&self) -> &PublicKey {
        &self.introducer
    }
    fn encode_payload(&self) -> Result<Vec<u8>> {
        encode_flagged(self, self.route_hints)
    }
    fn decode_payload(payload: &[u8]) -> Result<Self> {
        let (request, route_hints) = decode_flagged::<Self>(payload)?;
        Ok(Self {
            route_hints,
            ..request
        })
    }
    fn domain(&self) -> &'static str {
        if self.route_hints {
            "airc/introduction/request/v2"
        } else {
            Self::DOMAIN
        }
    }
    fn validate(&self, registry: &Registry) -> Result<()> {
        if self.introducer == self.recipient || self.expires_ms == 0 || self.nonce == [0; 32] {
            return Err(Error::Invalid("invalid introduction request"));
        }
        for key in [&self.introducer, &self.recipient] {
            registry.get(key.suite)?.validate_signing_key(key)?;
        }
        let (Link::First(id) | Link::Second(id)) = &self.link;
        validate_digest(id, registry, "invalid introduction link")
    }
}

/// Material that the introducer may attest to without forwarding an identity.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offer {
    /// Independent, single-use encapsulation key for this exchange.
    pub exchange: KemPublicKey,
    /// Commitment to the exact contact and fresh secret salt.
    pub commitment: Digest,
}

impl Offer {
    /// Commits to a canonical contact. Keep the salt and contact local until
    /// both participants consent. The contact format must be validated by
    /// the caller, including independence from the primary for a private choice.
    pub fn new(
        exchange: KemPublicKey,
        salt: &[u8; 32],
        contact: &[u8],
        registry: &Registry,
    ) -> Result<Self> {
        if *salt == [0; 32] || contact.is_empty() {
            return Err(Error::Invalid("missing introduction contact or salt"));
        }
        crate::encoding::check_max(
            "introduction contact",
            crate::limits::MAX_INTRODUCTION_BYTES,
            contact.len(),
        )?;
        registry.get(exchange.suite)?.validate_kem_key(&exchange)?;
        let commitment = domain_hash(
            registry,
            exchange.suite,
            "airc/introduction/contact/v1",
            &encode(&(&exchange, salt, contact))?,
        )?;
        Ok(Self {
            exchange,
            commitment,
        })
    }

    /// Checks the disclosed contact against this exact offer.
    pub fn check_contact(
        &self,
        salt: &[u8; 32],
        contact: &[u8],
        registry: &Registry,
    ) -> Result<()> {
        if Self::new(self.exchange.clone(), salt, contact, registry)? != *self {
            return Err(Error::Invalid(
                "introduction contact differs from commitment",
            ));
        }
        Ok(())
    }

    fn validate(&self, registry: &Registry) -> Result<()> {
        if self.exchange.suite != self.commitment.suite {
            return Err(Error::Invalid("introduction offer suite mismatch"));
        }
        registry
            .get(self.exchange.suite)?
            .validate_kem_key(&self.exchange)?;
        validate_digest(
            &self.commitment,
            registry,
            "invalid introduction commitment",
        )
    }
}

/// The contact selected locally. This choice is never sent to the other participant.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Choice {
    /// Use the selected primary contact.
    Primary,
    /// Use a separate, independent contact.
    Private,
}

/// The recipient's signed decision, private to this leg.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decision {
    /// Participant answering the request.
    pub recipient: PublicKey,
    /// Exact signed request ID, including recipient, introducer, nonce and expiry.
    pub request: Digest,
    /// Absence means decline. Silence produces no decision.
    pub acceptance: Option<(Choice, Offer)>,
    /// Explicit trust for this request alone. Acceptance supplies no default.
    pub trusted_introducer: Option<PublicKey>,
}

impl Signable for Decision {
    const DOMAIN: &'static str = "airc/introduction/decision/v1";
    const MAX_PAYLOAD_BYTES: usize = crate::limits::MAX_INTRODUCTION_BYTES;
    fn signer(&self) -> &PublicKey {
        &self.recipient
    }
    fn validate(&self, registry: &Registry) -> Result<()> {
        registry
            .get(self.recipient.suite)?
            .validate_signing_key(&self.recipient)?;
        validate_digest(&self.request, registry, "invalid introduction request ID")?;
        if let Some((_, offer)) = &self.acceptance {
            offer.validate(registry)?;
        }
        if let Some(key) = &self.trusted_introducer {
            if self.acceptance.is_none() {
                return Err(Error::Invalid("a decline cannot grant trust"));
            }
            registry.get(key.suite)?.validate_signing_key(key)?;
        }
        Ok(())
    }
}

/// A coordinator's attestation for one leg. The decision ID binds the
/// addressee's own offer. No peer routing identity or signature is attached.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Binding {
    /// Introducer the recipient must have explicitly trusted.
    pub introducer: PublicKey,
    /// The recipient's own decision, bound to its signed request.
    pub decision: Digest,
    /// The other participant's single-use key and contact commitment.
    pub peer: Offer,
}
impl Signable for Binding {
    const DOMAIN: &'static str = "airc/introduction/binding/v1";
    const MAX_PAYLOAD_BYTES: usize = crate::limits::MAX_INTRODUCTION_BYTES;
    fn signer(&self) -> &PublicKey {
        &self.introducer
    }
    fn validate(&self, registry: &Registry) -> Result<()> {
        registry
            .get(self.introducer.suite)?
            .validate_signing_key(&self.introducer)?;
        validate_digest(&self.decision, registry, "invalid introduction decision ID")?;
        self.peer.validate(registry)
    }
}

/// Locally held correspondence. Never forward it to the opposite leg.
pub struct Leg<'a> {
    /// Exact request retained by this participant.
    pub request: &'a Signed<Request>,
    /// Exact decision retained by this participant.
    pub decision: &'a Signed<Decision>,
}

struct Accepted {
    request: Request,
    id: Digest,
    offer: Offer,
    choice: Choice,
}

impl Leg<'_> {
    fn accepted(&self, now_ms: u64, registry: &Registry) -> Result<Accepted> {
        let request = self.request.open(registry)?;
        let decision = self.decision.open(registry)?;
        if request.value.expires_ms <= now_ms {
            return Err(Error::Invalid("introduction expired"));
        }
        if decision.value.recipient != request.value.recipient
            || decision.value.request != request.id
        {
            return Err(Error::Invalid("decision does not answer this introduction"));
        }
        let (choice, offer) = decision
            .value
            .acceptance
            .ok_or(Error::Invalid("introduction declined"))?;
        if decision.value.trusted_introducer.as_ref() != Some(&request.value.introducer) {
            return Err(Error::Invalid("introducer not trusted for this request"));
        }
        Ok(Accepted {
            request: request.value,
            id: decision.id,
            choice,
            offer,
        })
    }

    /// Verify consent and open the intended leg before notifying its recipient.
    /// The new request inherits the first request's introducer, expiry
    /// and route-hint flag.
    pub fn second_request(
        &self,
        recipient: PublicKey,
        nonce: [u8; 32],
        salt: &[u8; 32],
        now_ms: u64,
        registry: &Registry,
    ) -> Result<Request> {
        let first = self.accepted(now_ms, registry)?;
        let intended = Link::first(
            &recipient,
            &nonce,
            salt,
            &first.request.introducer,
            registry,
        )?;
        if first.request.link != intended
            || first.request.recipient == recipient
            || first.request.nonce == nonce
        {
            return Err(Error::Invalid("unrelated introduction decisions"));
        }
        Ok(Request {
            introducer: first.request.introducer,
            recipient,
            nonce,
            expires_ms: first.request.expires_ms,
            link: Link::Second(first.id),
            route_hints: first.request.route_hints,
        })
    }

    /// Authenticates the coordinator's statement against the recipient's
    /// local decision. Check durable status separately before any disclosure.
    pub fn verify_binding(
        &self,
        binding: &Signed<Binding>,
        now_ms: u64,
        registry: &Registry,
    ) -> Result<Offer> {
        self.verified_pair(binding, now_ms, registry)
            .map(|(_, peer)| peer)
    }

    fn verified_pair(
        &self,
        binding: &Signed<Binding>,
        now_ms: u64,
        registry: &Registry,
    ) -> Result<(Accepted, Offer)> {
        let own = self.accepted(now_ms, registry)?;
        let binding = binding.open(registry)?.value;
        if binding.introducer != own.request.introducer
            || binding.decision != own.id
            || binding.peer.exchange.suite != own.offer.exchange.suite
            || binding.peer.exchange == own.offer.exchange
        {
            return Err(Error::Invalid(
                "introduction binding does not match this leg",
            ));
        }
        Ok((own, binding.peer))
    }
}

/// Checks the two signed decisions and returns unsigned attestations in
/// request order. The coordinator opens the first request with its private
/// salt and must atomically consume both approvals before signing. This
/// function performs no delivery or state transition.
pub fn bindings(
    first: Leg<'_>,
    second: Leg<'_>,
    salt: &[u8; 32],
    now_ms: u64,
    registry: &Registry,
) -> Result<[Binding; 2]> {
    let a = first.accepted(now_ms, registry)?;
    let b = second.accepted(now_ms, registry)?;
    let intended = Link::first(
        &b.request.recipient,
        &b.request.nonce,
        salt,
        &b.request.introducer,
        registry,
    )?;
    if a.request.link != intended
        || !matches!(&b.request.link, Link::Second(previous) if previous == &a.id)
        || a.request.introducer != b.request.introducer
        || a.request.recipient == b.request.recipient
        || a.request.expires_ms != b.request.expires_ms
        || a.request.route_hints != b.request.route_hints
        || a.request.nonce == b.request.nonce
        || a.offer.exchange.suite != b.offer.exchange.suite
        || a.offer.exchange == b.offer.exchange
    {
        return Err(Error::Invalid("unrelated introduction decisions"));
    }
    Ok([
        Binding {
            introducer: a.request.introducer,
            decision: a.id,
            peer: b.offer,
        },
        Binding {
            introducer: b.request.introducer,
            decision: b.id,
            peer: a.offer,
        },
    ])
}
