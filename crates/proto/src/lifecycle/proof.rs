//! Portable evidence for a lifecycle statement, independent of channel keys.

mod authority;

use airc_crypto::{PublicKey, Registry};
use serde::{Deserialize, Serialize};

use super::{
    ArchiveBoundary, LifecycleAction, LifecycleApproval, LifecycleSeatTransfer, LifecycleStatement,
};
use crate::delegation::verify_historical_chain;
use crate::encoding::{check_max, detached, take, take_seq};
use crate::owner::{OwnerRecord, VerifiedOwnerHistory};
use crate::{ChannelId, Error, Genesis, Result, Signed, decode_strict, encode, limits};

detached! {
    PROOF: "channel lifecycle proof", 1, limits::MAX_LIFECYCLE_PROOF_BYTES;
}

/// Public evidence that establishes authority for an archive or deletion.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LifecycleEvidence {
    /// Public group genesis that determines the channel ID.
    pub genesis: Genesis,
    /// Exact committed archive boundary.
    pub boundary: Option<ArchiveBoundary>,
    /// Signed approvals of the same statement.
    pub approvals: Vec<Signed<LifecycleApproval>>,
    /// Detached transfers along the permanent seats' authority paths.
    pub seat_transfers: Vec<LifecycleSeatTransfer>,
    /// The creating owner's enrollment and subsequent records, oldest first.
    pub owner_history: Vec<OwnerRecord>,
}

/// A lifecycle decision verified against its detached evidence. A recipient
/// compares the claimed authority with its latest trusted evidence before
/// accepting the decision. Archive ancestry requires the replica's logs.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LifecycleProof {
    statement: LifecycleStatement,
    evidence: LifecycleEvidence,
    creating_owner: PublicKey,
    verified: authority::Verified,
}

#[derive(Serialize)]
struct Encoding<'a> {
    statement: &'a [u8],
    genesis: &'a [u8],
    boundary: Option<&'a [u8]>,
    approvals: &'a [Signed<LifecycleApproval>],
    seat_transfers: &'a [&'a [u8]],
    owner_history: &'a [&'a [u8]],
}

impl LifecycleProof {
    /// Assembles a proof, ordering approvals by authority and transfers by
    /// seat and predecessor. Checks the genesis, commitment, evidence paths,
    /// signatures and complete quorum.
    pub fn new(
        statement: LifecycleStatement,
        evidence: LifecycleEvidence,
        registry: &Registry,
    ) -> Result<Self> {
        let creating_owner = check_genesis(&statement, &evidence.genesis, registry)?;
        let proof = Self::verify(statement, evidence, creating_owner, false, registry)?;
        proof.with_encoding(registry, |encoding| PROOF.check_size(encoding))?;
        Ok(proof)
    }

    /// Reads the statement format to filter transfers before verifying a proof.
    /// This check establishes no authority or validity of the detached evidence.
    pub fn permits_peer_exchange(bytes: &[u8], registry: &Registry) -> Result<bool> {
        let (statement, _) = take::<&[u8]>(PROOF.payload(bytes)?)?;
        Ok(LifecycleStatement::from_bytes(statement, registry)?
            .action()
            .permits_peer_exchange())
    }

    /// Decodes a bounded, canonical proof for the group the recipient
    /// expected. The genesis and evidence are sufficient to verify its
    /// signatures without opening a channel body.
    pub fn from_bytes(bytes: &[u8], expected: &ChannelId, registry: &Registry) -> Result<Self> {
        let payload = PROOF.payload(bytes)?;
        let (statement_bytes, rest) = take::<&[u8]>(payload)?;
        let statement = LifecycleStatement::from_bytes(statement_bytes, registry)?;
        if statement.channel() != expected {
            return Err(Error::Invalid("lifecycle proof names another group"));
        }
        let ((genesis_bytes, boundary), rest) = take::<(&[u8], Option<&[u8]>)>(rest)?;
        check_max(
            "lifecycle genesis",
            limits::MAX_ENVELOPE_BYTES,
            genesis_bytes.len(),
        )?;
        let genesis = decode_strict(genesis_bytes)?;
        let creating_owner = check_genesis(&statement, &genesis, registry)?;
        let (approvals, rest) = take_list(rest, "lifecycle approvals", 1 + limits::MAX_OBSERVERS)?;
        let (transfers, rest) = take_list(
            rest,
            "lifecycle seat transfers",
            limits::MAX_LIFECYCLE_SEAT_TRANSFERS,
        )?;
        let (history, rest) = take_list(
            rest,
            "lifecycle owner history records",
            limits::MAX_OWNER_TRANSFER_RECORDS,
        )?;
        PROOF.finish(
            &Encoding {
                statement: statement_bytes,
                genesis: genesis_bytes,
                boundary,
                approvals: &approvals,
                seat_transfers: &transfers,
                owner_history: &history,
            },
            rest,
            bytes,
        )?;
        let evidence = LifecycleEvidence {
            genesis,
            boundary: boundary
                .map(|bytes| ArchiveBoundary::from_bytes(bytes, statement.action(), registry))
                .transpose()?,
            approvals,
            seat_transfers: transfers
                .into_iter()
                .map(|bytes| LifecycleSeatTransfer::from_bytes(bytes, registry))
                .collect::<Result<_>>()?,
            owner_history: history
                .into_iter()
                .map(OwnerRecord::from_bytes)
                .collect::<Result<_>>()?,
        };
        Self::verify(statement, evidence, creating_owner, true, registry)
    }

    /// Encodes the proof with its version byte and bounded evidence.
    pub fn to_bytes(&self, registry: &Registry) -> Result<Vec<u8>> {
        self.with_encoding(registry, |encoding| PROOF.encode(encoding))
    }

    fn with_encoding<T>(
        &self,
        registry: &Registry,
        use_encoding: impl FnOnce(&Encoding<'_>) -> Result<T>,
    ) -> Result<T> {
        let evidence = &self.evidence;
        let statement = self.statement.to_bytes(registry)?;
        let genesis = encode(&evidence.genesis)?;
        check_max(
            "lifecycle genesis",
            limits::MAX_ENVELOPE_BYTES,
            genesis.len(),
        )?;
        let boundary = evidence
            .boundary
            .as_ref()
            .map(ArchiveBoundary::to_bytes)
            .transpose()?;
        let transfers: Vec<_> = evidence
            .seat_transfers
            .iter()
            .map(LifecycleSeatTransfer::to_bytes)
            .collect::<Result<_>>()?;
        let history: Vec<_> = evidence
            .owner_history
            .iter()
            .map(OwnerRecord::to_bytes)
            .collect::<Result<_>>()?;
        use_encoding(&Encoding {
            statement: &statement,
            genesis: &genesis,
            boundary: boundary.as_deref(),
            approvals: &evidence.approvals,
            seat_transfers: &transfers.iter().map(Vec::as_slice).collect::<Vec<_>>(),
            owner_history: &history.iter().map(Vec::as_slice).collect::<Vec<_>>(),
        })
    }

    /// The group and transition endorsed by the authorities.
    pub fn statement(&self) -> &LifecycleStatement {
        &self.statement
    }

    /// Evidence authenticated by the expected group ID and the signatures.
    pub fn evidence(&self) -> &LifecycleEvidence {
        &self.evidence
    }

    /// The original accountable root in the genesis, before any succession.
    pub fn creating_owner(&self) -> &PublicKey {
        &self.creating_owner
    }

    /// Verified approvals, with the creating owner first and then observer
    /// approvals ordered by their original seat keys.
    pub fn approvals(&self) -> &[LifecycleApproval] {
        &self.verified.approvals
    }

    /// Verified owner history supplied for the genesis owner.
    pub fn creating_owner_history(&self) -> Option<&VerifiedOwnerHistory> {
        self.verified.owner_history.as_ref()
    }

    fn verify(
        statement: LifecycleStatement,
        mut evidence: LifecycleEvidence,
        creating_owner: PublicKey,
        canonical: bool,
        registry: &Registry,
    ) -> Result<Self> {
        match (statement.action(), &evidence.boundary) {
            (
                LifecycleAction::Archive { .. }
                | LifecycleAction::ArchiveWithStructuralRanges { .. },
                Some(boundary),
            ) => {
                statement.check_archive_boundary(boundary, registry)?;
                if boundary.is_structural(&evidence.genesis.creator, 0)
                    || !boundary
                        .history()
                        .heads()
                        .iter()
                        .any(|head| head.author == evidence.genesis.creator)
                {
                    return Err(Error::Invalid("archive boundary requires the genesis"));
                }
            }
            (LifecycleAction::Delete, None) => {}
            _ => {
                return Err(Error::Invalid(
                    "lifecycle proof has the wrong boundary evidence",
                ));
            }
        }
        let verified = authority::verify(
            &statement,
            &mut evidence,
            &creating_owner,
            canonical,
            registry,
        )?;
        Ok(Self {
            statement,
            evidence,
            creating_owner,
            verified,
        })
    }
}

fn check_genesis(
    statement: &LifecycleStatement,
    genesis: &Genesis,
    registry: &Registry,
) -> Result<PublicKey> {
    let channel = statement.channel();
    genesis.check(channel.suite())?;
    if &genesis.channel_id(registry)? != channel {
        return Err(Error::Invalid("lifecycle genesis does not match the group"));
    }
    registry
        .get(channel.suite())?
        .validate_signing_key(&genesis.creator)?;
    let principal =
        verify_historical_chain(&genesis.creator_chain, &genesis.creator, channel, registry)?;
    if principal.sub.is_some() {
        return Err(Error::Invalid("a sub-identity cannot create a group"));
    }
    Ok(principal.owner)
}

fn take_list<'a, T: Deserialize<'a>>(
    bytes: &'a [u8],
    what: &'static str,
    max: usize,
) -> Result<(Vec<T>, &'a [u8])> {
    let (count, rest) = take(bytes)?;
    check_max(what, max, count)?;
    take_seq(rest, count)
}
