use airc_crypto::{PublicKey, Registry};
use serde::{Deserialize, Serialize};

use crate::encoding::check_max;
use crate::{ChannelId, Error, Result, Signable, Signed, limits};

/// What a participant is, as asserted by its owner. Not verifiable.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum ParticipantKind {
    /// A person, typically one of their devices.
    Human,
    /// An automated agent.
    Agent,
}

/// Channels a delegation is valid in.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum ChannelScope {
    /// Every channel.
    Any,
    /// Only the listed channels.
    Only(Vec<ChannelId>),
}

/// Statement by `issuer` that `subject` acts on its behalf.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Delegation {
    /// Delegating key. Signs this statement.
    pub issuer: PublicKey,
    /// Key receiving authority.
    pub subject: PublicKey,
    /// Kind of participant the subject is.
    pub kind: ParticipantKind,
    /// Whether the subject may issue further delegations.
    pub may_delegate: bool,
    /// Channels the delegation covers.
    pub channels: ChannelScope,
    /// Start of validity, Unix milliseconds, inclusive.
    pub not_before_ms: u64,
    /// End of validity, Unix milliseconds, exclusive. `None` never expires.
    pub not_after_ms: Option<u64>,
}

impl Signable for Delegation {
    const DOMAIN: &'static str = "airc/delegation/v1";

    fn signer(&self) -> &PublicKey {
        &self.issuer
    }

    fn validate(&self, _registry: &Registry) -> Result<()> {
        if self.issuer.suite != self.subject.suite {
            return Err(Error::Invalid("delegation crosses suites"));
        }
        if self.issuer == self.subject {
            return Err(Error::Invalid("delegation to self"));
        }
        if self
            .not_after_ms
            .is_some_and(|end| end <= self.not_before_ms)
        {
            return Err(Error::Invalid("delegation validity window is empty"));
        }
        if let ChannelScope::Only(channels) = &self.channels {
            if channels.is_empty() {
                return Err(Error::Invalid("delegation scope lists no channels"));
            }
            check_max(
                "delegation scope",
                limits::MAX_SCOPE_CHANNELS,
                channels.len(),
            )?;
        }
        Ok(())
    }
}

/// Outcome of resolving a delegation chain.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Principal {
    /// Root key accountable for the subject. Quotas and bans apply to it.
    pub owner: PublicKey,
    /// Kind asserted by the last link. `None` when the subject is itself a
    /// root key and no chain exists.
    pub kind: Option<ParticipantKind>,
}

/// Resolves the owner of `subject` from `chain`, ordered root first.
///
/// An empty chain means `subject` is its own owner. Otherwise every link must
/// verify, be valid at `now_ms`, cover `channel` when one is given, and be
/// issued by the subject of the previous link, which must hold
/// `may_delegate`. The last link must name `subject`.
///
/// Revocation is not checked here. Delegations are revoked by expiry or by
/// removing the subject from a channel.
pub fn verify_chain(
    chain: &[Signed<Delegation>],
    subject: &PublicKey,
    channel: Option<&ChannelId>,
    now_ms: u64,
    registry: &Registry,
) -> Result<Principal> {
    check_max("delegation chain", limits::MAX_CHAIN_LINKS, chain.len())?;
    let mut owner: Option<PublicKey> = None;
    let mut previous: Option<Delegation> = None;
    for signed in chain {
        let link = signed.open(registry)?.value;
        match &previous {
            None => owner = Some(link.issuer.clone()),
            Some(prev) => {
                if prev.subject != link.issuer {
                    return Err(Error::Chain("link issuer is not the previous subject"));
                }
                if !prev.may_delegate {
                    return Err(Error::Chain("issuer may not delegate"));
                }
            }
        }
        if now_ms < link.not_before_ms {
            return Err(Error::Chain("link not yet valid"));
        }
        if link.not_after_ms.is_some_and(|end| now_ms >= end) {
            return Err(Error::Chain("link expired"));
        }
        if let (Some(channel), ChannelScope::Only(allowed)) = (channel, &link.channels) {
            if !allowed.contains(channel) {
                return Err(Error::Chain("channel outside delegation scope"));
            }
        }
        previous = Some(link);
    }
    match (owner, previous) {
        (Some(owner), Some(last)) => {
            if last.subject != *subject {
                return Err(Error::Chain("chain does not end at the subject"));
            }
            Ok(Principal {
                owner,
                kind: Some(last.kind),
            })
        }
        _ => Ok(Principal {
            owner: subject.clone(),
            kind: None,
        }),
    }
}
