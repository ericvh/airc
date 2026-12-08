//! Canonical evidence for the source history committed to by a cutover.

use airc_crypto::{Digest, PublicKey, Registry};
use serde::{Deserialize, Serialize};

use super::validate_digest;
use crate::encoding::{Detached, check_max, take, take_seq};
use crate::{ChannelId, Error, MsgId, Result, limits, signing_input};

const CODEC: Detached = Detached {
    what: "migration history bytes",
    version: 1,
    max: limits::MAX_MIGRATION_HISTORY_BYTES,
    unsupported: "unsupported migration history version",
};
const DOMAIN: &str = "airc/channel-migration-history/v1";

/// The precise final slot of a certified author-log prefix.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct MigrationHead {
    /// Author whose source-channel log is covered from sequence zero.
    pub author: PublicKey,
    /// Last included position, inclusive.
    pub seq: u64,
    /// ID of the envelope at that position.
    pub id: MsgId,
}

/// Versioned commitment evidence for a source channel, with one exact head
/// per included author. A replica checks ancestry and dependencies separately.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct MigrationHistory {
    source: ChannelId,
    heads: Vec<MigrationHead>,
}

impl MigrationHistory {
    /// Orders candidate heads by author and verifies the evidence's shape.
    pub fn new(
        source: ChannelId,
        mut heads: Vec<MigrationHead>,
        registry: &Registry,
    ) -> Result<Self> {
        check_head_count(&source, heads.len())?;
        validate_digest(source.digest(), registry)?;
        heads.sort_unstable_by(|a, b| a.author.cmp(&b.author));
        let history = Self { source, heads };
        history.validate_heads(registry)?;
        CODEC.check_size(&history.encoded())?;
        Ok(history)
    }

    /// Source channel whose author logs are committed.
    pub fn source(&self) -> &ChannelId {
        &self.source
    }

    /// A strictly author-ordered list of log heads.
    pub fn heads(&self) -> &[MigrationHead] {
        &self.heads
    }

    /// Encodes the bounded, canonical evidence, including its version byte.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        CODEC.encode(&self.encoded())
    }

    /// Decodes versioned evidence and verifies suite tags, sizes, and order.
    pub fn from_bytes(bytes: &[u8], registry: &Registry) -> Result<Self> {
        let payload = CODEC.payload(bytes)?;
        // Bound the head count before reading the heads.
        let ((source, count), rest): ((ChannelId, usize), _) = take(payload)?;
        check_head_count(&source, count)?;
        validate_digest(source.digest(), registry)?;
        let (heads, rest) = take_seq(rest, count)?;
        let history = Self { source, heads };
        CODEC.finish(&history.encoded(), rest, bytes)?;
        history.validate_heads(registry)?;
        Ok(history)
    }

    fn encoded(&self) -> (&ChannelId, &[MigrationHead]) {
        (&self.source, &self.heads)
    }

    /// Returns the source-suite digest for the proposal's history field.
    pub fn commitment(&self, registry: &Registry) -> Result<Digest> {
        let suite = registry.get(self.source.suite())?;
        let domain = signing_input(DOMAIN, &[]);
        Ok(suite.hash(&[&domain, &self.to_bytes()?]))
    }

    fn validate_heads(&self, registry: &Registry) -> Result<()> {
        if !self.heads.is_sorted_by(|a, b| a.author < b.author) {
            return Err(Error::Invalid(
                "duplicate or unsorted migration history authors",
            ));
        }
        let suite = registry.get(self.source.suite())?;
        for head in &self.heads {
            if head.author.suite != self.source.suite() || head.id.0.suite != self.source.suite() {
                return Err(Error::Invalid("migration history head uses another suite"));
            }
            if head.seq == u64::MAX {
                return Err(Error::Invalid("migration history position is too large"));
            }
            suite.validate_signing_key(&head.author)?;
            // The source digest was checked against the same suite above.
            if head.id.0.bytes.len() != self.source.digest().bytes.len() {
                return Err(Error::Invalid("invalid migration history digest length"));
            }
        }
        Ok(())
    }
}

fn check_head_count(source: &ChannelId, count: usize) -> Result<()> {
    if source.is_direct() {
        check_max("direct migration history heads", 2, count)
    } else if count == 0 {
        Err(Error::Invalid("group migration history has no heads"))
    } else {
        check_max(
            "migration history heads",
            limits::MAX_MIGRATION_HISTORY_HEADS,
            count,
        )
    }
}
