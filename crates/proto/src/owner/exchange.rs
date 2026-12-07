//! Independently versioned owner history frames carried by the peer transport.

use serde::{Deserialize, Serialize};

use super::{OwnerId, OwnerRecordId};
use crate::encoding::check_max;
use crate::{Error, Result, decode_strict, encode, limits};

const FAMILY: &[u8] = b"\0AIRC\x02";
const VERSION: u8 = 1;
const MAX_FRAME_BYTES: usize = 1024 * 1024;
const MAX_DIGEST_BYTES: usize = 64;

/// Request and response frames for a contact's detached owner history.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum OwnerExchange {
    /// Requests the next known tip in ID order.
    List {
        /// Pinned enrollment being looked up.
        owner: OwnerId,
        /// Exclusive tip cursor. An empty cursor starts the listing.
        after: Option<OwnerRecordId>,
        /// Verified prefixes held by the contact, most recent first.
        have: Vec<OwnerRecordId>,
    },
    /// One tip from the listing, or its end.
    Tip {
        /// Enrollment from the request.
        owner: OwnerId,
        /// Cursor from the request.
        after: Option<OwnerRecordId>,
        /// Next tip, if the provider has a later one.
        tip: Option<OwnerRecordId>,
        /// A requested prefix present in that path.
        shared: Option<OwnerRecordId>,
    },
    /// Requests a page of one immutable history path.
    Read {
        /// Pinned enrollment being looked up.
        owner: OwnerId,
        /// Tip of the path in the listing.
        tip: OwnerRecordId,
        /// Zero-based position of the first requested record.
        offset: u32,
    },
    /// Records at the requested position.
    Page {
        /// Enrollment from the request.
        owner: OwnerId,
        /// Tip from the request.
        tip: OwnerRecordId,
        /// Offset from the request.
        offset: u32,
        /// Whether this page ends the path.
        last: bool,
        /// Portable signed records. An empty final page says the path is unavailable.
        records: Vec<Vec<u8>>,
    },
}

impl OwnerExchange {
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
        check_max("owner exchange frame", MAX_FRAME_BYTES, bytes.len())?;
        Ok(bytes)
    }

    /// Opens one complete frame under the supported version and page limits.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        check_max("owner exchange frame", MAX_FRAME_BYTES, bytes.len())?;
        let Some((&VERSION, body)) = bytes.strip_prefix(FAMILY).and_then(<[u8]>::split_first)
        else {
            return Err(Error::Invalid("unsupported owner exchange frame"));
        };
        let frame: Self = decode_strict(body)?;
        frame.validate()?;
        Ok(frame)
    }

    fn validate(&self) -> Result<()> {
        let (owner, cursor, tip, prefix) = match self {
            Self::List { owner, after, have } => {
                check_max("owner prefixes", limits::MAX_OWNER_PREFIXES, have.len())?;
                for id in have {
                    check_max("owner ID digest", MAX_DIGEST_BYTES, id.0.bytes.len())?;
                }
                (owner, after.as_ref(), None, None)
            }
            Self::Tip {
                owner,
                after,
                tip,
                shared,
            } => (owner, after.as_ref(), tip.as_ref(), shared.as_ref()),
            Self::Read { owner, tip, .. } | Self::Page { owner, tip, .. } => {
                (owner, None, Some(tip), None)
            }
        };
        for id in [Some(&owner.0), cursor, tip, prefix].into_iter().flatten() {
            check_max("owner ID digest", MAX_DIGEST_BYTES, id.0.bytes.len())?;
        }
        if let Self::Page { last, records, .. } = self {
            check_max(
                "owner page records",
                limits::MAX_OWNER_PAGE_RECORDS,
                records.len(),
            )?;
            if !last && records.is_empty() {
                return Err(Error::Invalid("empty nonfinal owner page"));
            }
            for record in records {
                check_max("owner record", limits::MAX_OWNER_RECORD_BYTES, record.len())?;
                if record.is_empty() {
                    return Err(Error::Invalid("empty owner record"));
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
    fn owner_frames_are_independent_and_enforce_page_bounds() {
        let tip = OwnerRecordId(Digest::new(Classic::ID, vec![0; 32]));
        let owner = OwnerId(tip.clone());
        let list = OwnerExchange::List {
            owner: owner.clone(),
            after: None,
            have: Vec::new(),
        };
        let mut bytes = list.to_bytes().unwrap();
        assert_eq!(&bytes[..7], b"\0AIRC\x02\x01");
        assert_eq!(OwnerExchange::from_bytes(&bytes), Ok(list));
        assert!(Wire::from_bytes(&bytes).is_err());
        assert_eq!(VersionNotice::from_bytes(&bytes), None);
        bytes[6] += 1;
        assert!(OwnerExchange::recognizes(&bytes));
        assert!(OwnerExchange::from_bytes(&bytes).is_err());

        for records in [
            vec![],
            vec![vec![1]; limits::MAX_OWNER_PAGE_RECORDS + 1],
            vec![vec![1; limits::MAX_OWNER_RECORD_BYTES + 1]],
        ] {
            let page = OwnerExchange::Page {
                owner: owner.clone(),
                tip: tip.clone(),
                offset: 0,
                last: false,
                records,
            };
            assert!(page.to_bytes().is_err());
            let mut raw = b"\0AIRC\x02\x01".to_vec();
            raw.extend(encode(&page).unwrap());
            assert!(OwnerExchange::from_bytes(&raw).is_err());
        }
    }
}
