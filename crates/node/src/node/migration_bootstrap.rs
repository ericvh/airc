//! Bootstrapping a first migration electorate from original source anchors.

use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};

use airc_crypto::{PublicKey, SecretKey};
use airc_proto::Error as ProtocolError;
use airc_proto::migration::{
    MigrationApproval, MigrationBootstrap, MigrationOwner, MigrationPolicy, MigrationPolicyId,
};

use super::{Node, Stored};
use crate::OwnerResolution;
use crate::channel::MigrationStage;

impl Node {
    /// Verifies a complete bootstrap against authenticated source anchors and
    /// reserves its policy. Append and restore the returned record after the
    /// store confirms the write, as with an independently authenticated pin.
    /// The record keeps the bootstrap with the pin, so that the evidence of
    /// a cutover of the source can carry it to replicas without the pin.
    pub fn prepare_migration_bootstrap(
        &mut self,
        bootstrap: &MigrationBootstrap,
    ) -> crate::Result<Option<Stored>> {
        self.pin_bootstrap(bootstrap, MigrationStage::Voting)
    }

    /// Verifies a bootstrap as `stage` reads the anchors' owners and
    /// reserves its policy and the bootstrap.
    pub(super) fn pin_bootstrap(
        &mut self,
        bootstrap: &MigrationBootstrap,
        stage: MigrationStage,
    ) -> crate::Result<Option<Stored>> {
        let id = self.verify_bootstrap(bootstrap, stage)?;
        self.reserve_pin(&id, bootstrap.policy(), Some(bootstrap), stage)
    }

    /// Verifies a bootstrap's approvals against the source's original
    /// anchors. When voting, each approval is signed by its owner's active
    /// key; when applying a certified cutover, by any key the owner's
    /// verified history held.
    pub(super) fn verify_bootstrap(
        &self,
        bootstrap: &MigrationBootstrap,
        stage: MigrationStage,
    ) -> crate::Result<MigrationPolicyId> {
        let approvers = self.migration_approvers(bootstrap.policy())?;
        let candidates = approvers
            .iter()
            .map(|(anchor, signer)| {
                let held = match (stage, self.contacts.migration_owner(anchor)?) {
                    (MigrationStage::Applying, (MigrationOwner::Enrolled(owner), _)) => {
                        match self.owner_contact(&owner) {
                            OwnerResolution::Active(history) => history.signing_keys().collect(),
                            _ => return Err(crate::Error::UnavailableSigner),
                        }
                    }
                    _ => vec![*signer],
                };
                Ok((*anchor, held))
            })
            .collect::<crate::Result<_>>()?;
        Ok(bootstrap.verify_any(&candidates, &self.registry)?)
    }

    /// Reserves one bootstrap policy for this source and authority store.
    /// Append and restore the returned lock before releasing an approval.
    pub fn prepare_migration_approval(
        &mut self,
        policy: &MigrationPolicy,
        anchor: &PublicKey,
        secret: &SecretKey,
    ) -> crate::Result<Option<Stored>> {
        let id = self.migration_approval_context(policy, anchor, secret)?;
        if !self
            .migrations
            .bootstrap_snapshot()
            .contains_key(policy.source())
        {
            self.check_vote_hold()?;
        }
        Ok(self
            .migrations
            .reserve_bootstrap(policy.source(), &id, &self.registry)?
            .then(|| Stored::MigrationBootstrapLock {
                source: policy.source().clone(),
                policy: id,
            }))
    }

    /// Approves the exact policy after its lock is restored from durable
    /// storage. The authority must hold the exclusive writer lock.
    pub fn endorse_migration_bootstrap(
        &self,
        policy: &MigrationPolicy,
        anchor: &PublicKey,
        secret: &SecretKey,
    ) -> crate::Result<MigrationApproval> {
        let id = self.migration_approval_context(policy, anchor, secret)?;
        if self.migrations.bootstrap_snapshot().get(policy.source()) != Some(&id) {
            return Err(
                ProtocolError::Invalid("migration approval has no matching durable lock").into(),
            );
        }
        Ok(MigrationApproval::endorse(
            policy.source(),
            &id,
            anchor,
            secret,
            &self.registry,
        )?)
    }

    /// Reserves the bootstrap lock for an approval by local identity `me`
    /// of every original anchor whose current signer it is. Append and
    /// restore the returned record, then call
    /// [`Node::endorse_local_migration_bootstrap`].
    pub fn prepare_local_migration_approval(
        &mut self,
        me: &PublicKey,
        policy: &MigrationPolicy,
    ) -> crate::Result<Option<Stored>> {
        let secret = self
            .locals
            .get(me)
            .ok_or(crate::Error::UnknownIdentity)?
            .secret
            .clone();
        let anchors = self.local_anchors(me, policy)?;
        let anchor = anchors.first().ok_or(ProtocolError::Invalid(
            "this identity is the current signer of no original anchor",
        ))?;
        self.prepare_migration_approval(policy, anchor, &secret)
    }

    /// The approvals of local identity `me`, one per original anchor whose
    /// current signer it is, once the lock is durable.
    pub fn endorse_local_migration_bootstrap(
        &self,
        me: &PublicKey,
        policy: &MigrationPolicy,
    ) -> crate::Result<Vec<MigrationApproval>> {
        let secret = &self
            .locals
            .get(me)
            .ok_or(crate::Error::UnknownIdentity)?
            .secret;
        self.local_anchors(me, policy)?
            .iter()
            .map(|anchor| self.endorse_migration_bootstrap(policy, anchor, secret))
            .collect()
    }

    fn local_anchors(
        &self,
        me: &PublicKey,
        policy: &MigrationPolicy,
    ) -> crate::Result<Vec<PublicKey>> {
        Ok(self
            .migration_approvers(policy)?
            .into_iter()
            .filter(|(_, signer)| *signer == me)
            .map(|(anchor, _)| anchor.clone())
            .collect())
    }

    fn migration_approval_context(
        &self,
        policy: &MigrationPolicy,
        anchor: &PublicKey,
        secret: &SecretKey,
    ) -> crate::Result<MigrationPolicyId> {
        self.require_lifecycle_writable(policy.source())?;
        let approvers = self.migration_approvers(policy)?;
        let signer = self.registry.get(secret.suite)?.sig_public(secret)?;
        if approvers.get(anchor).copied() != Some(&signer) {
            return Err(ProtocolError::SignerMismatch.into());
        }
        self.require_available_migration_voters(policy, MigrationStage::Voting)?;
        Ok(policy.id(&self.registry)?)
    }

    pub(super) fn migration_approvers(
        &self,
        policy: &MigrationPolicy,
    ) -> crate::Result<BTreeMap<&PublicKey, &PublicKey>> {
        self.require_migration_authority()?;
        let source = self
            .channels
            .get(policy.source())
            .ok_or(crate::Error::UnknownChannel)?;
        let mut approvers = BTreeMap::new();
        let mut signers = BTreeMap::new();
        let mut electorate = BTreeSet::new();
        for anchor in source.migration_anchors(&self.registry)? {
            let (owner, signer) = self.contacts.migration_owner(anchor)?;
            match signers.entry(signer) {
                Entry::Occupied(previous) if previous.get() != &owner => {
                    return Err(ProtocolError::Invalid(
                        "migration anchor signer represents multiple owners",
                    )
                    .into());
                }
                Entry::Occupied(_) => {}
                Entry::Vacant(entry) => {
                    entry.insert(owner.clone());
                }
            }
            electorate.insert(owner);
            approvers.insert(anchor, signer);
        }
        if !electorate
            .iter()
            .eq(policy.voters().iter().map(|voter| &voter.owner))
        {
            return Err(ProtocolError::Invalid(
                "migration electorate differs from original owners",
            )
            .into());
        }
        Ok(approvers)
    }
}
