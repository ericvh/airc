//! Canonical evidence for the successor roster committed to by a cutover.

use airc_crypto::{Digest, KemPublicKey, PublicKey, Registry};
use serde::{Deserialize, Serialize};

use super::{MigrationOwner, validate_digest};
use crate::encoding::{Detached, check_max, take, take_seq};
use crate::{
    ChannelId, Error, Genesis, HistoryAccess, Observer, Result, Role, limits, signing_input,
};

const CODEC: Detached = Detached {
    what: "migration roster bytes",
    version: 1,
    max: limits::MAX_MIGRATION_ROSTER_BYTES,
    unsupported: "unsupported migration roster version",
};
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

/// The terms of a group successor's genesis that its seats do not fix.
/// With the creator and observer seats they determine the genesis, and so
/// the successor's ID.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct SuccessorTerms {
    /// Display name of the successor.
    pub name: String,
    /// Distinguishes successors with equal seats and name.
    pub nonce: [u8; 16],
    /// The successor's hop limit.
    pub max_hops: u8,
    /// Longest validity window of a sub-delegation admitted in the successor.
    pub sub_lifetime_ms: u64,
    /// Sub-identities one issuer may have as members at a time.
    pub max_subs: u8,
}

/// Versioned evidence of the successor roster, one seat per owner in owner
/// order. The successor's ID is derived from it: from the genesis of a group
/// successor, or from the two parties of a direct one. A replica checks the
/// seats against the source state and owner histories separately.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct MigrationRoster {
    successor: ChannelId,
    terms: Option<SuccessorTerms>,
    seats: Vec<MigrationSeat>,
}

impl MigrationRoster {
    /// A group successor: the creator, observers, and members of `seats`,
    /// under `terms`. The successor's ID is its genesis' ID.
    pub fn group(
        terms: SuccessorTerms,
        seats: Vec<MigrationSeat>,
        registry: &Registry,
    ) -> Result<Self> {
        let creator = seats
            .iter()
            .find(|seat| seat.standing == MigrationStanding::Creator)
            .ok_or(Error::Invalid("a group successor roster needs one creator"))?;
        let genesis = genesis(creator, &seats, &terms);
        Self::new(genesis.channel_id(registry)?, Some(terms), seats, registry)
    }

    /// A direct successor between the two parties of `seats`.
    pub fn direct(seats: Vec<MigrationSeat>, registry: &Registry) -> Result<Self> {
        let [a, b] = seats.as_slice() else {
            return Err(Error::Invalid("a direct successor roster needs two seats"));
        };
        let successor = ChannelId::direct(&a.identity, &b.identity, registry)?;
        Self::new(successor, None, seats, registry)
    }

    fn new(
        successor: ChannelId,
        terms: Option<SuccessorTerms>,
        mut seats: Vec<MigrationSeat>,
        registry: &Registry,
    ) -> Result<Self> {
        seats.sort_unstable_by(|a, b| a.owner.cmp(&b.owner));
        let roster = Self {
            successor,
            terms,
            seats,
        };
        roster.validate(registry)?;
        Ok(roster)
    }

    /// The genesis of a group successor, which only its creator seat's
    /// identity can sign.
    pub fn genesis(&self) -> Option<Genesis> {
        let terms = self.terms.as_ref()?;
        let creator = self
            .seats
            .iter()
            .find(|seat| seat.standing == MigrationStanding::Creator)?;
        Some(genesis(creator, &self.seats, terms))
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

    /// The seat whose successor identity is `identity`. No two seats share
    /// a signing key.
    pub fn seated(&self, identity: &PublicKey) -> Option<&MigrationSeat> {
        self.seats.iter().find(|seat| seat.identity == *identity)
    }

    /// Encodes the bounded, canonical evidence, including its version byte.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        CODEC.encode(self)
    }

    /// Decodes versioned evidence and verifies suites, keys, sizes, and order.
    pub fn from_bytes(bytes: &[u8], registry: &Registry) -> Result<Self> {
        let payload = CODEC.payload(bytes)?;
        // Bound the seat count before reading the seats.
        let ((successor, terms, count), rest): ((ChannelId, Option<SuccessorTerms>, usize), _) =
            take(payload)?;
        check_seat_count(&successor, count)?;
        let (seats, rest) = take_seq(rest, count)?;
        let roster = Self {
            successor,
            terms,
            seats,
        };
        CODEC.finish(&roster, rest, bytes)?;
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
            seat.owner.validate(registry)?;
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
        // The successor's ID follows from the roster: a direct channel's
        // from its two parties' keys, a group's from its genesis.
        let derived = match (&self.terms, direct) {
            (None, true) => {
                ChannelId::direct(&self.seats[0].identity, &self.seats[1].identity, registry)?
            }
            (Some(_), false) => {
                let genesis = self
                    .genesis()
                    .ok_or(Error::Invalid("a group successor roster needs one creator"))?;
                genesis.check(suite_id)?;
                genesis.channel_id(registry)?
            }
            _ => {
                return Err(Error::Invalid(
                    "only a group successor roster carries genesis terms",
                ));
            }
        };
        if derived != self.successor {
            return Err(Error::Invalid(
                "successor ID does not follow from the roster",
            ));
        }
        CODEC.check_size(self)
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

/// The genesis a group successor's roster determines. The creator signs as
/// its own owner, so the genesis names no delegation.
fn genesis(creator: &MigrationSeat, seats: &[MigrationSeat], terms: &SuccessorTerms) -> Genesis {
    let mut observers: Vec<Observer> = seats
        .iter()
        .filter(|seat| seat.standing == MigrationStanding::Observer)
        .map(|seat| Observer {
            identity: seat.identity.clone(),
            kem_key: seat.kem_key.clone(),
        })
        .collect();
    observers.sort_by(|a, b| a.identity.cmp(&b.identity));
    Genesis {
        suite: creator.identity.suite,
        creator: creator.identity.clone(),
        creator_kem: creator.kem_key.clone(),
        creator_chain: Vec::new(),
        name: terms.name.clone(),
        nonce: terms.nonce,
        observers,
        max_hops: terms.max_hops,
        sub_lifetime_ms: terms.sub_lifetime_ms,
        max_subs: terms.max_subs,
    }
}
