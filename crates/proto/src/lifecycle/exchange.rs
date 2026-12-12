//! Bounded pages of a detached group lifecycle proof.

use airc_crypto::{Digest, Registry};
use serde::{Deserialize, Serialize};

use crate::encoding::{check_max, domain_hash, family};
use crate::{ChannelId, Error, Result, limits};

const DOMAIN: &str = "airc/channel-lifecycle-proof/v1";

family! {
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
