//! Independently versioned frames that carry cutover evidence between
//! endpoints sharing a source channel.

use serde::{Deserialize, Serialize};

use super::MigrationId;
use crate::encoding::check_max;
use crate::{ChannelId, Error, Result, decode_strict, encode, limits};

const FAMILY: &[u8] = b"\0AIRC\x04";
const VERSION: u8 = 1;
const MAX_FRAME_BYTES: usize = limits::MIGRATION_PAGE_BYTES + 4096;

/// Offers, requests, and pages of the evidence of certified cutovers. The
/// evidence authenticates itself against the receiver's pinned policy and
/// replica, so the frames carry no signature.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MigrationExchange {
    /// The cutovers of a source channel whose evidence the sender holds.
    Offer {
        /// The source channel.
        source: ChannelId,
        /// The cutovers applied or held disputed for it.
        cutovers: Vec<MigrationId>,
    },
    /// Requests the evidence of one cutover from a byte offset.
    Read {
        /// The source channel.
        source: ChannelId,
        /// The cutover.
        cutover: MigrationId,
        /// Zero-based position of the first requested byte.
        offset: u32,
    },
    /// Bytes of one cutover's encoded evidence.
    Page {
        /// The source channel.
        source: ChannelId,
        /// The cutover.
        cutover: MigrationId,
        /// Position of the first byte in the evidence.
        offset: u32,
        /// Length of the whole encoded evidence.
        total: u32,
        /// At most [`limits::MIGRATION_PAGE_BYTES`] bytes. An empty page
        /// says the evidence is unavailable.
        bytes: Vec<u8>,
    },
}

impl MigrationExchange {
    /// True for this frame family, including versions this build cannot open.
    pub fn recognizes(bytes: &[u8]) -> bool {
        bytes.starts_with(FAMILY)
    }

    /// Encodes one canonical bounded frame.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        self.validate()?;
        let mut bytes = FAMILY.to_vec();
        bytes.push(VERSION);
        bytes.extend(encode(self)?);
        check_max("migration exchange frame", MAX_FRAME_BYTES, bytes.len())?;
        Ok(bytes)
    }

    /// Opens one complete frame under the supported version and bounds.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        check_max("migration exchange frame", MAX_FRAME_BYTES, bytes.len())?;
        let Some((&VERSION, body)) = bytes.strip_prefix(FAMILY).and_then(<[u8]>::split_first)
        else {
            return Err(Error::Invalid("unsupported migration exchange frame"));
        };
        let frame: Self = decode_strict(body)?;
        frame.validate()?;
        Ok(frame)
    }

    /// The source channel the frame concerns.
    pub fn source(&self) -> &ChannelId {
        match self {
            Self::Offer { source, .. } | Self::Read { source, .. } | Self::Page { source, .. } => {
                source
            }
        }
    }

    fn validate(&self) -> Result<()> {
        let digest = |id: &MigrationId| {
            check_max(
                "migration ID digest",
                limits::MAX_MIGRATION_DIGEST_BYTES,
                id.0.bytes.len(),
            )
        };
        match self {
            Self::Offer { cutovers, .. } => {
                check_max(
                    "offered cutovers",
                    limits::MAX_OFFERED_CUTOVERS,
                    cutovers.len(),
                )?;
                cutovers.iter().try_for_each(digest)?;
            }
            Self::Read { cutover, .. } => digest(cutover)?,
            Self::Page {
                cutover,
                offset,
                total,
                bytes,
                ..
            } => {
                digest(cutover)?;
                check_max("migration page", limits::MIGRATION_PAGE_BYTES, bytes.len())?;
                let total = *total as usize;
                check_max(
                    "migration evidence",
                    limits::MAX_MIGRATION_TRANSFER_BYTES,
                    total,
                )?;
                if (*offset as usize).saturating_add(bytes.len()) > total {
                    return Err(Error::Invalid("migration page past its evidence"));
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use airc_crypto::{Digest, suites::Classic};

    use super::*;
    use crate::{VersionNotice, Wire};

    #[test]
    fn migration_frames_are_independent_and_bounded() {
        let source = ChannelId::Group(Digest::new(Classic::ID, vec![1; 32]));
        let cutover = MigrationId(Digest::new(Classic::ID, vec![2; 32]));
        let offer = MigrationExchange::Offer {
            source: source.clone(),
            cutovers: vec![cutover.clone()],
        };
        let mut bytes = offer.to_bytes().unwrap();
        assert_eq!(&bytes[..7], b"\0AIRC\x04\x01");
        assert_eq!(MigrationExchange::from_bytes(&bytes), Ok(offer.clone()));
        assert_eq!(offer.source(), &source);
        assert!(Wire::from_bytes(&bytes).is_err());
        assert_eq!(VersionNotice::from_bytes(&bytes), None);
        assert!(!crate::owner::OwnerExchange::recognizes(&bytes));
        bytes[6] += 1;
        assert!(MigrationExchange::recognizes(&bytes));
        assert!(MigrationExchange::from_bytes(&bytes).is_err());

        let page = |offset: u32, total: u32, bytes: Vec<u8>| MigrationExchange::Page {
            source: source.clone(),
            cutover: cutover.clone(),
            offset,
            total,
            bytes,
        };
        assert!(page(0, 4, vec![1; 4]).to_bytes().is_ok());
        for wrong in [
            page(2, 4, vec![1; 4]),
            page(0, u32::MAX, vec![1]),
            page(0, 4 << 20, vec![1; limits::MIGRATION_PAGE_BYTES + 1]),
            MigrationExchange::Offer {
                source: source.clone(),
                cutovers: vec![cutover.clone(); limits::MAX_OFFERED_CUTOVERS + 1],
            },
        ] {
            assert!(wrong.to_bytes().is_err());
            let mut raw = b"\0AIRC\x04\x01".to_vec();
            raw.extend(encode(&wrong).unwrap());
            assert!(MigrationExchange::from_bytes(&raw).is_err());
        }
    }
}
