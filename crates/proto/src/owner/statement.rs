//! Owner statement files: a change to an owner key history, with the path
//! it extends, as signers endorse it and a daemon submits it.

use airc_crypto::{PublicKey, Registry, SecretKey};

use super::{
    OwnerChange, OwnerEndorsement, OwnerId, OwnerKeys, OwnerRecord, RecoveryPolicy, STATEMENT,
    VerifiedOwnerHistory, encode_statement,
};
use crate::encoding::{Detached, check_max};
use crate::{Error, Result, limits};

const FILE: Detached = Detached {
    what: "owner statement file",
    version: 1,
    max: limits::MAX_OWNER_STATEMENT_FILE_BYTES,
    unsupported: "unsupported owner statement file version",
};

/// The endorsements a change needs.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct OwnerSigners {
    /// Operational keys that must each sign.
    pub keys: Vec<PublicKey>,
    /// Recovery policies whose threshold of signers must sign.
    pub policies: Vec<RecoveryPolicy>,
}

impl OwnerSigners {
    /// Whether `key` is one of the keys asked to sign.
    pub fn includes(&self, key: &PublicKey) -> bool {
        self.keys.contains(key) || self.policies.iter().any(|policy| policy.includes(key))
    }
}

/// A change to an owner key history and the verified path it extends. An
/// enrollment extends no path.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct OwnerStatement {
    change: OwnerChange,
    path: Vec<OwnerRecord>,
}

impl OwnerStatement {
    /// An enrollment of `keys` with the recovery policy `recovery`.
    pub fn enroll(keys: OwnerKeys, recovery: RecoveryPolicy, registry: &Registry) -> Result<Self> {
        Self::new(OwnerChange::Enroll { keys, recovery }, Vec::new(), registry)
    }

    /// A planned owner key rotation of the path's active keys to
    /// `replacement`.
    pub fn rotate(
        path: Vec<OwnerRecord>,
        replacement: OwnerKeys,
        registry: &Registry,
    ) -> Result<Self> {
        let history = verify(&path, registry)?;
        let change = OwnerChange::Rotate {
            link: history.next_link(),
            replacement,
        };
        Self::new(change, path, registry)
    }

    /// An owner key recovery of the path's active keys to `replacement`,
    /// signed by the path's recovery policy.
    pub fn recover(
        path: Vec<OwnerRecord>,
        replacement: OwnerKeys,
        registry: &Registry,
    ) -> Result<Self> {
        let history = verify(&path, registry)?;
        let change = OwnerChange::Recover {
            link: history.next_link(),
            authority: history.next_authority(),
            replacement,
        };
        Self::new(change, path, registry)
    }

    /// A recovery policy change, which also rotates the active keys to
    /// `replacement`.
    pub fn set_recovery(
        path: Vec<OwnerRecord>,
        replacement: OwnerKeys,
        recovery: RecoveryPolicy,
        registry: &Registry,
    ) -> Result<Self> {
        let history = verify(&path, registry)?;
        let change = OwnerChange::SetRecovery {
            link: history.next_link(),
            authority: history.next_authority(),
            replacement,
            recovery,
        };
        Self::new(change, path, registry)
    }

    /// Checks that `path` verifies from its enrollment and that `change`
    /// extends it. An enrollment needs an empty path.
    pub fn new(change: OwnerChange, path: Vec<OwnerRecord>, registry: &Registry) -> Result<Self> {
        check_max(
            "owner statement path",
            limits::MAX_OWNER_TRANSFER_RECORDS,
            path.len(),
        )?;
        let statement = Self { change, path };
        statement.signers(registry)?;
        FILE.check_size(&statement.encoded()?)?;
        Ok(statement)
    }

    /// The change.
    pub fn change(&self) -> &OwnerChange {
        &self.change
    }

    /// The records of the path the change extends, enrollment first.
    pub fn path(&self) -> &[OwnerRecord] {
        &self.path
    }

    /// The owner the statement is about.
    pub fn owner(&self, registry: &Registry) -> Result<OwnerId> {
        match self.path.first() {
            Some(enrollment) => enrollment.change()?.enrollment_id(registry),
            None => self.change.enrollment_id(registry),
        }
    }

    /// The verified path the change extends; `None` for an enrollment.
    pub fn history(&self, registry: &Registry) -> Result<Option<VerifiedOwnerHistory>> {
        if self.path.is_empty() {
            return Ok(None);
        }
        verify(&self.path, registry).map(Some)
    }

    /// The endorsements the change needs.
    pub fn signers(&self, registry: &Registry) -> Result<OwnerSigners> {
        match (&self.change, self.history(registry)?) {
            (OwnerChange::Enroll { keys, recovery }, None) => {
                keys.validate(registry)?;
                recovery.validate(registry)?;
                if recovery.includes(&keys.signing) {
                    return Err(Error::Invalid(
                        "owner signing and recovery keys must be independent",
                    ));
                }
                Ok(OwnerSigners {
                    keys: vec![keys.signing.clone()],
                    policies: vec![recovery.clone()],
                })
            }
            (OwnerChange::Enroll { .. }, Some(_)) => {
                Err(Error::Invalid("repeated owner enrollment"))
            }
            (_, None) => Err(Error::Invalid("owner transition without its path")),
            (change, Some(history)) => history.required(change),
        }
    }

    /// Endorses the change with `secret`, whose key must be one the change
    /// asks to sign.
    pub fn endorse(&self, secret: &SecretKey, registry: &Registry) -> Result<OwnerEndorsement> {
        let signer = registry.get(secret.suite)?.sig_public(secret)?;
        if !self.signers(registry)?.includes(&signer) {
            return Err(Error::SignerMismatch);
        }
        self.change.endorse(secret, registry)
    }

    /// Assembles the record from `endorsements` and verifies the whole path
    /// with it. Returns the owner, the records from enrollment through the
    /// new one, and the verified history.
    pub fn assemble(
        &self,
        endorsements: Vec<OwnerEndorsement>,
        registry: &Registry,
    ) -> Result<(OwnerId, Vec<OwnerRecord>, VerifiedOwnerHistory)> {
        let owner = self.owner(registry)?;
        let mut records = self.path.clone();
        records.push(OwnerRecord::new(&self.change, endorsements)?);
        let history = VerifiedOwnerHistory::verify(&owner, &records, registry)?;
        Ok((owner, records, history))
    }

    fn encoded(&self) -> Result<(Vec<u8>, Vec<Vec<u8>>)> {
        Ok((
            encode_statement(&self.change)?,
            self.path
                .iter()
                .map(OwnerRecord::to_bytes)
                .collect::<Result<_>>()?,
        ))
    }

    /// Encodes the statement file.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        FILE.encode(&self.encoded()?)
    }

    /// Decodes a bounded, canonical statement file and checks that its path
    /// verifies and its change extends it. Endorsements are checked when the
    /// record is assembled.
    pub fn from_bytes(bytes: &[u8], registry: &Registry) -> Result<Self> {
        let (statement, path): (Vec<u8>, Vec<Vec<u8>>) = FILE.decode(bytes)?;
        check_max(
            "owner statement path",
            limits::MAX_OWNER_TRANSFER_RECORDS,
            path.len(),
        )?;
        let change = STATEMENT.decode(&statement)?;
        let path = path
            .iter()
            .map(|record| OwnerRecord::from_bytes(record))
            .collect::<Result<Vec<_>>>()?;
        Self::new(change, path, registry)
    }
}

fn verify(path: &[OwnerRecord], registry: &Registry) -> Result<VerifiedOwnerHistory> {
    let enrollment = path.first().ok_or(Error::Invalid("empty owner history"))?;
    let owner = enrollment.change()?.enrollment_id(registry)?;
    VerifiedOwnerHistory::verify(&owner, path, registry)
}
