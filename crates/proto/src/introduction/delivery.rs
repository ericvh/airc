//! Control frames separate from sync, chat history and mailbox replication.
//!
//! A capability states route-hint support in version 2 of the signed
//! statement, not in a new frame version. Version 2 appends the flag to
//! the version 1 payload and is signed in
//! `airc/introduction/capability/v2`; a capability without the flag is
//! version 1, byte for byte. Both travel in frame version 1. A build that
//! predates version 2 decodes the frame, then refuses the payload's
//! trailing byte in [`Signed::open`], and drops a frame it cannot open, as
//! it drops any frame it cannot open: the advertisement is lost to it and
//! nothing else changes. A sender that supports route hints therefore
//! also advertises version 1, for introducers that predate them. A new
//! frame version would have had the same effect on an older build and
//! would have made every other frame need a second version.
use super::{Binding, Confirmation, Decision, RefusalReceipt, Request, Revalidation};
use crate::encoding::{decode_flagged, encode_flagged, family, validate_digest};
use crate::keys::{open_once, seal_once};
use crate::{Error, Result, Signable, Signed, TransportBinding, decode_strict, encode, limits};
use airc_crypto::{
    Digest, Entropy, KemCiphertext, KemPublicKey, KemSecretKey, PublicKey, Registry, SecretKey,
};
use serde::{Deserialize, Serialize};

family! {
    FRAMES: b"\0AIRC\x0b", 1, limits::MAX_INTRODUCTION_FRAME_BYTES, "introduction frame";
}
const CONTEXT: &str = "airc introduction control v1";

/// Short-lived opt-in, proving the delivery key under the identity's signature.
#[derive(Clone, Serialize, Deserialize)]
pub struct Capability {
    /// Endpoint and exclusive expiry.
    pub route: TransportBinding,
    /// KEM key for sealed control traffic.
    pub kem: KemPublicKey,
    /// The identity can open a contact with route hints (version 2 of the
    /// statement; see the module documentation). Carried in the signed
    /// payload only: the plain encoding is the version 1 encoding.
    #[serde(skip)]
    pub route_hints: bool,
}

impl Signable for Capability {
    const DOMAIN: &'static str = "airc/introduction/capability/v1";
    const MAX_PAYLOAD_BYTES: usize = limits::MAX_INTRODUCTION_BYTES;
    fn signer(&self) -> &PublicKey {
        &self.route.identity
    }
    fn encode_payload(&self) -> Result<Vec<u8>> {
        encode_flagged(self, self.route_hints)
    }
    fn decode_payload(payload: &[u8]) -> Result<Self> {
        let (cap, route_hints) = decode_flagged::<Self>(payload)?;
        Ok(Self { route_hints, ..cap })
    }
    fn domain(&self) -> &'static str {
        if self.route_hints {
            "airc/introduction/capability/v2"
        } else {
            Self::DOMAIN
        }
    }
    fn validate(&self, registry: &Registry) -> Result<()> {
        self.route.validate(registry)?;
        if self.kem.suite != self.route.identity.suite {
            return Err(Error::Invalid("wrong introduction delivery suite"));
        }
        registry.get(self.kem.suite)?.validate_kem_key(&self.kem)?;
        Ok(())
    }
}

/// A private communication between the introducer and just one recipient.
#[derive(Serialize, Deserialize)]
pub struct Control {
    /// Participant signing this control.
    pub sender: PublicKey,
    /// Intended participant on the same leg.
    pub to: PublicKey,
    /// Digest of this leg's request only.
    pub request: Digest,
    /// Short transport lifetime, independent of the durable request deadline.
    pub until_ms: u64,
    /// One step of this exchange.
    pub message: Message,
}

impl Signable for Control {
    const DOMAIN: &'static str = "airc/introduction/control/v1";
    const MAX_PAYLOAD_BYTES: usize = limits::MAX_INTRODUCTION_FRAME_BYTES;
    fn signer(&self) -> &PublicKey {
        &self.sender
    }
    fn validate(&self, registry: &Registry) -> Result<()> {
        if self.sender == self.to
            || self.sender.suite != self.to.suite
            || self.request.suite != self.to.suite
        {
            return Err(Error::Invalid("wrong introduction participants"));
        }
        validate_digest(
            &self.request,
            registry,
            "invalid introduction request digest",
        )
    }
}

/// No free-form text, channel, message ID or link to the other participant.
#[derive(Serialize, Deserialize)]
pub enum Message {
    /// First or second generic request.
    Offer(Signed<Request>),
    /// A saved decision for the introducer only.
    Answer(Signed<Decision>),
    /// Outcome for the refusing leg.
    Receipt(Signed<RefusalReceipt>),
    /// Ask for a new local challenge after both approvals are durable.
    Ready,
    /// Ask the introducer to reconfirm the local decision.
    Challenge(Digest, [u8; 32]),
    /// Verify the opposite approval without revealing the original nonce.
    Check(Signed<Binding>, Digest),
    /// Evidence returned only to the introducer.
    Checked(Signed<Revalidation>),
    /// Fresh proof in answer to this recipient's challenge.
    Confirm(Signed<Binding>, Signed<Confirmation>),
    /// Encrypted chosen contact from a recipient to the introducer.
    Forward(#[serde(with = "airc_crypto::bytes")] Vec<u8>),
    /// The same opaque contact from the introducer to the other recipient.
    Deliver(#[serde(with = "airc_crypto::bytes")] Vec<u8>),
    /// This recipient has durably stored the opposite contact.
    Received,
    /// End a pending exchange without disclosing the reason.
    Closed,
    /// A restored acceptance needs a new, fully revalidated delivery.
    Retry,
    /// A pending request was closed without acknowledging a contact.
    Ended,
}

#[derive(Serialize, Deserialize)]
enum Packet {
    Advertise(Signed<Capability>),
    Sealed(KemCiphertext, #[serde(with = "airc_crypto::bytes")] Vec<u8>),
}

/// An authenticated introduction frame. The driver must also check its route.
pub enum Frame {
    /// A statement of support bound to the sender's endpoint.
    Advertise(Capability),
    /// A decrypted and signed message for one identity.
    Sealed(Control),
}

impl Frame {
    /// Identify the frame family, including unsupported versions.
    pub fn recognizes(bytes: &[u8]) -> bool {
        FRAMES.recognizes(bytes)
    }
    /// Prove support and ownership of the advertised route.
    pub fn advertise(cap: &Capability, secret: &SecretKey, registry: &Registry) -> Result<Vec<u8>> {
        FRAMES.encode(&Packet::Advertise(Signed::seal(cap, secret, registry)?))
    }
    /// Authenticate the sender and seal the whole statement to the selected capability.
    pub fn seal(
        control: &Control,
        secret: &SecretKey,
        to: &Capability,
        registry: &Registry,
        entropy: &mut dyn Entropy,
    ) -> Result<Vec<u8>> {
        if control.to != to.route.identity {
            return Err(Error::Invalid("wrong introduction destination"));
        }
        let signed = Signed::seal(control, secret, registry)?;
        let (kem, bytes) = seal_once(
            registry.get(to.kem.suite)?,
            CONTEXT,
            &to.kem,
            &encode(&control.to)?,
            &encode(&signed)?,
            entropy,
        )?;
        FRAMES.encode(&Packet::Sealed(kem, bytes))
    }
    /// Check bounds, version, recipient, encryption and signature.
    pub fn open(
        bytes: &[u8],
        me: &PublicKey,
        secret: &KemSecretKey,
        registry: &Registry,
    ) -> Result<Self> {
        match FRAMES.decode(bytes)? {
            Packet::Advertise(signed) => Ok(Self::Advertise(signed.open(registry)?.value)),
            Packet::Sealed(kem, bytes) => {
                let plain = open_once(
                    registry.get(me.suite)?,
                    CONTEXT,
                    secret,
                    &kem,
                    &encode(me)?,
                    &bytes,
                )?;
                let control = decode_strict::<Signed<Control>>(&plain)?
                    .open(registry)?
                    .value;
                if &control.to != me {
                    return Err(Error::Invalid("wrong introduction recipient"));
                }
                Ok(Self::Sealed(control))
            }
        }
    }
}
