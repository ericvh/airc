//! Checks exact source histories against admitted replica entries.

use std::collections::{BTreeMap, BTreeSet};

use airc_crypto::{KemPublicKey, PublicKey, Registry};

use airc_proto::migration::{MigrationHead, MigrationHistory, MigrationStanding};
use airc_proto::{AclOp, Body, ChannelId, Envelope, Error, MsgId, Result};

use super::{Channel, is_acl};

/// What a migration check is for. Proposing, approving, and voting hold
/// the strictest rules; applying a certified cutover accepts what changed
/// after the votes were cast, so that every replica reaches the cutover.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum MigrationStage {
    /// Proposing, approving a first policy, or voting: an owner's active
    /// keys only, and no fork at or below a head of the cut.
    Voting,
    /// Applying a certified cutover: any key an owner's verified history
    /// held, and a fork at or below a head when the held branch is the
    /// certified one.
    Applying,
}

/// A seat of the source channel at a cut, as the roster check reads it.
pub(crate) struct SourceSeat {
    /// The key accountable for the seat: its owner, or a direct party.
    pub owner: PublicKey,
    /// The member's own key.
    pub identity: PublicKey,
    /// The seat's place in the source, in the terms of a successor roster.
    pub standing: MigrationStanding,
    /// The key the source wraps channel keys to, where the replica holds it.
    pub kem_key: Option<KemPublicKey>,
}

impl Channel {
    /// The seats of a group as of the ACL operations under `frontier`, or
    /// the two parties of a direct channel. Direct channels hold no KEM key.
    pub(crate) fn migration_seats(&mut self, frontier: &[MsgId]) -> Vec<SourceSeat> {
        if let Some((a, b)) = &self.direct {
            return [a, b]
                .into_iter()
                .map(|party| SourceSeat {
                    owner: party.clone(),
                    identity: party.clone(),
                    standing: MigrationStanding::Party,
                    kem_key: None,
                })
                .collect();
        }
        let state = self.acl.state_at(frontier);
        state
            .members
            .iter()
            .map(|(identity, member)| SourceSeat {
                owner: member.owner.clone(),
                identity: identity.clone(),
                standing: if state.creator.as_ref() == Some(identity) {
                    MigrationStanding::Creator
                } else if member.permanent {
                    MigrationStanding::Observer
                } else {
                    MigrationStanding::Member {
                        role: member.role,
                        history: member.history,
                    }
                },
                kem_key: Some(member.kem_key.clone()),
            })
            .collect()
    }

    /// Keys that originally anchored this group or direct channel.
    pub(crate) fn migration_anchors(&self, registry: &Registry) -> Result<BTreeSet<&PublicKey>> {
        if let Some((a, b)) = &self.direct {
            if ChannelId::direct(a, b, registry)? != self.id {
                return Err(Error::Invalid(
                    "migration bootstrap direct keys do not match the source",
                ));
            }
            return Ok(BTreeSet::from([a, b]));
        }
        self.acl.migration_anchors().ok_or(Error::Invalid(
            "migration bootstrap needs the source genesis",
        ))
    }

    /// The cut a proposal takes of what this replica holds now: each
    /// author's longest contiguous prefix before any fork, shortened until
    /// every causal parent, ACL reference, and key epoch an included entry
    /// uses is inside the cut. Returns the heads and the ACL frontier, the
    /// maximal ACL operations inside the cut.
    pub(crate) fn current_cut(&self) -> Result<(Vec<MigrationHead>, Vec<MsgId>)> {
        let mut heads: BTreeMap<PublicKey, u64> = BTreeMap::new();
        for ((author, seq), id) in &self.slots {
            let next = heads.get(author).map_or(0, |head| head + 1);
            if *seq != next
                || !self.entries.contains_key(id)
                || self.fork(author).is_some_and(|fork| fork.seq <= *seq)
                || self.outside_boundary(author, *seq)
            {
                continue;
            }
            heads.insert(author.clone(), *seq);
        }
        // Each pass removes at least one log position, so the loop ends.
        loop {
            let mut shortened = false;
            let authors: Vec<PublicKey> = heads.keys().cloned().collect();
            for author in authors {
                let Some(&head) = heads.get(&author) else {
                    continue;
                };
                let outside = (0..=head).find(|seq| {
                    let envelope = &self.entries[&self.slots[&(author.clone(), *seq)]].envelope;
                    self.references_outside(envelope, &heads)
                });
                if let Some(seq) = outside {
                    match seq.checked_sub(1) {
                        Some(last) => heads.insert(author, last),
                        None => heads.remove(&author),
                    };
                    shortened = true;
                }
            }
            if !shortened {
                break;
            }
        }
        let mut ops = BTreeSet::new();
        let mut acl_parents = BTreeSet::new();
        let heads: Vec<MigrationHead> = heads
            .into_iter()
            .map(|(author, seq)| {
                for position in 0..=seq {
                    let id = &self.slots[&(author.clone(), position)];
                    let envelope = &self.entries[id].envelope;
                    if self.direct.is_none() && is_acl(envelope) {
                        ops.insert(id.clone());
                        acl_parents.extend(envelope.auth.iter().cloned());
                    }
                }
                let id = self.slots[&(author.clone(), seq)].clone();
                MigrationHead { author, seq, id }
            })
            .collect();
        let frontier = ops.difference(&acl_parents).cloned().collect();
        Ok((heads, frontier))
    }

    /// Whether an entry depends on one outside `heads`.
    fn references_outside(&self, envelope: &Envelope, heads: &BTreeMap<PublicKey, u64>) -> bool {
        let epoch = envelope.body.sealed().map(|body| &body.epoch);
        envelope
            .parents
            .iter()
            .chain(&envelope.auth)
            .chain(epoch)
            .any(|reference| {
                let Some(entry) = self.entries.get(reference) else {
                    return true;
                };
                let dependency = &entry.envelope;
                dependency.channel != self.id
                    || heads
                        .get(&dependency.author)
                        .is_none_or(|head| dependency.seq > *head)
                    || self.slots.get(&(dependency.author.clone(), dependency.seq))
                        != Some(reference)
            })
    }

    /// The entries of `author` this replica holds outside an applied
    /// cutover's boundary, in log order.
    pub(crate) fn outside_entries(&self, author: &PublicKey) -> Vec<MsgId> {
        self.slots
            .range((author.clone(), 0)..=(author.clone(), u64::MAX))
            .filter(|((_, seq), _)| self.outside_boundary(author, *seq))
            .map(|(_, id)| id.clone())
            .collect()
    }

    /// Checks the author prefixes, their causal and epoch dependencies, and
    /// a group cut's ACL frontier. Relies on this replica's trusted entries,
    /// including headers of entries whose ciphertext it pruned. A vote
    /// refuses an author whose log forks at or below its head; applying
    /// accepts it when the held branch is the certified one, which the walk
    /// from the head ID along `prev` checks.
    pub(crate) fn verify_migration_cut(
        &self,
        history: &MigrationHistory,
        frontier: &[MsgId],
        stage: MigrationStage,
    ) -> Result<()> {
        let heads = history.heads();
        let group = self.direct.is_none();
        let mut has_genesis = false;
        let mut ops = BTreeSet::new();
        let mut acl_parents = BTreeSet::new();
        for head in heads {
            if stage == MigrationStage::Voting
                && self
                    .fork(&head.author)
                    .is_some_and(|fork| fork.seq <= head.seq)
            {
                return Err(Error::Invalid("migration history includes a forked log"));
            }
            if self
                .direct
                .as_ref()
                .is_some_and(|(a, b)| head.author != *a && head.author != *b)
            {
                return Err(Error::Invalid(
                    "migration history names a stranger to the direct channel",
                ));
            }
            let mut expected = Some(&head.id);
            let mut position = Some(head.seq);
            for ((_, seq), id) in self
                .slots
                .range((head.author.clone(), 0)..=(head.author.clone(), head.seq))
                .rev()
            {
                if position != Some(*seq) {
                    return Err(Error::Invalid(
                        "migration history has a missing log position",
                    ));
                }
                if expected != Some(id) {
                    return Err(Error::Invalid(
                        "migration history does not match the author log",
                    ));
                }
                let entry = self
                    .entries
                    .get(id)
                    .ok_or(Error::Invalid("migration history has a missing entry"))?;
                let envelope = &entry.envelope;
                if envelope.channel != self.id
                    || envelope.author != head.author
                    || envelope.seq != *seq
                {
                    return Err(Error::Invalid(
                        "migration history entry has the wrong log position",
                    ));
                }

                self.verify_migration_references(heads, envelope)?;
                if group && is_acl(envelope) {
                    ops.insert(id);
                    acl_parents.extend(&envelope.auth);
                    has_genesis |= matches!(envelope.body, Body::Acl(AclOp::Create(..)));
                }
                position = seq.checked_sub(1);
                expected = envelope.prev.as_ref();
            }
            if position.is_some() || expected.is_some() {
                return Err(Error::Invalid("migration history has a missing log prefix"));
            }
        }
        if (group && !has_genesis) || !ops.difference(&acl_parents).copied().eq(frontier) {
            return Err(Error::Invalid(
                "migration history does not match the source ACL frontier",
            ));
        }
        Ok(())
    }

    fn verify_migration_references(
        &self,
        heads: &[MigrationHead],
        envelope: &Envelope,
    ) -> Result<()> {
        let epoch = envelope.body.sealed().map(|body| &body.epoch);
        for reference in envelope.parents.iter().chain(&envelope.auth).chain(epoch) {
            let entry = self
                .entries
                .get(reference)
                .ok_or(Error::Invalid("migration history dependency is missing"))?;
            let dependency = &entry.envelope;
            let within = heads
                .binary_search_by(|head| head.author.cmp(&dependency.author))
                .is_ok_and(|index| dependency.seq <= heads[index].seq);
            if dependency.channel != self.id
                || !within
                || self.slots.get(&(dependency.author.clone(), dependency.seq)) != Some(reference)
            {
                return Err(Error::Invalid(
                    "migration history dependency is outside the cut",
                ));
            }
        }
        Ok(())
    }
}
