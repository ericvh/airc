//! Bounded pages of a detached group lifecycle proof.

use airc_crypto::{Digest, PublicKey, Registry, SecretKey};
use serde::{Deserialize, Serialize};

use crate::encoding::{check_max, domain_hash, family};
use crate::{ChannelId, Error, Result, Signable, Signed, TransportKind, limits};

const DOMAIN: &str = "airc/channel-lifecycle-proof/v1";

family! {
    ARCHIVE_CLAIMS: b"\0AIRC\x0a", 1, limits::MAX_LIFECYCLE_CLAIM_BYTES, "archive claim";
    CLAIMS: b"\0AIRC\x09", 1, limits::MAX_DELETION_CLAIM_BYTES, "deletion claim";
    FRAMES: b"\0AIRC\x08", 1, limits::LIFECYCLE_PAGE_BYTES + 4096, "lifecycle exchange frame";
}

/// The exact proof offered for a group, including its current approvals.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
pub struct LifecycleProofRef {
    /// The group named by the proof.
    pub channel: ChannelId,
    /// Digest of the encoded proof in the group's suite.
    pub digest: Digest,
}

impl LifecycleProofRef {
    /// Identifies encoded proof bytes independently of their statement digest.
    pub fn new(channel: ChannelId, bytes: &[u8], registry: &Registry) -> Result<Self> {
        check_max(
            "lifecycle proof",
            limits::MAX_LIFECYCLE_PROOF_BYTES,
            bytes.len(),
        )?;
        let digest = domain_hash(registry, channel.suite(), DOMAIN, bytes)?;
        let reference = Self { channel, digest };
        reference.validate()?;
        Ok(reference)
    }

    fn validate(&self) -> Result<()> {
        let bytes = &self.digest.bytes;
        if self.channel.is_direct()
            || self.digest.suite != self.channel.suite()
            || bytes.is_empty()
            || bytes.len() != self.channel.digest().bytes.len()
            || bytes.len() > limits::MAX_DIGEST_BYTES
        {
            return Err(Error::Invalid("invalid lifecycle proof reference"));
        }
        Ok(())
    }
}

/// A holder's signed claim of applying the selected deletion after purge.
pub type DeletionClaim = LifecycleClaim<false>;

/// A holder's signed claim of applying the selected archive boundary.
pub type ArchiveClaim = LifecycleClaim<true>;

/// Shared claim fields. The action selects both the signature domain and
/// the frame family. The receiver checks the selected proof and route.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct LifecycleClaim<const ARCHIVE: bool> {
    /// Exact group and selected proof, including its approvals.
    pub proof: LifecycleProofRef,
    /// Application identity making the claim.
    pub signer: PublicKey,
    /// Transport of the reporting endpoint.
    pub transport: TransportKind,
    /// Endpoint authenticated by the transport.
    #[serde(with = "airc_crypto::bytes")]
    pub endpoint: Vec<u8>,
    /// Claimed issue time in Unix milliseconds.
    pub issued_ms: u64,
}

impl<const ARCHIVE: bool> Signable for LifecycleClaim<ARCHIVE> {
    const DOMAIN: &'static str = if ARCHIVE {
        "airc/archive-claim/v1"
    } else {
        "airc/deletion-claim/v1"
    };
    const MAX_PAYLOAD_BYTES: usize = limits::MAX_LIFECYCLE_CLAIM_BYTES;

    fn signer(&self) -> &PublicKey {
        &self.signer
    }

    fn validate(&self, registry: &Registry) -> Result<()> {
        self.proof.validate()?;
        super::check_group(&self.proof.channel, registry)?;
        if self.signer.suite != self.proof.channel.suite() || self.endpoint.is_empty() {
            return Err(Error::Invalid("invalid lifecycle claimant"));
        }
        check_max("node ID", limits::MAX_NODE_ID_BYTES, self.endpoint.len())
    }
}

impl<const ARCHIVE: bool> LifecycleClaim<ARCHIVE> {
    const FAMILY: crate::encoding::Family = if ARCHIVE { ARCHIVE_CLAIMS } else { CLAIMS };

    /// Identifies this detached frame family, including unsupported versions.
    pub fn recognizes(bytes: &[u8]) -> bool {
        Self::FAMILY.recognizes(bytes)
    }

    /// Signs and encodes one bounded claim.
    pub fn sign(&self, secret: &SecretKey, registry: &Registry) -> Result<Vec<u8>> {
        Self::FAMILY.encode(&Signed::seal(self, secret, registry)?)
    }

    /// Decodes and verifies the signature before returning the claim.
    pub fn from_bytes(bytes: &[u8], registry: &Registry) -> Result<Self> {
        let signed: Signed<Self> = Self::FAMILY.decode(bytes)?;
        Ok(signed.open(registry)?.value)
    }
}

/// Offers, requests, and pages of a lifecycle proof on an authenticated
/// group route. The detached proof supplies its own signatures.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum LifecycleExchange {
    /// Announces the selected proof.
    Offer(LifecycleProofRef),
    /// Asks for the page starting at `offset` in an offered proof.
    Read {
        /// The offered proof.
        proof: LifecycleProofRef,
        /// The requested byte offset.
        offset: u32,
    },
    /// A contiguous page whose bytes contribute to one exact proof.
    Page {
        /// The offered proof.
        proof: LifecycleProofRef,
        /// The first byte of this page.
        offset: u32,
        /// The length of the encoded proof.
        total: u32,
        /// The segment of the proof beginning at `offset`.
        #[serde(with = "airc_crypto::bytes")]
        bytes: Vec<u8>,
    },
    /// Confirms durable receipt before asking for archived history.
    Known(LifecycleProofRef),
}

impl LifecycleExchange {
    /// Whether this is a lifecycle frame, including unsupported versions.
    pub fn recognizes(bytes: &[u8]) -> bool {
        FRAMES.recognizes(bytes)
    }

    /// Encodes a bounded, canonical datagram.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        self.validate()?;
        FRAMES.encode(self)
    }

    /// Reads one bounded, canonical datagram in the supported version.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let frame: Self = FRAMES.decode(bytes)?;
        frame.validate()?;
        Ok(frame)
    }

    /// Proof and channel to which the frame belongs.
    pub fn proof(&self) -> &LifecycleProofRef {
        match self {
            Self::Offer(proof)
            | Self::Known(proof)
            | Self::Read { proof, .. }
            | Self::Page { proof, .. } => proof,
        }
    }

    fn validate(&self) -> Result<()> {
        self.proof().validate()?;
        match self {
            Self::Offer(_) | Self::Known(_) => {}
            Self::Read { offset, .. } => {
                if *offset as usize >= limits::MAX_LIFECYCLE_PROOF_BYTES
                    || !(*offset as usize).is_multiple_of(limits::LIFECYCLE_PAGE_BYTES)
                {
                    return Err(Error::Invalid("invalid lifecycle read offset"));
                }
            }
            Self::Page {
                offset,
                total,
                bytes,
                ..
            } => {
                check_max("lifecycle page", limits::LIFECYCLE_PAGE_BYTES, bytes.len())?;
                check_max(
                    "lifecycle proof",
                    limits::MAX_LIFECYCLE_PROOF_BYTES,
                    *total as usize,
                )?;
                let remaining = (*total as usize).saturating_sub(*offset as usize);
                if bytes.is_empty()
                    || !(*offset as usize).is_multiple_of(limits::LIFECYCLE_PAGE_BYTES)
                    || bytes.len() != remaining.min(limits::LIFECYCLE_PAGE_BYTES)
                {
                    return Err(Error::Invalid("lifecycle page is outside its proof"));
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use airc_crypto::suites::Classic;

    use super::*;

    #[test]
    fn claims_bind_the_endpoint_time_and_exact_proof_in_a_separate_family() {
        use airc_crypto::{
            SeededEntropy,
            suites::{Hybrid, PostQuantum},
        };
        let registry = Registry::default();
        for id in [Classic::ID, Hybrid::ID, PostQuantum::ID] {
            let suite = registry.get(id).unwrap();
            let (secret, signer) = suite.sig_keygen(&mut SeededEntropy::new(b"claim")).unwrap();
            let channel = ChannelId::Group(suite.hash(&[b"group"]));
            let claim = DeletionClaim {
                proof: LifecycleProofRef::new(channel, b"proof", &registry).unwrap(),
                signer,
                transport: TransportKind::InMemory,
                endpoint: vec![1],
                issued_ms: 10,
            };
            let bytes = claim.sign(&secret, &registry).unwrap();
            assert!(!LifecycleExchange::recognizes(&bytes));
            assert_eq!(DeletionClaim::from_bytes(&bytes, &registry).unwrap(), claim);
            assert_eq!(&bytes[..7], b"\0AIRC\x09\x01");
            let archive = ArchiveClaim {
                proof: claim.proof.clone(),
                signer: claim.signer.clone(),
                transport: claim.transport,
                endpoint: claim.endpoint.clone(),
                issued_ms: claim.issued_ms,
            };
            let mut archived = archive.sign(&secret, &registry).unwrap();
            assert_eq!(&archived[..7], b"\0AIRC\x0a\x01");
            assert_eq!(
                ArchiveClaim::from_bytes(&archived, &registry).unwrap(),
                archive
            );
            // Replacing the frame prefix cannot change the signed action.
            archived[5] = bytes[5];
            assert!(DeletionClaim::from_bytes(&archived, &registry).is_err());
            let signed: Signed<DeletionClaim> = CLAIMS.decode(&bytes).unwrap();
            let mut changed = claim.clone();
            changed.proof.digest = suite.hash(&[b"other proof"]);
            for altered in [
                changed,
                DeletionClaim {
                    endpoint: vec![2],
                    ..claim.clone()
                },
                DeletionClaim {
                    issued_ms: 11,
                    ..claim
                },
            ] {
                let forged = Signed::<DeletionClaim>::from_parts(
                    crate::encode(&altered).unwrap(),
                    signed.signature().clone(),
                );
                assert!(
                    DeletionClaim::from_bytes(&CLAIMS.encode(&forged).unwrap(), &registry).is_err()
                );
            }
            let mut future = bytes;
            future[6] += 1;
            assert!(DeletionClaim::from_bytes(&future, &registry).is_err());
        }
    }

    #[test]
    fn lifecycle_frames_bind_contiguous_pages_within_the_budget() {
        let channel = ChannelId::Group(Digest::new(Classic::ID, vec![1; 32]));
        let proof = LifecycleProofRef::new(channel, b"one proof", &Registry::default()).unwrap();
        let mut encoded = LifecycleExchange::Offer(proof.clone()).to_bytes().unwrap();
        assert_eq!(&encoded[..7], b"\0AIRC\x08\x01");
        assert_eq!(
            LifecycleExchange::from_bytes(&encoded),
            Ok(LifecycleExchange::Offer(proof.clone()))
        );
        encoded[6] += 1;
        assert!(LifecycleExchange::recognizes(&encoded));
        assert!(LifecycleExchange::from_bytes(&encoded).is_err());

        let page = |offset, total, len| LifecycleExchange::Page {
            proof: proof.clone(),
            offset,
            total,
            bytes: vec![1; len],
        };
        let page_bytes = u32::try_from(limits::LIFECYCLE_PAGE_BYTES).unwrap();
        let max_bytes = u32::try_from(limits::MAX_LIFECYCLE_PROOF_BYTES).unwrap();
        assert!(
            page(
                max_bytes - page_bytes,
                max_bytes,
                limits::LIFECYCLE_PAGE_BYTES
            )
            .to_bytes()
            .is_ok()
        );
        for invalid in [
            page(0, 1, 0),
            page(1, 1, 1),
            page(0, max_bytes + 1, 1),
            page(0, max_bytes, limits::LIFECYCLE_PAGE_BYTES + 1),
            page(0, max_bytes, 1),
        ] {
            assert!(invalid.to_bytes().is_err());
        }
    }
}
