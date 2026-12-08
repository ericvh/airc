use airc_crypto::{Digest, PublicKey, Registry, SuiteId};
use serde::{Deserialize, Serialize};

use crate::encoding::{domain_hash, encode};
use crate::{Error, Result};

const DM_DOMAIN: &str = "airc/dm/v1";

/// Identifier of a signed envelope: the suite hash of its signing input.
///
/// The signature is not hashed, so the ID does not depend on signature
/// encoding or on randomized signing.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
pub struct MsgId(pub Digest);

/// Identifier of a channel. The digest's suite tag is the channel's pinned
/// suite.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
pub enum ChannelId {
    /// Multi-party channel. The digest is the hash of its [`crate::Genesis`].
    Group(Digest),
    /// Two-party channel. The digest is derived from the two member keys.
    Direct(Digest),
}

impl ChannelId {
    /// Derives the direct-message channel between `a` and `b`.
    ///
    /// The result does not depend on argument order, so both sides compute
    /// the same ID without coordination and creation is idempotent.
    pub fn direct(a: &PublicKey, b: &PublicKey, registry: &Registry) -> Result<Self> {
        if a.suite != b.suite {
            return Err(Error::Invalid(
                "direct channel members use different suites",
            ));
        }
        if a == b {
            return Err(Error::Invalid("direct channel needs two distinct members"));
        }
        let pair = if a < b { (a, b) } else { (b, a) };
        Ok(Self::Direct(domain_hash(
            registry,
            a.suite,
            DM_DOMAIN,
            &encode(&pair)?,
        )?))
    }

    /// Suite pinned by this channel.
    pub fn suite(&self) -> SuiteId {
        self.digest().suite
    }

    /// Digest part of the ID.
    pub fn digest(&self) -> &Digest {
        match self {
            Self::Group(digest) | Self::Direct(digest) => digest,
        }
    }

    /// Whether this is a two-party channel.
    pub fn is_direct(&self) -> bool {
        matches!(self, Self::Direct(_))
    }
}

/// Caller-chosen key that makes an operation safe to retry.
///
/// Within one author's log of one channel, envelopes sharing a key are the
/// same logical operation. See `docs/protocol.md`, "Idempotency".
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
pub struct IdemKey(pub [u8; 16]);

/// Checks that every message reference in `ids` is in `suite`, the
/// channel's suite; `error` names the reference in the refusal.
pub(crate) fn check_refs<'a>(
    ids: impl IntoIterator<Item = &'a MsgId>,
    suite: airc_crypto::SuiteId,
    error: &'static str,
) -> crate::Result<()> {
    if ids.into_iter().any(|id| id.0.suite != suite) {
        return Err(crate::Error::Invalid(error));
    }
    Ok(())
}
