//! Abandonment of migration proposals and the unlock of the vote locks
//! that name them.
//!
//! Each owner of a migration electorate is locked to one proposal per
//! source. When the owners lock different proposals and none reaches its
//! threshold, as two owners of a direct channel can, no certificate can
//! form. Every voter of the policy signs one [`MigrationAbandonment`] of
//! the proposals, and with it declares the proposal its own store is locked
//! to, if any: an [`AbandonmentSignature`]. Together the signatures are a
//! [`MigrationUnlock`]. A voter's store commits the abandonment before
//! signing it and never votes for an abandoned proposal again, and a node
//! that holds an unlock refuses a certificate of an abandoned proposal and
//! frees the locks that name one.
//!
//! An unlock is refused when an abandoned proposal may already have its
//! threshold: when its declared votes, with the policy's fault bound added,
//! reach the threshold. A certificate of it could then be assembled from
//! votes cast before the abandonment. With that check, and while every
//! honest voter keeps its store, no certificate of an abandoned proposal
//! forms. See `docs/identity-recovery.md`, "Split votes".

use airc_crypto::{PublicKey, Registry, SecretKey, Signature};
use serde::{Deserialize, Serialize};

use super::{MigrationId, MigrationOwner, MigrationPolicy, MigrationPolicyId};
use crate::encoding::{Detached, check_max, encode};
use crate::{ChannelId, Error, Result, limits, signing_input};

const DOMAIN: &str = "airc/channel-migration-abandonment/v1";
const UNLOCK_FILE: Detached = Detached {
    what: "migration unlock",
    version: 1,
    max: limits::MAX_MIGRATION_CERTIFICATE_BYTES,
    unsupported: "unsupported migration unlock version",
};
const SIGNATURE_FILE: Detached = Detached {
    what: "migration abandonment signature",
    version: 1,
    max: limits::MAX_MIGRATION_VOTE_BYTES,
    unsupported: "unsupported migration abandonment signature version",
};

/// The statement that abandons migration proposals of one source: no
/// certificate of them may be applied, and no voter may vote for them.
/// Two signers who name the same proposals sign the same statement.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct MigrationAbandonment {
    source: ChannelId,
    policy: MigrationPolicyId,
    abandoned: Vec<MigrationId>,
}

/// One voter's signature over an abandonment and the proposal its store
/// is locked to, which the signature covers too.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct AbandonmentSignature {
    position: u16,
    locked: Option<MigrationId>,
    signature: Signature,
}

impl AbandonmentSignature {
    /// The voter's index in the policy's owner-sorted electorate.
    pub fn position(&self) -> u16 {
        self.position
    }

    /// The proposal the voter's store was locked to when it signed.
    pub fn locked(&self) -> Option<&MigrationId> {
        self.locked.as_ref()
    }

    /// Encodes the signature in its versioned file format.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        SIGNATURE_FILE.encode(self)
    }

    /// Decodes a bounded, canonical signature. An unlock verifies it.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        SIGNATURE_FILE.decode(bytes)
    }
}

impl MigrationAbandonment {
    /// The abandonment of `abandoned` proposals of `source` under its
    /// pinned `policy`, in canonical order.
    pub fn new(
        source: ChannelId,
        policy: MigrationPolicyId,
        mut abandoned: Vec<MigrationId>,
        registry: &Registry,
    ) -> Result<Self> {
        abandoned.sort_unstable();
        let abandonment = Self {
            source,
            policy,
            abandoned,
        };
        abandonment.statement(registry)?;
        Ok(abandonment)
    }

    /// The source channel.
    pub fn source(&self) -> &ChannelId {
        &self.source
    }

    /// The pinned policy whose voters sign it.
    pub fn policy(&self) -> &MigrationPolicyId {
        &self.policy
    }

    /// The abandoned proposals, strictly ascending.
    pub fn abandoned(&self) -> &[MigrationId] {
        &self.abandoned
    }

    /// Resolves the stable owner of `authority` in `policy`, so that the
    /// caller can commit the abandonment before signing.
    pub fn validate_voter<'a>(
        &self,
        pin: &MigrationPolicyId,
        policy: &'a MigrationPolicy,
        authority: &PublicKey,
        registry: &Registry,
    ) -> Result<&'a MigrationOwner> {
        self.check_policy(pin, policy, registry)?;
        self.statement(registry)?;
        Ok(&policy.voters[position(policy, authority)?].owner)
    }

    /// Signs with a pinned voting key, declaring `locked`, the proposal the
    /// signer's store is locked to. The caller commits the abandonment to
    /// its lock store first.
    pub fn endorse(
        &self,
        pin: &MigrationPolicyId,
        policy: &MigrationPolicy,
        locked: Option<MigrationId>,
        secret: &SecretKey,
        registry: &Registry,
    ) -> Result<AbandonmentSignature> {
        self.check_policy(pin, policy, registry)?;
        let suite = registry.get(secret.suite)?;
        let signer = suite.sig_public(secret)?;
        let position = position(policy, &signer)?;
        if let Some(id) = &locked {
            id.validate_source(&self.source, registry)?;
        }
        let input = self.signing_input(locked.as_ref(), registry)?;
        Ok(AbandonmentSignature {
            position: u16::try_from(position).expect("bounded voter count"),
            locked,
            signature: suite.sign(secret, &input)?,
        })
    }

    fn check_policy(
        &self,
        pin: &MigrationPolicyId,
        policy: &MigrationPolicy,
        registry: &Registry,
    ) -> Result<()> {
        if &self.policy != pin {
            return Err(Error::Invalid("untrusted channel migration policy"));
        }
        if self.source != policy.source || self.policy != policy.id(registry)? {
            return Err(Error::Invalid("channel migration policy mismatch"));
        }
        Ok(())
    }

    /// Checks the statement's shape and suites.
    fn statement(&self, registry: &Registry) -> Result<()> {
        if self.abandoned.is_empty() || !self.abandoned.windows(2).all(|pair| pair[0] < pair[1]) {
            return Err(Error::Invalid(
                "an abandonment names distinct migration proposals",
            ));
        }
        check_max(
            "abandoned migration proposals",
            limits::MAX_MIGRATION_VOTERS,
            self.abandoned.len(),
        )?;
        self.policy.validate_source(&self.source, registry)?;
        for id in &self.abandoned {
            id.validate_source(&self.source, registry)?;
        }
        Ok(())
    }

    fn signing_input(&self, locked: Option<&MigrationId>, registry: &Registry) -> Result<Vec<u8>> {
        self.statement(registry)?;
        Ok(signing_input(DOMAIN, &encode(&(self, locked))?))
    }
}

fn position(policy: &MigrationPolicy, authority: &PublicKey) -> Result<usize> {
    policy
        .voters
        .iter()
        .position(|voter| &voter.authority == authority)
        .ok_or(Error::SignerMismatch)
}

/// An abandonment signed by every voter of its policy. A node that holds
/// it refuses a certificate of an abandoned proposal and frees each vote
/// lock that names one.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct MigrationUnlock {
    abandonment: MigrationAbandonment,
    signatures: Vec<AbandonmentSignature>,
}

impl MigrationUnlock {
    /// Collects the signatures in canonical order. Call
    /// [`MigrationUnlock::verify`] before accepting them.
    pub fn new(
        abandonment: MigrationAbandonment,
        mut signatures: Vec<AbandonmentSignature>,
    ) -> Result<Self> {
        signatures.sort_unstable_by_key(|signature| signature.position);
        let unlock = Self {
            abandonment,
            signatures,
        };
        unlock.check_signatures()?;
        UNLOCK_FILE.check_size(&unlock)?;
        Ok(unlock)
    }

    /// The signed abandonment.
    pub fn abandonment(&self) -> &MigrationAbandonment {
        &self.abandonment
    }

    /// Checks that every voter of the pinned `policy`, and only they, signed
    /// the abandonment with the proposal its store is locked to, and that no
    /// abandoned proposal may already have its threshold: its declared
    /// votes and the fault bound together stay below the threshold.
    pub fn verify(
        &self,
        pin: &MigrationPolicyId,
        policy: &MigrationPolicy,
        registry: &Registry,
    ) -> Result<()> {
        self.check_signatures()?;
        self.abandonment.check_policy(pin, policy, registry)?;
        if self.signatures.len() != policy.voters.len() {
            return Err(Error::Invalid(
                "a migration unlock needs the signature of every voter",
            ));
        }
        for (position, (signed, voter)) in self.signatures.iter().zip(&policy.voters).enumerate() {
            if usize::from(signed.position) != position {
                return Err(Error::Invalid(
                    "a migration unlock needs the signature of every voter",
                ));
            }
            let input = self
                .abandonment
                .signing_input(signed.locked.as_ref(), registry)?;
            registry.get(voter.authority.suite)?.verify(
                &voter.authority,
                &input,
                &signed.signature,
            )?;
        }
        for id in &self.abandonment.abandoned {
            let declared = self
                .signatures
                .iter()
                .filter(|signed| signed.locked.as_ref() == Some(id))
                .count();
            if declared + usize::from(policy.max_faults) >= usize::from(policy.threshold) {
                return Err(Error::Invalid(
                    "an abandoned migration proposal may already have its threshold of votes",
                ));
            }
        }
        Ok(())
    }

    /// Encodes the unlock in its versioned format.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        self.check_signatures()?;
        UNLOCK_FILE.encode(self)
    }

    /// Decodes a bounded, canonical unlock without verifying it.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let unlock: Self = UNLOCK_FILE.decode(bytes)?;
        unlock.check_signatures()?;
        Ok(unlock)
    }

    fn check_signatures(&self) -> Result<()> {
        check_max(
            "migration unlock signatures",
            limits::MAX_MIGRATION_VOTERS,
            self.signatures.len(),
        )?;
        if !self
            .signatures
            .windows(2)
            .all(|pair| pair[0].position < pair[1].position)
        {
            return Err(Error::Invalid(
                "duplicate or unsorted migration unlock signatures",
            ));
        }
        Ok(())
    }
}
