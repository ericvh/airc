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
    /// Whether this is a sub-delegation: the subject is a helper identity of
    /// the issuer. It ends, it permits no further delegation, and a channel
    /// bounds the membership it leads to. See `docs/protocol.md`,
    /// "Sub-identities".
    pub sub: bool,
}

impl Signable for Delegation {
    const DOMAIN: &'static str = "airc/delegation/v2";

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
        if self.sub && (self.may_delegate || self.not_after_ms.is_none()) {
            return Err(Error::Invalid(
                "a sub-delegation ends and permits no further delegation",
            ));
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
    /// Terms of the last link when it is a sub-delegation.
    pub sub: Option<SubTerms>,
}

/// What a sub-delegation states about its subject.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SubTerms {
    /// Key that issued the sub-delegation.
    pub issuer: PublicKey,
    /// Start of validity, Unix milliseconds.
    pub not_before_ms: u64,
    /// End of validity, Unix milliseconds.
    pub not_after_ms: u64,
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
    verify_chain_with(chain, subject, channel, now_ms, registry, |_| Ok(()))
}

/// Verifies a delegation and applies a relying party's policy to each
/// issuer and to the final subject. An empty chain checks only the subject.
///
/// The policy has no effect on the protocol's historical verification.
pub fn verify_chain_with(
    chain: &[Signed<Delegation>],
    subject: &PublicKey,
    channel: Option<&ChannelId>,
    now_ms: u64,
    registry: &Registry,
    authorize: impl FnMut(&PublicKey) -> Result<()>,
) -> Result<Principal> {
    verify_links(chain, subject, channel, registry, authorize, |link| {
        if now_ms < link.not_before_ms {
            return Err(Error::Chain("link not yet valid"));
        }
        if link.not_after_ms.is_some_and(|end| now_ms >= end) {
            return Err(Error::Chain("link expired"));
        }
        Ok(())
    })
}

/// Resolves a delegation committed to by the expected genesis ID. The
/// links must have shared a validity window when the genesis was created.
pub(crate) fn verify_historical_chain(
    chain: &[Signed<Delegation>],
    subject: &PublicKey,
    channel: &ChannelId,
    registry: &Registry,
) -> Result<Principal> {
    let mut start = 0;
    let mut end = None;
    verify_links(
        chain,
        subject,
        Some(channel),
        registry,
        |_| Ok(()),
        |link| {
            start = start.max(link.not_before_ms);
            if let Some(link_end) = link.not_after_ms {
                end = Some(end.map_or(link_end, |known: u64| known.min(link_end)));
            }
            if end.is_some_and(|end| start >= end) {
                return Err(Error::Chain(
                    "delegation links have no shared validity window",
                ));
            }
            Ok(())
        },
    )
}

fn verify_links(
    chain: &[Signed<Delegation>],
    subject: &PublicKey,
    channel: Option<&ChannelId>,
    registry: &Registry,
    mut authorize: impl FnMut(&PublicKey) -> Result<()>,
    mut check_time: impl FnMut(&Delegation) -> Result<()>,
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
        // An agent's helper is an agent: otherwise the hop limit would not
        // bind it.
        if link.sub
            && link.kind != ParticipantKind::Agent
            && previous
                .as_ref()
                .is_some_and(|prev| prev.kind == ParticipantKind::Agent)
        {
            return Err(Error::Chain("an agent's sub-identity is an agent"));
        }
        check_time(&link)?;
        if let (Some(channel), ChannelScope::Only(allowed)) = (channel, &link.channels)
            && !allowed.contains(channel)
        {
            return Err(Error::Chain("channel outside delegation scope"));
        }
        authorize(&link.issuer)?;
        previous = Some(link);
    }
    match (owner, previous) {
        (Some(owner), Some(last)) => {
            if last.subject != *subject {
                return Err(Error::Chain("chain does not end at the subject"));
            }
            authorize(subject)?;
            let sub = match (last.sub, last.not_after_ms) {
                (true, Some(not_after_ms)) => Some(SubTerms {
                    issuer: last.issuer.clone(),
                    not_before_ms: last.not_before_ms,
                    not_after_ms,
                }),
                _ => None,
            };
            Ok(Principal {
                owner,
                kind: Some(last.kind),
                sub,
            })
        }
        _ => {
            authorize(subject)?;
            Ok(Principal {
                owner: subject.clone(),
                kind: None,
                sub: None,
            })
        }
    }
}
