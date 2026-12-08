//! Checks exact source histories against admitted replica entries.

use std::collections::BTreeSet;

use airc_crypto::{PublicKey, Registry};

use airc_proto::migration::{MigrationHead, MigrationHistory};
use airc_proto::{AclOp, Body, ChannelId, Envelope, Error, MsgId, Result};

use super::{Channel, is_acl};

impl Channel {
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

    /// Checks the author prefixes, their causal and epoch dependencies, and
    /// a group cut's ACL frontier. Relies on this replica's trusted entries,
    /// including headers of entries whose ciphertext it pruned.
    pub(crate) fn verify_migration_cut(
        &self,
        history: &MigrationHistory,
        frontier: &[MsgId],
    ) -> Result<()> {
        let heads = history.heads();
        let group = self.direct.is_none();
        let mut has_genesis = false;
        let mut ops = BTreeSet::new();
        let mut acl_parents = BTreeSet::new();
        for head in heads {
            if self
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
        let epoch = match &envelope.body {
            Body::Sealed(body) => Some(&body.epoch),
            _ => None,
        };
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
