//! Detached owner enrollment, key transitions, and recovery proofs.

use std::collections::BTreeSet;

use airc_crypto::{Digest, KemPublicKey, PublicKey, Registry, SecretKey, Signature, SuiteId};
use serde::{Deserialize, Serialize};

use crate::encoding::check_max;
use crate::{Error, Result, decode_strict, encode, limits, signing_input};

const VERSION: u8 = 1;
const DOMAIN: &str = "airc/owner-history/v1";

/// A detached record's statement hash using the suite of its enrollment.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct OwnerRecordId(pub Digest);

/// Stable owner ID derived from the enrollment statement.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct OwnerId(pub OwnerRecordId);

/// The operational signing and encapsulation keys of an owner.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct OwnerKeys {
    /// Verification key for authentication and delegation.
    pub signing: PublicKey,
    /// Encapsulation key in the same suite as the signing key.
    pub encapsulation: KemPublicKey,
}

impl OwnerKeys {
    fn validate(&self, registry: &Registry) -> Result<()> {
        if self.signing.suite != self.encapsulation.suite {
            return Err(Error::Invalid("owner keys use different suites"));
        }
        let suite = registry.get(self.signing.suite)?;
        suite.validate_signing_key(&self.signing)?;
        suite.validate_kem_key(&self.encapsulation)?;
        Ok(())
    }
}

/// Signers and threshold pinned by an enrolled owner.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct RecoveryPolicy {
    threshold: u8,
    signers: Vec<PublicKey>,
}

impl RecoveryPolicy {
    /// Constructs a policy from distinct keys. A single offline key uses a
    /// threshold of one.
    pub fn new(threshold: u8, mut signers: Vec<PublicKey>, registry: &Registry) -> Result<Self> {
        signers.sort_unstable();
        let policy = Self { threshold, signers };
        policy.validate(registry)?;
        Ok(policy)
    }

    fn validate(&self, registry: &Registry) -> Result<()> {
        if self.threshold == 0
            || usize::from(self.threshold) > self.signers.len()
            || self.signers.len() > limits::MAX_RECOVERY_SIGNERS
            || !self.signers.windows(2).all(|keys| keys[0] < keys[1])
        {
            return Err(Error::Invalid("invalid owner recovery policy"));
        }
        for signer in &self.signers {
            registry.get(signer.suite)?.validate_signing_key(signer)?;
        }
        Ok(())
    }

    fn includes(&self, signer: &PublicKey) -> bool {
        self.signers.binary_search(signer).is_ok()
    }
}

/// Position of a transition in the owner's key history.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct OwnerLink {
    /// Enrollment under which the transition is authorized.
    pub owner: OwnerId,
    /// Predecessor on the selected key history.
    pub previous: OwnerRecordId,
    /// Predecessor sequence plus one. Enrollment has sequence zero.
    pub sequence: u64,
    /// Keys established by the predecessor. A key rotation retires this pair.
    pub current: OwnerKeys,
}

/// Independent position signed by the recovery policy.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct RecoveryLink {
    /// Previous independently authorized record, starting at enrollment.
    pub previous: OwnerRecordId,
    /// Previous independent sequence plus one.
    pub sequence: u64,
}

/// Content covered by every signature on an owner record.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum OwnerChange {
    /// Establishes an owner and its first independent recovery policy.
    Enroll {
        /// Initial active keys.
        keys: OwnerKeys,
        /// First recovery policy.
        recovery: RecoveryPolicy,
    },
    /// Retires an active pair with both the old and the new signing keys.
    Rotate {
        /// Position and former pair.
        link: OwnerLink,
        /// Replacement keys.
        replacement: OwnerKeys,
    },
    /// Retires an active pair with recovery authority and replacement consent.
    Recover {
        /// Position and compromised pair.
        link: OwnerLink,
        /// Position in the independent recovery history.
        authority: RecoveryLink,
        /// Replacement keys.
        replacement: OwnerKeys,
    },
    /// Rotates the active pair and recovery policy with both authorities and
    /// both operational signing keys.
    SetRecovery {
        /// Position and former pair.
        link: OwnerLink,
        /// Position in the independent recovery history.
        authority: RecoveryLink,
        /// Replacement keys.
        replacement: OwnerKeys,
        /// Replacement policy.
        recovery: RecoveryPolicy,
    },
}

impl OwnerChange {
    /// Signs the same canonical statement an offline signer can share with
    /// the holder of its other endorsements.
    pub fn endorse(&self, secret: &SecretKey, registry: &Registry) -> Result<OwnerEndorsement> {
        let input = signing_input(DOMAIN, &encode_statement(self)?);
        let suite = registry.get(secret.suite)?;
        Ok(OwnerEndorsement {
            signer: suite.sig_public(secret)?,
            signature: suite.sign(secret, &input)?,
        })
    }

    /// Derives the pin for an enrollment statement. Verify the assembled
    /// history before using its keys and obtain the pin over a trusted route.
    pub fn enrollment_id(&self, registry: &Registry) -> Result<OwnerId> {
        let Self::Enroll { keys, .. } = self else {
            return Err(Error::Invalid("expected owner enrollment"));
        };
        let input = signing_input(DOMAIN, &encode_statement(self)?);
        Ok(OwnerId(record_id(keys.signing.suite, &input, registry)?))
    }
}

/// One signer's proof over the canonical statement.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct OwnerEndorsement {
    signer: PublicKey,
    signature: Signature,
}

/// A statement with its collected proofs. The statement bytes are kept as signed.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct OwnerRecord {
    payload: Vec<u8>,
    endorsements: Vec<OwnerEndorsement>,
}

impl OwnerRecord {
    /// Assembles a portable record. History verification checks authorization.
    pub fn new(change: &OwnerChange, mut endorsements: Vec<OwnerEndorsement>) -> Result<Self> {
        endorsements.sort_unstable_by(|a, b| a.signer.cmp(&b.signer));
        let record = Self {
            payload: encode_statement(change)?,
            endorsements,
        };
        record.validate_proofs()?;
        record.to_bytes()?;
        Ok(record)
    }

    /// Encodes a record in the detached portable format.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let bytes = encode(&(&self.payload, &self.endorsements))?;
        check_max("owner record", limits::MAX_OWNER_RECORD_BYTES, bytes.len())?;
        Ok(bytes)
    }

    /// Decodes one bounded, canonical record. This does not verify its proofs.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        check_max("owner record", limits::MAX_OWNER_RECORD_BYTES, bytes.len())?;
        let (payload, endorsements) = decode_strict(bytes)?;
        let record = Self {
            payload,
            endorsements,
        };
        record.validate_proofs()?;
        record.statement()?;
        Ok(record)
    }

    fn statement(&self) -> Result<OwnerChange> {
        check_max(
            "owner statement",
            limits::MAX_PAYLOAD_BYTES,
            self.payload.len(),
        )?;
        let (&version, statement) = self
            .payload
            .split_first()
            .ok_or(Error::Invalid("empty owner statement"))?;
        if version != VERSION {
            return Err(Error::Invalid("unsupported owner statement version"));
        }
        decode_strict(statement)
    }

    fn validate_proofs(&self) -> Result<()> {
        if self.endorsements.len() > 2 * limits::MAX_RECOVERY_SIGNERS + 2
            || !self
                .endorsements
                .windows(2)
                .all(|proofs| proofs[0].signer < proofs[1].signer)
        {
            return Err(Error::Invalid("invalid owner endorsements"));
        }
        Ok(())
    }

    fn verify_proofs(
        &self,
        input: &[u8],
        required: &[&PublicKey],
        policies: &[&RecoveryPolicy],
        registry: &Registry,
    ) -> Result<()> {
        self.validate_proofs()?;
        let signed = |key: &PublicKey| {
            self.endorsements
                .binary_search_by(|proof| proof.signer.cmp(key))
                .is_ok()
        };
        for proof in &self.endorsements {
            if !required.contains(&&proof.signer)
                && !policies.iter().any(|policy| policy.includes(&proof.signer))
            {
                return Err(Error::Invalid("unexpected owner endorsement"));
            }
            registry
                .get(proof.signer.suite)?
                .verify(&proof.signer, input, &proof.signature)?;
        }
        if !required.iter().all(|key| signed(key))
            || !policies.iter().all(|policy| {
                policy.signers.iter().filter(|key| signed(key)).count()
                    >= usize::from(policy.threshold)
            })
        {
            return Err(Error::Invalid("insufficient owner endorsements"));
        }
        Ok(())
    }
}

fn encode_statement(change: &OwnerChange) -> Result<Vec<u8>> {
    let payload = encode(&(VERSION, change))?;
    check_max("owner statement", limits::MAX_PAYLOAD_BYTES, payload.len())?;
    Ok(payload)
}

fn record_id(suite: SuiteId, input: &[u8], registry: &Registry) -> Result<OwnerRecordId> {
    Ok(OwnerRecordId(registry.get(suite)?.hash(&[input])))
}

/// The verified result of one portable history from a pinned enrollment.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct VerifiedOwnerHistory {
    owner: OwnerId,
    keys: OwnerKeys,
    recovery: RecoveryPolicy,
    records: Vec<OwnerRecordId>,
    authority: Vec<OwnerRecordId>,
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
            keys,
            recovery,
            records: vec![id.clone()],
            authority: vec![id],
        };
        let mut signing = BTreeSet::from([history.keys.signing.clone()]);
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
                    if recovery.signers.iter().any(|key| signing.contains(key)) {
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
                || !signing.insert(replacement.signing.clone())
                || !encapsulation.insert(replacement.encapsulation.clone())
            {
                return Err(Error::Invalid(
                    "replacement owner keys must be fresh and independent",
                ));
            }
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

    /// Stable enrollment pin this path verifies.
    pub fn owner(&self) -> &OwnerId {
        &self.owner
    }

    /// Active pair at the end of this path.
    pub fn keys(&self) -> &OwnerKeys {
        &self.keys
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
