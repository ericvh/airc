//! Canonical evidence for the successor roster committed to by a cutover.

use airc_crypto::{Digest, KemPublicKey, PublicKey, Registry};
use serde::{Deserialize, Serialize};

use super::{MigrationOwner, validate_digest};
use crate::encoding::check_max;
use crate::{
    ChannelId, Error, HistoryAccess, Result, Role, decode_strict, encode, limits, signing_input,
};

const VERSION: u8 = 1;
const DOMAIN: &str = "airc/channel-migration-roster/v1";

/// The place an owner takes in the successor channel.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum MigrationStanding {
    /// The successor group's creator: a permanent admin with full history.
    Creator,
    /// A permanent observer named in the successor group's genesis.
    Observer,
    /// An ordinary member of the successor group.
    Member {
        /// Permission level in the successor.
        role: Role,
        /// Access to successor history before the member's admission.
        history: HistoryAccess,
    },
    /// One of the two parties of a successor direct channel.
    Party,
}

/// One owner's seat in the successor channel, bound to the keys it uses there.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct MigrationSeat {
    /// The owner the seat belongs to.
    pub owner: MigrationOwner,
    /// The owner's signing key in the successor suite.
    pub identity: PublicKey,
    /// The key successor channel keys are wrapped to.
    pub kem_key: KemPublicKey,
    /// The seat's place in the successor.
    pub standing: MigrationStanding,
}

/// Versioned evidence of the successor roster, one seat per owner in owner
/// order. A replica checks it against the source state and owner histories
/// separately.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct MigrationRoster {
    successor: ChannelId,
    seats: Vec<MigrationSeat>,
}

impl MigrationRoster {
    /// Orders the seats by owner and verifies the evidence's shape.
    pub fn new(
        successor: ChannelId,
        mut seats: Vec<MigrationSeat>,
        registry: &Registry,
    ) -> Result<Self> {
        seats.sort_unstable_by(|a, b| a.owner.cmp(&b.owner));
        let roster = Self { successor, seats };
        roster.validate(registry)?;
        Ok(roster)
    }

    /// The successor channel the roster seats owners in.
    pub fn successor(&self) -> &ChannelId {
        &self.successor
    }

    /// Seats in strictly ascending owner order.
    pub fn seats(&self) -> &[MigrationSeat] {
        &self.seats
    }

    /// The seat of an owner, if the roster gives it one.
    pub fn seat(&self, owner: &MigrationOwner) -> Option<&MigrationSeat> {
        self.seats
            .binary_search_by(|seat| seat.owner.cmp(owner))
            .ok()
            .map(|index| &self.seats[index])
    }

    /// Encodes the bounded, canonical evidence, including its version byte.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        encode(&(VERSION, self))
    }

    /// Decodes versioned evidence and verifies suites, keys, sizes, and order.
    pub fn from_bytes(bytes: &[u8], registry: &Registry) -> Result<Self> {
        check_max(
            "migration roster bytes",
            limits::MAX_MIGRATION_ROSTER_BYTES,
            bytes.len(),
        )?;
        let Some((&VERSION, payload)) = bytes.split_first() else {
            return Err(Error::Invalid("unsupported migration roster version"));
        };
        let roster: Self = decode_strict(payload)?;
        roster.validate(registry)?;
        Ok(roster)
    }

    /// Returns the successor-suite digest for the proposal's roster field.
    pub fn commitment(&self, registry: &Registry) -> Result<Digest> {
        let suite = registry.get(self.successor.suite())?;
        let domain = signing_input(DOMAIN, &[]);
        Ok(suite.hash(&[&domain, &self.to_bytes()?]))
    }

    fn validate(&self, registry: &Registry) -> Result<()> {
        let suite_id = self.successor.suite();
        let suite = registry.get(suite_id)?;
        validate_digest(self.successor.digest(), registry)?;
        let direct = self.successor.is_direct();
        check_seat_count(&self.successor, self.seats.len())?;
        if !self.seats.is_sorted_by(|a, b| a.owner < b.owner) {
            return Err(Error::Invalid(
                "duplicate or unsorted migration roster owners",
            ));
        }
        let mut identities = std::collections::BTreeSet::new();
        let mut creators = 0;
        for seat in &self.seats {
            if seat.identity.suite != suite_id || seat.kem_key.suite != suite_id {
                return Err(Error::Invalid("migration roster key uses another suite"));
            }
            suite.validate_signing_key(&seat.identity)?;
            suite.validate_kem_key(&seat.kem_key)?;
            if !identities.insert(&seat.identity) {
                return Err(Error::Invalid("migration roster repeats an identity"));
            }
            match &seat.owner {
                MigrationOwner::Legacy(key) => {
                    registry.get(key.suite)?.validate_signing_key(key)?
                }
                MigrationOwner::Enrolled(owner) => validate_digest(&owner.0.0, registry)?,
            }
            match (seat.standing, direct) {
                (MigrationStanding::Party, true) => {}
                (MigrationStanding::Creator, false) => creators += 1,
                (MigrationStanding::Observer | MigrationStanding::Member { .. }, false) => {}
                _ => {
                    return Err(Error::Invalid(
                        "migration roster standing does not fit the successor",
                    ));
                }
            }
        }
        if !direct && creators != 1 {
            return Err(Error::Invalid("a group successor roster needs one creator"));
        }
        // A direct channel's ID is derived from its two parties' keys.
        if direct
            && ChannelId::direct(&self.seats[0].identity, &self.seats[1].identity, registry)?
                != self.successor
        {
            return Err(Error::Invalid(
                "direct successor ID does not match the roster's parties",
            ));
        }
        let size = postcard::experimental::serialized_size(&(VERSION, self))
            .map_err(|error| Error::Encode(error.to_string()))?;
        check_max(
            "migration roster bytes",
            limits::MAX_MIGRATION_ROSTER_BYTES,
            size,
        )
    }
}

fn check_seat_count(successor: &ChannelId, count: usize) -> Result<()> {
    if successor.is_direct() {
        if count != 2 {
            return Err(Error::Invalid("a direct successor roster needs two seats"));
        }
        Ok(())
    } else {
        check_max(
            "migration roster seats",
            limits::MAX_MIGRATION_ROSTER_SEATS,
            count,
        )
    }
}
