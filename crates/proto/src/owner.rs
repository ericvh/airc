//! Detached owner enrollment, key transitions, and recovery proofs.

mod exchange;
mod history;
mod statement;

pub use exchange::OwnerExchange;
pub use history::VerifiedOwnerHistory;
pub use statement::{OwnerSigners, OwnerStatement};

use airc_crypto::{Digest, KemPublicKey, PublicKey, Registry, SecretKey, Signature, SuiteId};
use serde::{Deserialize, Serialize};

use crate::encoding::{Detached, check_max};
use crate::{Error, Result, decode_strict, encode, limits, signing_input};

const VERSION: u8 = 1;
const DOMAIN: &str = "airc/owner-history/v1";

/// A detached record's statement hash using the suite of its enrollment.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
pub struct OwnerRecordId(pub Digest);

/// Stable owner ID derived from the enrollment statement.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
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

    /// How many signers must endorse.
    pub fn threshold(&self) -> u8 {
        self.threshold
    }

    /// The signers in ascending order.
    pub fn signers(&self) -> &[PublicKey] {
        &self.signers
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

/// An endorsement file: the version byte and the canonical endorsement.
const ENDORSEMENT: Detached = Detached {
    what: "owner endorsement",
    version: 1,
    max: limits::MAX_OWNER_ENDORSEMENT_BYTES,
    unsupported: "unsupported owner endorsement version",
};

impl OwnerEndorsement {
    /// The key that made the signature.
    pub fn signer(&self) -> &PublicKey {
        &self.signer
    }

    /// Checks the signature over `change`.
    pub fn verify(&self, change: &OwnerChange, registry: &Registry) -> Result<()> {
        let input = signing_input(DOMAIN, &encode_statement(change)?);
        Ok(registry
            .get(self.signer.suite)?
            .verify(&self.signer, &input, &self.signature)?)
    }

    /// Encodes the endorsement in its versioned file format.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        ENDORSEMENT.encode(self)
    }

    /// Decodes a bounded, canonical endorsement. This does not verify it.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        ENDORSEMENT.decode(bytes)
    }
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
        STATEMENT.decode(&self.payload)
    }

    /// The change the record states. History verification checks it.
    pub fn change(&self) -> Result<OwnerChange> {
        self.statement()
    }

    /// The keys that endorsed the record, in ascending order.
    pub fn signers(&self) -> impl Iterator<Item = &PublicKey> {
        self.endorsements.iter().map(|proof| &proof.signer)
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
    STATEMENT.encode(change)
}

/// A statement inside a record: the version byte and the canonical change.
const STATEMENT: Detached = Detached {
    what: "owner statement",
    version: VERSION,
    max: limits::MAX_PAYLOAD_BYTES,
    unsupported: "unsupported owner statement version",
};

fn record_id(suite: SuiteId, input: &[u8], registry: &Registry) -> Result<OwnerRecordId> {
    Ok(OwnerRecordId(registry.get(suite)?.hash(&[input])))
}
