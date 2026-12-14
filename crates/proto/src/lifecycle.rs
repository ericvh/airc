//! Detached statements and endorsements for group-channel lifecycle decisions.
//!
//! These types validate encoding, commitments, and signatures. Replica
//! authority depends on the genesis and latest verified authority evidence.

use airc_crypto::{Digest, PublicKey, Registry, SecretKey};
use serde::{Deserialize, Serialize};

use crate::encoding::{detached, domain_hash, validate_digest};
use crate::migration::MigrationHistory;
use crate::owner::OwnerRecordId;
use crate::{ChannelId, Error, Result, Signable, Signed, limits};

mod archive;
mod exchange;
mod proof;
mod transfer;

pub use archive::{ArchiveBoundary, ArchiveStructuralRange};
pub use exchange::{
    ArchiveClaim, DeletionClaim, LifecycleClaim, LifecycleExchange, LifecycleProofRef,
};
pub use proof::{LifecycleDraft, LifecycleEvidence, LifecycleProof};
pub use transfer::{LifecycleSeatTransfer, SeatTransferStatement};

const STATEMENT_DOMAIN: &str = "airc/channel-lifecycle-statement/v1";
detached! {
    STATEMENT: "channel lifecycle statement", 1, limits::MAX_LIFECYCLE_STATEMENT_BYTES;
}
detached! {
    APPROVAL: "channel lifecycle approval", 1, limits::MAX_LIFECYCLE_APPROVAL_FILE_BYTES;
}

/// A transition of the group named by a lifecycle statement.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum LifecycleAction {
    /// Close the group at the committed author-log boundary.
    Archive {
        /// Commitment of the detached boundary evidence.
        boundary: Digest,
    },
    /// Permanently retire the group ID.
    Delete,
    /// Close the group at exact heads with signed structural ranges.
    ArchiveWithStructuralRanges {
        /// Commitment to the heads and structural ranges.
        boundary: Digest,
    },
}

impl LifecycleAction {
    /// Whether this format carries the scope required for peer delivery.
    pub fn permits_peer_exchange(&self) -> bool {
        !matches!(self, Self::Archive { .. })
    }
}

/// A group transition whose identity stays the same when authorities
/// renew its endorsements.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct LifecycleStatement {
    channel: ChannelId,
    action: LifecycleAction,
}

impl LifecycleStatement {
    /// Commits to exact archive heads in the original heads-only format.
    pub fn archive(boundary: &MigrationHistory, registry: &Registry) -> Result<Self> {
        let statement = Self {
            channel: boundary.source().clone(),
            action: LifecycleAction::Archive {
                boundary: boundary.commitment(registry)?,
            },
        };
        statement.validate(registry)?;
        Ok(statement)
    }

    /// Commits to the exact author-log heads and structural ranges.
    pub fn archive_boundary(boundary: &ArchiveBoundary, registry: &Registry) -> Result<Self> {
        let statement = Self {
            channel: boundary.history().source().clone(),
            action: boundary.action(registry)?,
        };
        statement.validate(registry)?;
        Ok(statement)
    }

    /// Identifies the group whose retirement the authorities can endorse.
    pub fn delete(channel: ChannelId, registry: &Registry) -> Result<Self> {
        let statement = Self {
            channel,
            action: LifecycleAction::Delete,
        };
        statement.validate(registry)?;
        Ok(statement)
    }

    /// Group named by the statement.
    pub fn channel(&self) -> &ChannelId {
        &self.channel
    }

    /// Transition proposed for the group.
    pub fn action(&self) -> &LifecycleAction {
        &self.action
    }

    /// Encodes the statement in the versioned detached format.
    pub fn to_bytes(&self, registry: &Registry) -> Result<Vec<u8>> {
        self.validate(registry)?;
        STATEMENT.encode(self)
    }

    /// Reads a bounded, canonical statement for a group.
    pub fn from_bytes(bytes: &[u8], registry: &Registry) -> Result<Self> {
        let statement: Self = STATEMENT.decode(bytes)?;
        statement.validate(registry)?;
        Ok(statement)
    }

    /// Commitment that each endorsement signs and that orders archives.
    pub fn commitment(&self, registry: &Registry) -> Result<Digest> {
        domain_hash(
            registry,
            self.channel.suite(),
            STATEMENT_DOMAIN,
            &self.to_bytes(registry)?,
        )
    }

    /// Checks that the supplied archive boundary is exactly the committed one.
    /// Contiguity, validity and causal closure require the replica's history.
    pub fn check_boundary_commitment(
        &self,
        evidence: &MigrationHistory,
        registry: &Registry,
    ) -> Result<()> {
        self.validate(registry)?;
        if let LifecycleAction::Archive { boundary } = &self.action
            && evidence.source() == &self.channel
            && &evidence.commitment(registry)? == boundary
        {
            return Ok(());
        }
        Err(Error::Invalid(
            "archive boundary does not match the statement",
        ))
    }

    /// Checks the exact archive evidence against its signed commitment.
    pub fn check_archive_boundary(
        &self,
        evidence: &ArchiveBoundary,
        registry: &Registry,
    ) -> Result<()> {
        self.validate(registry)?;
        if evidence.history().source() == &self.channel && evidence.action(registry)? == self.action
        {
            return Ok(());
        }
        Err(Error::Invalid(
            "archive boundary does not match the statement",
        ))
    }

    /// Signs this statement as an authority candidate under its claimed head.
    pub fn endorse(
        &self,
        approver: LifecycleApprover,
        head: LifecycleAuthorityHead,
        secret: &SecretKey,
        registry: &Registry,
    ) -> Result<Signed<LifecycleApproval>> {
        self.check_approver(&approver)?;
        Signed::seal(
            &LifecycleApproval {
                statement: self.commitment(registry)?,
                approver,
                head,
                signer: registry.get(secret.suite)?.sig_public(secret)?,
            },
            secret,
            registry,
        )
    }

    /// Checks the signature and statement binding. The replica still must
    /// verify that this key and head are current for the claimed authority.
    pub fn check_approval(
        &self,
        signed: &Signed<LifecycleApproval>,
        registry: &Registry,
    ) -> Result<LifecycleApproval> {
        let approval = signed.open(registry)?.value;
        if approval.statement != self.commitment(registry)? {
            return Err(Error::Invalid(
                "lifecycle approval signs a different statement",
            ));
        }
        self.check_approver(&approval.approver)?;
        Ok(approval)
    }

    fn validate(&self, registry: &Registry) -> Result<()> {
        check_group(&self.channel, registry)?;
        if let LifecycleAction::Archive { boundary }
        | LifecycleAction::ArchiveWithStructuralRanges { boundary } = &self.action
        {
            if boundary.suite != self.channel.suite() {
                return Err(Error::Invalid("archive boundary uses the wrong suite"));
            }
            validate_digest(boundary, registry, "invalid archive boundary digest")?;
        }
        Ok(())
    }

    fn check_approver(&self, approver: &LifecycleApprover) -> Result<()> {
        if matches!(approver, LifecycleApprover::Observer(_))
            && self.action != LifecycleAction::Delete
        {
            return Err(Error::Invalid("only deletion takes observer approvals"));
        }
        Ok(())
    }
}

fn check_group(channel: &ChannelId, registry: &Registry) -> Result<()> {
    if channel.is_direct() {
        return Err(Error::Invalid(
            "channel lifecycle decisions require a group",
        ));
    }
    validate_digest(
        channel.digest(),
        registry,
        "invalid lifecycle channel digest",
    )
}

/// The authority claimed by a lifecycle endorsement.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug, Serialize, Deserialize)]
pub enum LifecycleApprover {
    /// The owner accountable for the creator seat.
    CreatingOwner,
    /// The permanent observer named by its original seat key in the genesis.
    Observer(PublicKey),
}

/// The authority evidence under which an approval was signed.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum LifecycleAuthorityHead {
    /// Authority anchored in the group genesis, including any creator delegation.
    Genesis,
    /// The owner's verified enrollment, rotation, or recovery record.
    OwnerHistory(OwnerRecordId),
    /// The detached transfer establishing the seat's current lifecycle key.
    SeatTransfer(Digest),
}

/// The payload signed by a lifecycle authority over an exact statement.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct LifecycleApproval {
    statement: Digest,
    approver: LifecycleApprover,
    head: LifecycleAuthorityHead,
    signer: PublicKey,
}

impl LifecycleApproval {
    /// Encodes a signed endorsement as a versioned file.
    pub fn to_file(signed: &Signed<Self>) -> Result<Vec<u8>> {
        APPROVAL.encode(signed)
    }

    /// Reads the exact signed endorsement for later statement verification.
    pub fn from_file(bytes: &[u8]) -> Result<Signed<Self>> {
        APPROVAL.decode(bytes)
    }

    /// The authority that the signer claims.
    pub fn approver(&self) -> &LifecycleApprover {
        &self.approver
    }

    /// Authority head committed to by this signature.
    pub fn head(&self) -> &LifecycleAuthorityHead {
        &self.head
    }
}

impl Signable for LifecycleApproval {
    const DOMAIN: &'static str = "airc/channel-lifecycle-approval/v1";
    const MAX_PAYLOAD_BYTES: usize = limits::MAX_LIFECYCLE_APPROVAL_BYTES;

    fn signer(&self) -> &PublicKey {
        &self.signer
    }

    fn validate(&self, registry: &Registry) -> Result<()> {
        validate_digest(
            &self.statement,
            registry,
            "invalid lifecycle statement commitment",
        )?;
        if let LifecycleApprover::Observer(seat) = &self.approver {
            if seat.suite != self.statement.suite || self.signer.suite != seat.suite {
                return Err(Error::Invalid("lifecycle observer uses the wrong suite"));
            }
            match &self.head {
                LifecycleAuthorityHead::Genesis if &self.signer != seat => {
                    return Err(Error::Invalid(
                        "genesis observer approval must be signed by its seat",
                    ));
                }
                LifecycleAuthorityHead::OwnerHistory(_) => {
                    return Err(Error::Invalid(
                        "observer approval requires genesis or a seat transfer",
                    ));
                }
                _ => {}
            }
            registry.get(seat.suite)?.validate_signing_key(seat)?;
        }
        match &self.head {
            LifecycleAuthorityHead::Genesis => Ok(()),
            LifecycleAuthorityHead::OwnerHistory(record) => {
                validate_digest(&record.0, registry, "invalid lifecycle owner history head")
            }
            LifecycleAuthorityHead::SeatTransfer(digest) => {
                if digest.suite != self.statement.suite {
                    return Err(Error::Invalid(
                        "lifecycle seat transfer head uses the wrong suite",
                    ));
                }
                validate_digest(digest, registry, "invalid lifecycle seat transfer head")
            }
        }
    }
}
