//! Abandonment of migration proposals and the unlock of the vote locks
//! that name them.
//!
//! Each owner of a migration electorate is locked to one proposal per
//! source. When the owners lock different proposals and none reaches its
//! threshold, as two owners of a direct channel can, no certificate can
//! form. Every voter of the policy signs one [`MigrationAbandonment`] of
//! the proposals; together the signatures are a [`MigrationUnlock`]. A
//! voter's store commits the abandonment before signing it and never votes
//! for an abandoned proposal again, and a node that holds an unlock
//! refuses a certificate of an abandoned proposal and frees the locks that
//! name one. See `docs/identity-recovery.md`, "Split votes".

use airc_crypto::{PublicKey, Registry, SecretKey};
use serde::{Deserialize, Serialize};

use super::{MigrationId, MigrationOwner, MigrationPolicy, MigrationPolicyId, MigrationVote};
use crate::encoding::{Detached, check_max, encode};
use crate::{ChannelId, Error, Result, limits, signing_input};

const DOMAIN: &str = "airc/channel-migration-abandonment/v1";
const UNLOCK_FILE: Detached = Detached {
    what: "migration unlock",
    version: 1,
    max: limits::MAX_MIGRATION_CERTIFICATE_BYTES,
    unsupported: "unsupported migration unlock version",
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
        abandonment.signing_input(registry)?;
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
        let (position, _) = self.vote_input(pin, policy, authority, registry)?;
        Ok(&policy.voters[position].owner)
    }

    /// Signs with a pinned voting key. The caller commits the abandonment
    /// to its lock store first.
    pub fn endorse(
        &self,
        pin: &MigrationPolicyId,
        policy: &MigrationPolicy,
        secret: &SecretKey,
        registry: &Registry,
    ) -> Result<MigrationVote> {
        let suite = registry.get(secret.suite)?;
        let signer = suite.sig_public(secret)?;
        let (position, input) = self.vote_input(pin, policy, &signer, registry)?;
        Ok(MigrationVote {
            position: u16::try_from(position).expect("bounded voter count"),
            signature: suite.sign(secret, &input)?,
        })
    }

    fn vote_input(
        &self,
        pin: &MigrationPolicyId,
        policy: &MigrationPolicy,
        authority: &PublicKey,
        registry: &Registry,
    ) -> Result<(usize, Vec<u8>)> {
        self.check_policy(pin, policy, registry)?;
        let position = policy
            .voters
            .iter()
            .position(|voter| &voter.authority == authority)
            .ok_or(Error::SignerMismatch)?;
        Ok((position, self.signing_input(registry)?))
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

    fn signing_input(&self, registry: &Registry) -> Result<Vec<u8>> {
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
        Ok(signing_input(DOMAIN, &encode(self)?))
    }
}

/// An abandonment signed by every voter of its policy. A node that holds
/// it refuses a certificate of an abandoned proposal and frees each vote
/// lock that names one.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct MigrationUnlock {
    abandonment: MigrationAbandonment,
    votes: Vec<MigrationVote>,
}

impl MigrationUnlock {
    /// Collects the signatures in canonical order. Call
    /// [`MigrationUnlock::verify`] before accepting them.
    pub fn new(abandonment: MigrationAbandonment, mut votes: Vec<MigrationVote>) -> Result<Self> {
        votes.sort_unstable_by_key(|vote| vote.position);
        let unlock = Self { abandonment, votes };
        unlock.check_votes()?;
        UNLOCK_FILE.check_size(&unlock)?;
        Ok(unlock)
    }

    /// The signed abandonment.
    pub fn abandonment(&self) -> &MigrationAbandonment {
        &self.abandonment
    }

    /// Checks that every voter of the pinned `policy`, and only they, signed
    /// the abandonment.
    pub fn verify(
        &self,
        pin: &MigrationPolicyId,
        policy: &MigrationPolicy,
        registry: &Registry,
    ) -> Result<()> {
        self.check_votes()?;
        self.abandonment.check_policy(pin, policy, registry)?;
        if self.votes.len() != policy.voters.len() {
            return Err(Error::Invalid(
                "a migration unlock needs the signature of every voter",
            ));
        }
        let input = self.abandonment.signing_input(registry)?;
        for (position, (vote, voter)) in self.votes.iter().zip(&policy.voters).enumerate() {
            if usize::from(vote.position) != position {
                return Err(Error::Invalid(
                    "a migration unlock needs the signature of every voter",
                ));
            }
            registry.get(voter.authority.suite)?.verify(
                &voter.authority,
                &input,
                &vote.signature,
            )?;
        }
        Ok(())
    }

    /// Encodes the unlock in its versioned format.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        self.check_votes()?;
        UNLOCK_FILE.encode(self)
    }

    /// Decodes a bounded, canonical unlock without verifying it.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let unlock: Self = UNLOCK_FILE.decode(bytes)?;
        unlock.check_votes()?;
        Ok(unlock)
    }

    fn check_votes(&self) -> Result<()> {
        check_max(
            "migration unlock signatures",
            limits::MAX_MIGRATION_VOTERS,
            self.votes.len(),
        )?;
        if !self
            .votes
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
