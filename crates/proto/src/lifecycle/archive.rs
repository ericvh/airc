//! Exact archive heads and the signed ranges that retain only structure.

use airc_crypto::{PublicKey, Registry};
use serde::{Deserialize, Serialize};

use crate::encoding::{check_max, detached, domain_hash, take, take_seq};
use crate::migration::MigrationHistory;
use crate::{Error, Result, limits};

use super::LifecycleAction;

const DOMAIN: &str = "airc/channel-archive-boundary/v1";
detached! {
    BOUNDARY: "archive boundary", 1, limits::MAX_ARCHIVE_BOUNDARY_BYTES;
}

/// An inclusive range of positions that may prove ancestry but may not
/// contribute bodies or authority to the archive.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ArchiveStructuralRange {
    /// The zero-based index into the canonical array of author heads.
    pub head: u16,
    /// First structural position in that log.
    pub first: u64,
    /// Last structural position in that log.
    pub last: u64,
}

/// A signed archive cut. Older proofs committed to the same heads with no
/// portable assertion about structural positions.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ArchiveBoundary {
    history: MigrationHistory,
    structural: Option<Vec<ArchiveStructuralRange>>,
}

impl ArchiveBoundary {
    /// Prepares portable evidence. Ranges must be merged, strictly ordered by
    /// head and position, and inside the committed heads.
    pub fn new(history: MigrationHistory, structural: Vec<ArchiveStructuralRange>) -> Result<Self> {
        validate_ranges(&history, &structural)?;
        Ok(Self {
            history,
            structural: Some(structural),
        })
    }

    /// Exact author heads whose prefix ancestry a replica verifies.
    pub fn history(&self) -> &MigrationHistory {
        &self.history
    }

    /// Signed structural ranges, if this proof commits to them.
    pub fn structural(&self) -> Option<&[ArchiveStructuralRange]> {
        self.structural.as_deref()
    }

    /// Checks whether the signed boundary keeps this position for ancestry only.
    pub fn is_structural(&self, author: &PublicKey, position: u64) -> bool {
        let Some(ranges) = self.structural().filter(|ranges| !ranges.is_empty()) else {
            return false;
        };
        let Ok(head) = self
            .history
            .heads()
            .binary_search_by(|head| head.author.cmp(author))
        else {
            return false;
        };
        let index = ranges
            .partition_point(|range| (usize::from(range.head), range.last) < (head, position));
        ranges
            .get(index)
            .is_some_and(|range| usize::from(range.head) == head && range.first <= position)
    }

    pub(super) fn action(&self, registry: &Registry) -> Result<LifecycleAction> {
        if self.structural.is_some() {
            let boundary = domain_hash(
                registry,
                self.history.source().suite(),
                DOMAIN,
                &self.to_bytes()?,
            )?;
            Ok(LifecycleAction::ArchiveWithStructuralRanges { boundary })
        } else {
            let boundary = self.history.commitment(registry)?;
            Ok(LifecycleAction::Archive { boundary })
        }
    }

    /// Encodes the exact archive boundary committed to by a statement.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let history = self.history.to_bytes()?;
        match self.structural() {
            Some(structural) => BOUNDARY.encode(&(history.as_slice(), structural)),
            None => Ok(history),
        }
    }

    /// Decodes the boundary format named by the statement action.
    pub fn from_bytes(bytes: &[u8], action: &LifecycleAction, registry: &Registry) -> Result<Self> {
        match action {
            LifecycleAction::Archive { .. } => {
                Ok(MigrationHistory::from_bytes(bytes, registry)?.into())
            }
            LifecycleAction::ArchiveWithStructuralRanges { .. } => {
                let ((history, count), rest): ((&[u8], usize), _) = take(BOUNDARY.payload(bytes)?)?;
                check_max(
                    "archive structural ranges",
                    limits::MAX_ARCHIVE_STRUCTURAL_RANGES,
                    count,
                )?;
                let (ranges, rest) = take_seq(rest, count)?;
                BOUNDARY.finish(&(history, ranges.as_slice()), rest, bytes)?;
                Self::new(MigrationHistory::from_bytes(history, registry)?, ranges)
            }
            LifecycleAction::Delete => Err(Error::Invalid(
                "lifecycle proof has the wrong boundary evidence",
            )),
        }
    }
}

impl From<MigrationHistory> for ArchiveBoundary {
    fn from(history: MigrationHistory) -> Self {
        Self {
            history,
            structural: None,
        }
    }
}

fn validate_ranges(history: &MigrationHistory, ranges: &[ArchiveStructuralRange]) -> Result<()> {
    check_max(
        "archive structural ranges",
        limits::MAX_ARCHIVE_STRUCTURAL_RANGES,
        ranges.len(),
    )?;
    if ranges.iter().any(|range| {
        range.first > range.last
            || history
                .heads()
                .get(usize::from(range.head))
                .is_none_or(|head| range.last > head.seq)
    }) {
        return Err(Error::Invalid(
            "archive structural range is outside the heads",
        ));
    }
    if !ranges.is_sorted_by(|a, b| a.head < b.head || (a.head == b.head && a.last + 1 < b.first)) {
        return Err(Error::Invalid(
            "archive structural ranges must be ordered and merged",
        ));
    }
    Ok(())
}
