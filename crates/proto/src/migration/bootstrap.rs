//! Original source anchors approve the first migration electorate.

use std::collections::BTreeMap;

use airc_crypto::{PublicKey, Registry, SecretKey, Signature};
use serde::{Deserialize, Serialize};

use super::{MigrationPolicy, MigrationPolicyId, take_policy};
use crate::encoding::{Detached, check_max, take, take_seq};
use crate::{ChannelId, Error, Result, encode, limits, signing_input};

const CODEC: Detached = Detached {
    what: "migration bootstrap bytes",
    version: 1,
    max: limits::MAX_MIGRATION_BOOTSTRAP_BYTES,
    unsupported: "unsupported migration bootstrap version",
};
const DOMAIN: &str = "airc/channel-migration-bootstrap/v1";
const APPROVALS: Detached = Detached {
    what: "migration approvals",
    version: 1,
    max: limits::MAX_MIGRATION_APPROVALS_BYTES,
    unsupported: "unsupported migration approvals version",
};

/// One original source anchor's approval of the exact first policy.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct MigrationApproval {
    anchor: PublicKey,
    signature: Signature,
}

impl MigrationApproval {
    /// Signs the policy ID for one original anchor. The caller authenticates
    /// the anchor and the signing key, and commits its one-policy lock first.
    pub fn endorse(
        source: &ChannelId,
        policy: &MigrationPolicyId,
        anchor: &PublicKey,
        secret: &SecretKey,
        registry: &Registry,
    ) -> Result<Self> {
        policy.validate_source(source, registry)?;
        if anchor.suite != source.suite() {
            return Err(Error::Invalid(
                "migration approval anchor uses another suite",
            ));
        }
        registry.get(anchor.suite)?.validate_signing_key(anchor)?;
        let input = approval_input(source, policy, anchor)?;
        Ok(Self {
            anchor: anchor.clone(),
            signature: registry.get(secret.suite)?.sign(secret, &input)?,
        })
    }
}

impl MigrationApproval {
    /// The original anchor the approval speaks for.
    pub fn anchor(&self) -> &PublicKey {
        &self.anchor
    }

    /// Encodes the approvals of one authority store in the versioned
    /// approvals file format.
    pub fn list_to_bytes(approvals: &[Self]) -> Result<Vec<u8>> {
        check_approvals(approvals.len())?;
        APPROVALS.encode(&approvals)
    }

    /// Decodes a bounded, canonical approvals file. A replica verifies the
    /// approvals when it pins the bootstrap evidence.
    pub fn list_from_bytes(bytes: &[u8]) -> Result<Vec<Self>> {
        let payload = APPROVALS.payload(bytes)?;
        let (count, tail) = take(payload)?;
        check_approvals(count)?;
        let (approvals, rest): (Vec<Self>, _) = take_seq(tail, count)?;
        APPROVALS.finish(&approvals, rest, bytes)?;
        Ok(approvals)
    }
}

fn check_approvals(count: usize) -> Result<()> {
    if count == 0 {
        return Err(Error::Invalid("a migration approvals file holds none"));
    }
    check_max("migration approvals", MAX_ANCHORS, count)
}

/// Most original anchors of a source, and so most owners and approvals of
/// its bootstrap evidence: every observer and the creator. A direct source
/// has at most two.
const MAX_ANCHORS: usize = limits::MAX_OBSERVERS + 1;

fn approval_input(
    source: &ChannelId,
    policy: &MigrationPolicyId,
    anchor: &PublicKey,
) -> Result<Vec<u8>> {
    Ok(signing_input(DOMAIN, &encode(&(source, policy, anchor))?))
}

/// Detached evidence for the first migration policy of a legacy source.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct MigrationBootstrap {
    policy: MigrationPolicy,
    approvals: Vec<MigrationApproval>,
}

impl MigrationBootstrap {
    /// Collects approvals in canonical order. A replica checks that the
    /// signers cover exactly the source's original anchors.
    pub fn new(policy: MigrationPolicy, mut approvals: Vec<MigrationApproval>) -> Result<Self> {
        check_count(
            policy.source(),
            "migration bootstrap approvals",
            approvals.len(),
        )?;
        approvals.sort_unstable_by(|a, b| a.anchor.cmp(&b.anchor));
        let bootstrap = Self { policy, approvals };
        bootstrap.check_shape()?;
        bootstrap.check_size()?;
        Ok(bootstrap)
    }

    /// The policy proposed for permanent pinning.
    pub fn policy(&self) -> &MigrationPolicy {
        &self.policy
    }

    /// Encodes bounded versioned bootstrap evidence.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        self.check_shape()?;
        CODEC.encode(self)
    }

    /// Decodes bounded canonical evidence. Signers require replica checks.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let payload = CODEC.payload(bytes)?;
        // Read both collection lengths before decoding their elements.
        let (policy, tail) = take_policy(payload, |source, voters| {
            check_count(source, "migration bootstrap owners", voters)
        })?;
        let (approvals, tail) = take(tail)?;
        check_count(policy.source(), "migration bootstrap approvals", approvals)?;
        let (approvals, rest) = take_seq(tail, approvals)?;
        let bootstrap = Self { policy, approvals };
        bootstrap.check_shape()?;
        CODEC.finish(&bootstrap, rest, bytes)?;
        Ok(bootstrap)
    }

    /// Verifies every signature against the original anchors and current
    /// approvers obtained from independently authenticated replica state.
    /// The caller also checks the policy electorate against those owners.
    pub fn verify(
        &self,
        approvers: &BTreeMap<&PublicKey, &PublicKey>,
        registry: &Registry,
    ) -> Result<MigrationPolicyId> {
        let candidates = approvers
            .iter()
            .map(|(anchor, signer)| (*anchor, vec![*signer]))
            .collect();
        self.verify_any(&candidates, registry)
    }

    /// As [`MigrationBootstrap::verify`], with each anchor's approval signed
    /// by any one of its candidate keys: a replica applying a certified
    /// cutover accepts every key its owner's verified history held.
    pub fn verify_any(
        &self,
        approvers: &BTreeMap<&PublicKey, Vec<&PublicKey>>,
        registry: &Registry,
    ) -> Result<MigrationPolicyId> {
        self.check_shape()?;
        self.check_size()?;
        if approvers.is_empty() || (self.policy.source().is_direct() && approvers.len() != 2) {
            return Err(Error::Invalid(
                "migration bootstrap requires original source anchors",
            ));
        }
        if !self
            .approvals
            .iter()
            .map(|approval| &approval.anchor)
            .eq(approvers.keys().copied())
        {
            return Err(Error::Invalid(
                "migration bootstrap requires every original anchor",
            ));
        }
        let source = self.policy.source();
        let policy = self.policy.id(registry)?;
        for (approval, signers) in self.approvals.iter().zip(approvers.values()) {
            let input = approval_input(source, &policy, &approval.anchor)?;
            let mut outcome = Err(Error::Invalid("migration approval has no candidate signer"));
            for signer in signers {
                outcome = registry
                    .get(signer.suite)
                    .and_then(|suite| suite.verify(signer, &input, &approval.signature))
                    .map_err(Error::from);
                if outcome.is_ok() {
                    break;
                }
            }
            outcome?;
        }
        Ok(policy)
    }

    fn check_shape(&self) -> Result<()> {
        let source = self.policy.source();
        check_count(
            source,
            "migration bootstrap owners",
            self.policy.voters().len(),
        )?;
        check_count(
            source,
            "migration bootstrap approvals",
            self.approvals.len(),
        )?;
        self.policy.check_shape()?;
        if !self.approvals.is_sorted_by(|a, b| a.anchor < b.anchor) {
            return Err(Error::Invalid(
                "duplicate or unsorted migration bootstrap anchors",
            ));
        }
        Ok(())
    }

    fn check_size(&self) -> Result<()> {
        CODEC.check_size(self)
    }
}

fn check_count(source: &ChannelId, field: &'static str, count: usize) -> Result<()> {
    let max = if source.is_direct() { 2 } else { MAX_ANCHORS };
    check_max(field, max, count)
}
