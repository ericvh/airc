//! Original source anchors approve the first migration electorate.

use std::collections::BTreeMap;

use airc_crypto::{PublicKey, Registry, SecretKey, Signature};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use super::{MigrationPolicy, MigrationPolicyId};
use crate::encoding::check_max;
use crate::{ChannelId, Error, Result, encode, limits, signing_input};

const VERSION: u8 = 1;
const DOMAIN: &str = "airc/channel-migration-bootstrap/v1";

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
        self.check_size()?;
        encode(&(VERSION, self))
    }

    /// Decodes bounded canonical evidence. Signers require replica checks.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        check_max(
            "migration bootstrap bytes",
            limits::MAX_MIGRATION_BOOTSTRAP_BYTES,
            bytes.len(),
        )?;
        let Some((&VERSION, payload)) = bytes.split_first() else {
            return Err(Error::Invalid("unsupported migration bootstrap version"));
        };
        // The policy ends with its length-prefixed voter list. Read both
        // collection lengths before decoding their elements.
        let ((source, threshold, max_faults, voters), tail): ((ChannelId, u16, u16, usize), _) =
            decode(payload)?;
        check_count(&source, "migration bootstrap owners", voters)?;
        let (voters, tail) = decode_entries(tail, voters)?;
        let (approvals, tail) = decode(tail)?;
        check_count(&source, "migration bootstrap approvals", approvals)?;
        let (approvals, rest) = decode_entries(tail, approvals)?;
        let bootstrap = Self {
            policy: MigrationPolicy {
                source,
                threshold,
                max_faults,
                voters,
            },
            approvals,
        };
        bootstrap.check_shape()?;
        if !rest.is_empty() || encode(&(VERSION, &bootstrap))? != bytes {
            return Err(Error::NonCanonical);
        }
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
        for (approval, signer) in self.approvals.iter().zip(approvers.values().copied()) {
            let input = approval_input(source, &policy, &approval.anchor)?;
            registry
                .get(signer.suite)?
                .verify(signer, &input, &approval.signature)?;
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
        let size = postcard::experimental::serialized_size(&(VERSION, self))
            .map_err(|error| Error::Encode(error.to_string()))?;
        check_max(
            "migration bootstrap bytes",
            limits::MAX_MIGRATION_BOOTSTRAP_BYTES,
            size,
        )
    }
}

fn decode<T: DeserializeOwned>(bytes: &[u8]) -> Result<(T, &[u8])> {
    postcard::take_from_bytes(bytes).map_err(|error| Error::Decode(error.to_string()))
}

fn decode_entries<T: DeserializeOwned>(mut bytes: &[u8], count: usize) -> Result<(Vec<T>, &[u8])> {
    let mut entries = Vec::with_capacity(count);
    for _ in 0..count {
        let (entry, rest) = decode(bytes)?;
        entries.push(entry);
        bytes = rest;
    }
    Ok((entries, bytes))
}

fn check_count(source: &ChannelId, field: &'static str, count: usize) -> Result<()> {
    let max = if source.is_direct() {
        2
    } else {
        limits::MAX_OBSERVERS + 1
    };
    check_max(field, max, count)
}
