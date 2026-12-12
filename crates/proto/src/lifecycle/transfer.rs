//! Detached continuity of a permanent seat's lifecycle authority.

use airc_crypto::{Digest, PublicKey, Registry, SecretKey, Signature};
use serde::{Deserialize, Serialize};

use crate::encoding::{detached, domain_hash, validate_digest};
use crate::{ChannelId, Error, MsgId, Result, limits, signing_input};

const DOMAIN: &str = "airc/channel-lifecycle-seat-transfer/v1";
detached! {
    STATEMENT: "lifecycle seat transfer statement", 1, limits::MAX_LIFECYCLE_TRANSFER_BYTES;
    TRANSFER: "lifecycle seat transfer", 1, limits::MAX_LIFECYCLE_TRANSFER_BYTES;
}

/// What the former and successor keys sign to transfer one permanent
/// seat's lifecycle authority.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct SeatTransferStatement {
    /// Group that holds the seat.
    pub channel: ChannelId,
    /// Original seat key in the group genesis.
    pub seat: PublicKey,
    /// Signed rotation accepted for this move.
    pub rotation: MsgId,
    /// Commitment of the preceding transfer, or genesis for the first move.
    pub previous: Option<Digest>,
    /// Seat key before the rotation.
    pub former: PublicKey,
    /// Seat key after the rotation.
    pub successor: PublicKey,
}

impl SeatTransferStatement {
    /// Signs the transfer with one of the two seat keys.
    pub fn endorse(&self, secret: &SecretKey, registry: &Registry) -> Result<Signature> {
        let bytes = self.encode(registry)?;
        let suite = registry.get(self.channel.suite())?;
        let signer = suite.sig_public(secret)?;
        if signer != self.former && signer != self.successor {
            return Err(Error::SignerMismatch);
        }
        Ok(suite.sign(secret, &signing_input(DOMAIN, &bytes))?)
    }

    fn encode(&self, registry: &Registry) -> Result<Vec<u8>> {
        super::check_group(&self.channel, registry)?;
        let suite = registry.get(self.channel.suite())?;
        if self.former == self.successor || self.previous.is_none() && self.former != self.seat {
            return Err(Error::Invalid("invalid lifecycle seat transfer endpoints"));
        }
        for key in [&self.seat, &self.former, &self.successor] {
            if key.suite != self.channel.suite() {
                return Err(Error::Invalid(
                    "lifecycle seat transfer key uses the wrong suite",
                ));
            }
            suite.validate_signing_key(key)?;
        }
        for digest in std::iter::once(&self.rotation.0).chain(&self.previous) {
            if digest.suite != self.channel.suite() {
                return Err(Error::Invalid(
                    "lifecycle seat transfer digest uses the wrong suite",
                ));
            }
            validate_digest(digest, registry, "invalid lifecycle seat transfer digest")?;
        }
        STATEMENT.encode(self)
    }
}

/// A detached seat transfer whose two signatures have been verified.
/// A replica still selects the current, undisputed chain for the seat.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct LifecycleSeatTransfer {
    statement: SeatTransferStatement,
    former: Signature,
    successor: Signature,
}

impl LifecycleSeatTransfer {
    /// Verifies the former and successor signatures over the same statement.
    pub fn new(
        statement: SeatTransferStatement,
        former: Signature,
        successor: Signature,
        registry: &Registry,
    ) -> Result<Self> {
        let bytes = statement.encode(registry)?;
        let suite = registry.get(statement.channel.suite())?;
        let signed = signing_input(DOMAIN, &bytes);
        suite.verify(&statement.former, &signed, &former)?;
        suite.verify(&statement.successor, &signed, &successor)?;
        let transfer = Self {
            statement,
            former,
            successor,
        };
        TRANSFER.check_size(&transfer.parts())?;
        Ok(transfer)
    }

    /// Decodes and verifies both signatures of a bounded, canonical transfer.
    pub fn from_bytes(bytes: &[u8], registry: &Registry) -> Result<Self> {
        let (statement, former, successor) = TRANSFER.decode(bytes)?;
        Self::new(statement, former, successor, registry)
    }

    /// Encodes the transfer, including its two signatures and file version.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        TRANSFER.encode(&self.parts())
    }

    /// The group, seat, rotation and keys authenticated by the signatures.
    pub fn statement(&self) -> &SeatTransferStatement {
        &self.statement
    }

    /// Hash of the signed statement. Re-signing it leaves this ID unchanged.
    pub fn commitment(&self, registry: &Registry) -> Result<Digest> {
        domain_hash(
            registry,
            self.statement.channel.suite(),
            DOMAIN,
            &self.statement.encode(registry)?,
        )
    }

    /// Verifies that this transfer continues the supplied transfer for the
    /// same seat. The replica checks for competing transfers separately.
    pub fn check_previous(&self, previous: &Self, registry: &Registry) -> Result<()> {
        if self.statement.channel == previous.statement.channel
            && self.statement.seat == previous.statement.seat
            && self.statement.former == previous.statement.successor
            && self.statement.rotation != previous.statement.rotation
            && self.statement.previous.as_ref() == Some(&previous.commitment(registry)?)
        {
            return Ok(());
        }
        Err(Error::Invalid(
            "lifecycle seat transfer does not continue the preceding transfer",
        ))
    }

    fn parts(&self) -> (&SeatTransferStatement, &Signature, &Signature) {
        (&self.statement, &self.former, &self.successor)
    }
}
