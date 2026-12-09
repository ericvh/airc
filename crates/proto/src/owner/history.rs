//! Authorization and predecessor checks for a complete portable history.

use std::collections::BTreeSet;

use airc_crypto::{PublicKey, Registry};

use super::{
    DOMAIN, OwnerChange, OwnerId, OwnerKeys, OwnerLink, OwnerRecord, OwnerRecordId, OwnerSigners,
    RecoveryLink, RecoveryPolicy, record_id,
};
use crate::{Error, Result, signing_input};

/// The verified result of one portable history from a pinned enrollment.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct VerifiedOwnerHistory {
    owner: OwnerId,
    keys: OwnerKeys,
    recovery: RecoveryPolicy,
    records: Vec<OwnerRecordId>,
    authority: Vec<OwnerRecordId>,
    signing_keys: BTreeSet<PublicKey>,
    pairs: Vec<OwnerKeys>,
}

impl VerifiedOwnerHistory {
    /// Verifies a complete path from `pin`, in predecessor order. Competing
    /// paths must be reconciled before trusting the current keys.
    pub fn verify(pin: &OwnerId, records: &[OwnerRecord], registry: &Registry) -> Result<Self> {
        let (enrollment, updates) = records
            .split_first()
            .ok_or(Error::Invalid("empty owner history"))?;
        let OwnerChange::Enroll { keys, recovery } = enrollment.statement()? else {
            return Err(Error::Invalid("expected owner enrollment"));
        };
        let input = signing_input(DOMAIN, &enrollment.payload);
        let hash_suite = keys.signing.suite;
        let id = record_id(hash_suite, &input, registry)?;
        if pin.0 != id {
            return Err(Error::Invalid("owner enrollment does not match pin"));
        }
        keys.validate(registry)?;
        recovery.validate(registry)?;
        if recovery.includes(&keys.signing) {
            return Err(Error::Invalid(
                "owner signing and recovery keys must be independent",
            ));
        }
        enrollment.verify_proofs(&input, &[&keys.signing], &[&recovery], registry)?;

        let mut history = Self {
            owner: pin.clone(),
            signing_keys: BTreeSet::from([keys.signing.clone()]),
            pairs: vec![keys.clone()],
            keys,
            recovery,
            records: vec![id.clone()],
            authority: vec![id],
        };
        let mut encapsulation = BTreeSet::from([history.keys.encapsulation.clone()]);
        let mut recovery_signers: BTreeSet<_> = history.recovery.signers.iter().cloned().collect();
        for record in updates {
            let input = signing_input(DOMAIN, &record.payload);
            let id = record_id(hash_suite, &input, registry)?;
            let replacement = match record.statement()? {
                OwnerChange::Enroll { .. } => {
                    return Err(Error::Invalid("repeated owner enrollment"));
                }
                OwnerChange::Rotate { link, replacement } => {
                    history.check_link(&link)?;
                    record.verify_proofs(
                        &input,
                        &[&history.keys.signing, &replacement.signing],
                        &[],
                        registry,
                    )?;
                    replacement
                }
                OwnerChange::Recover {
                    link,
                    authority,
                    replacement,
                } => {
                    history.check_link(&link)?;
                    history.check_authority(&authority)?;
                    record.verify_proofs(
                        &input,
                        &[&replacement.signing],
                        &[&history.recovery],
                        registry,
                    )?;
                    history.authority.push(id.clone());
                    replacement
                }
                OwnerChange::SetRecovery {
                    link,
                    authority,
                    replacement,
                    recovery,
                } => {
                    history.check_link(&link)?;
                    history.check_authority(&authority)?;
                    recovery.validate(registry)?;
                    if recovery
                        .signers
                        .iter()
                        .any(|key| history.signing_keys.contains(key))
                    {
                        return Err(Error::Invalid(
                            "owner signing and recovery keys must be independent",
                        ));
                    }
                    record.verify_proofs(
                        &input,
                        &[&history.keys.signing, &replacement.signing],
                        &[&history.recovery, &recovery],
                        registry,
                    )?;
                    recovery_signers.extend(recovery.signers.iter().cloned());
                    history.recovery = recovery;
                    history.authority.push(id.clone());
                    replacement
                }
            };
            replacement.validate(registry)?;
            if recovery_signers.contains(&replacement.signing)
                || !history.signing_keys.insert(replacement.signing.clone())
                || !encapsulation.insert(replacement.encapsulation.clone())
            {
                return Err(Error::Invalid(
                    "replacement owner keys must be fresh and independent",
                ));
            }
            history.pairs.push(replacement.clone());
            history.keys = replacement;
            history.records.push(id);
        }
        Ok(history)
    }

    fn check_link(&self, link: &OwnerLink) -> Result<()> {
        if link.owner != self.owner
            || self.records.last() != Some(&link.previous)
            || usize::try_from(link.sequence).ok() != Some(self.records.len())
            || link.current != self.keys
        {
            return Err(Error::Invalid(
                "owner transition does not extend its predecessor",
            ));
        }
        Ok(())
    }

    fn check_authority(&self, link: &RecoveryLink) -> Result<()> {
        if self.authority.last() != Some(&link.previous)
            || usize::try_from(link.sequence).ok() != Some(self.authority.len())
        {
            return Err(Error::Invalid(
                "owner recovery does not extend its authority",
            ));
        }
        Ok(())
    }

    /// The endorsements `change` needs to extend this path: its operational
    /// signers and the recovery policies whose thresholds must sign. Fails
    /// when `change` does not extend the path's tip.
    pub fn required(&self, change: &OwnerChange) -> Result<OwnerSigners> {
        let (keys, policies) = match change {
            OwnerChange::Enroll { .. } => {
                return Err(Error::Invalid("repeated owner enrollment"));
            }
            OwnerChange::Rotate { link, replacement } => {
                self.check_link(link)?;
                (
                    vec![self.keys.signing.clone(), replacement.signing.clone()],
                    Vec::new(),
                )
            }
            OwnerChange::Recover {
                link,
                authority,
                replacement,
            } => {
                self.check_link(link)?;
                self.check_authority(authority)?;
                (
                    vec![replacement.signing.clone()],
                    vec![self.recovery.clone()],
                )
            }
            OwnerChange::SetRecovery {
                link,
                authority,
                replacement,
                recovery,
            } => {
                self.check_link(link)?;
                self.check_authority(authority)?;
                (
                    vec![self.keys.signing.clone(), replacement.signing.clone()],
                    vec![self.recovery.clone(), recovery.clone()],
                )
            }
        };
        Ok(OwnerSigners { keys, policies })
    }

    /// The position a transition extending this path names.
    pub(super) fn next_link(&self) -> OwnerLink {
        OwnerLink {
            owner: self.owner.clone(),
            previous: self.records.last().expect("enrollment").clone(),
            sequence: self.records.len() as u64,
            current: self.keys.clone(),
        }
    }

    /// The independent position a recovery or policy change extending this
    /// path names.
    pub(super) fn next_authority(&self) -> RecoveryLink {
        RecoveryLink {
            previous: self.authority.last().expect("enrollment").clone(),
            sequence: self.authority.len() as u64,
        }
    }

    /// Stable enrollment pin this path verifies.
    pub fn owner(&self) -> &OwnerId {
        &self.owner
    }

    /// Active pair at the end of this path.
    pub fn keys(&self) -> &OwnerKeys {
        &self.keys
    }

    /// Every operational signer verified on this path, including the active key.
    pub fn signing_keys(&self) -> impl Iterator<Item = &PublicKey> {
        self.signing_keys.iter()
    }

    /// Every key pair this path made active, in path order, ending with the
    /// active pair.
    pub fn key_pairs(&self) -> &[OwnerKeys] {
        &self.pairs
    }

    /// Current independent policy at the end of this path.
    pub fn recovery(&self) -> &RecoveryPolicy {
        &self.recovery
    }

    /// Statement IDs on this path, starting with enrollment.
    pub fn records(&self) -> &[OwnerRecordId] {
        &self.records
    }

    /// Independently authorized record IDs, starting with enrollment.
    pub fn authority(&self) -> &[OwnerRecordId] {
        &self.authority
    }
}
