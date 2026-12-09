//! A group successor's first entries, written ahead of its cutover.
//!
//! Only the creator seat of a group successor can sign its genesis and the
//! grants that seat the roster's members: the successor's ID is the hash of
//! a genesis that names that seat. The creator seat's node can write these
//! entries before the cutover applies, as soon as it holds the proposal and
//! its roster, and export them as a [`SuccessorActivation`]. Any node that
//! applied the cutover then starts the successor from the file, whether or
//! not the creator seat is online. See `docs/succession.md`, "Activation
//! without the creator seat".

use airc_crypto::Registry;
use serde::Serialize;

use super::{MigrationId, validate_digest};
use crate::encoding::{Detached, check_max, take, take_seq};
use crate::{ChannelId, Envelope, Error, Result, Signed, limits};

const CODEC: Detached = Detached {
    what: "successor activation",
    version: 1,
    max: limits::MAX_SUCCESSOR_ACTIVATION_BYTES,
    unsupported: "unsupported successor activation version",
};

/// The genesis and first grants of a group successor, signed by its
/// creator seat, for the cutover `migration`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SuccessorActivation {
    successor: ChannelId,
    migration: MigrationId,
    envelopes: Vec<Signed<Envelope>>,
}

impl SuccessorActivation {
    /// The activation of `successor` for the cutover `migration` from
    /// `envelopes`, each of which must be a signed entry of `successor`.
    pub fn new(
        successor: ChannelId,
        migration: MigrationId,
        envelopes: Vec<Signed<Envelope>>,
        registry: &Registry,
    ) -> Result<Self> {
        let activation = Self {
            successor,
            migration,
            envelopes,
        };
        activation.validate(registry)?;
        CODEC.check_size(&activation.encoded())?;
        Ok(activation)
    }

    /// The successor channel.
    pub fn successor(&self) -> &ChannelId {
        &self.successor
    }

    /// The cutover whose roster determines the successor.
    pub fn migration(&self) -> &MigrationId {
        &self.migration
    }

    /// The signed entries, genesis first.
    pub fn envelopes(&self) -> &[Signed<Envelope>] {
        &self.envelopes
    }

    /// Encodes the activation behind its version byte.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        CODEC.encode(&self.encoded())
    }

    /// Decodes an activation within its bounds and checks that every entry
    /// is signed by its author and belongs to the successor.
    pub fn from_bytes(bytes: &[u8], registry: &Registry) -> Result<Self> {
        let payload = CODEC.payload(bytes)?;
        let (((successor, migration), count), rest): (((ChannelId, MigrationId), usize), _) =
            take(payload)?;
        check_count(count)?;
        let (envelopes, rest) = take_seq(rest, count)?;
        let activation = Self {
            successor,
            migration,
            envelopes,
        };
        CODEC.finish(&activation.encoded(), rest, bytes)?;
        activation.validate(registry)?;
        Ok(activation)
    }

    fn encoded(&self) -> impl Serialize + '_ {
        ((&self.successor, &self.migration), &self.envelopes)
    }

    fn validate(&self, registry: &Registry) -> Result<()> {
        if self.successor.is_direct() {
            return Err(Error::Invalid("only a group successor has an activation"));
        }
        validate_digest(self.successor.digest(), registry)?;
        validate_digest(&self.migration.0, registry)?;
        check_count(self.envelopes.len())?;
        for signed in &self.envelopes {
            if Envelope::open(signed, registry)?.envelope.channel != self.successor {
                return Err(Error::Invalid(
                    "successor activation entry belongs to another channel",
                ));
            }
        }
        Ok(())
    }
}

fn check_count(count: usize) -> Result<()> {
    if count == 0 {
        return Err(Error::Invalid("a successor activation holds its genesis"));
    }
    // The genesis and one grant per seat.
    check_max(
        "successor activation entries",
        limits::MAX_MIGRATION_ROSTER_SEATS + 1,
        count,
    )
}
