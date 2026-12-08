//! Key update validation, local keyrings, and usable epochs.

use std::collections::{BTreeMap, BTreeSet};

use airc_crypto::{PublicKey, Registry};
use airc_proto::{AclOp, Body, Chain, Envelope, EpochKeys, KeyUpdate, MsgId, Slot};

use super::{Channel, Locals, Reject};

impl Channel {
    /// Only the presence of a wrap can be checked here. Whether it decrypts
    /// is known to its recipient alone.
    pub(super) fn check_keys(
        &mut self,
        envelope: &Envelope,
        op: &AclOp,
        replacement: Option<&PublicKey>,
    ) -> Result<(), Reject> {
        let Some(keys) = op.keys() else {
            return Ok(());
        };
        let got: BTreeSet<&PublicKey> = keys.recipients().collect();
        if let Some((a, b)) = &self.direct {
            return if got == BTreeSet::from([a, b]) {
                Ok(())
            } else {
                Err(Reject::Keys)
            };
        }
        let state = self.acl.state_at(&envelope.auth);
        if let Some(replacement) = replacement {
            if state.members.contains_key(replacement) {
                return Err(Reject::Keys);
            }
            if !keys.fresh {
                return Ok(());
            }
            let mut expected: BTreeSet<_> = state
                .members
                .keys()
                .filter(|identity| *identity != &envelope.author)
                .collect();
            expected.insert(replacement);
            return if keys.recipients().eq(expected) {
                Ok(())
            } else {
                Err(Reject::Keys)
            };
        }
        let mut expected: BTreeSet<&PublicKey> = state.members.keys().collect();
        let exact = match op {
            // Checked without state: the creator and every observer.
            AclOp::Create(..) | AclOp::Leave | AclOp::Mailbox { .. } | AclOp::Demote { .. } => {
                return Ok(());
            }
            AclOp::Grant(grant) if expected.contains(&grant.subject) => {
                // An existing member receives earlier keys only.
                expected = BTreeSet::from([&grant.subject]);
                false
            }
            AclOp::Grant(grant) => {
                expected.insert(&grant.subject);
                true
            }
            AclOp::Revoke { subject, .. } => {
                if !state.members.get(subject).is_some_and(|m| m.permanent) {
                    expected.remove(subject);
                    // Its sub-identities are removed with it.
                    expected.retain(|identity| {
                        state.members[*identity].issuer.as_ref() != Some(subject)
                    });
                }
                true
            }
            AclOp::Rekey(keys) => keys.fresh,
            AclOp::Rotate { .. } => unreachable!("rotation checked separately"),
        };
        let ok = if exact {
            keys.fresh && got == expected
        } else {
            !keys.fresh && got.is_subset(&expected)
        };
        if ok { Ok(()) } else { Err(Reject::Keys) }
    }

    /// Records the epoch a key update creates and unwraps what it delivers
    /// to local identities.
    pub(super) fn absorb(
        &mut self,
        id: &MsgId,
        envelope: &Envelope,
        keys: &KeyUpdate,
        locals: &Locals,
        registry: &Registry,
    ) {
        if keys.fresh {
            self.epochs
                .insert(id.clone(), keys.recipients().cloned().collect());
        }
        let slot = Slot {
            channel: &self.id,
            author: &envelope.author,
            seq: envelope.seq,
        };
        for wrap in &keys.wraps {
            let Some(secret) = locals.get(&wrap.recipient) else {
                continue;
            };
            let Ok(bundle) = wrap.open(slot, secret, registry) else {
                self.failed.push((wrap.recipient.clone(), id.clone()));
                continue;
            };
            let ring = self.keyring.entry(wrap.recipient.clone()).or_default();
            let fresh = bundle.fresh.filter(|_| keys.fresh).map(|k| (id.clone(), k));
            for (epoch, delivered) in fresh.into_iter().chain(bundle.earlier) {
                if !self.epochs.contains_key(&epoch) {
                    continue;
                }
                match ring.get_mut(&epoch) {
                    None => {
                        ring.insert(epoch, delivered);
                    }
                    // Keys already held are never replaced, only completed.
                    Some(held) => {
                        if held.content.is_none() && held.control == delivered.control {
                            held.content = delivered.content;
                        }
                    }
                }
            }
        }
    }

    /// Epochs a member may seal under: wrapped to exactly the current
    /// members, and created after every change of membership.
    ///
    /// The second condition matters because earlier keys are handed to new
    /// members with full history. An epoch older than some admission or
    /// removal may be held by an identity that has since been removed, even
    /// where its recipients equal today's members.
    fn usable_epochs(&mut self) -> Vec<MsgId> {
        match &self.direct {
            Some((a, b)) => {
                let pair = BTreeSet::from([a.clone(), b.clone()]);
                self.epochs
                    .iter()
                    .filter(|(_, recipients)| **recipients == pair)
                    .map(|(id, _)| id.clone())
                    .collect()
            }
            None => {
                let current = self.acl.current();
                self.epochs
                    .iter()
                    .filter(|(id, recipients)| {
                        current.valid.contains(*id)
                            && recipients.iter().eq(current.members.keys())
                            && current
                                .changes
                                .iter()
                                .all(|change| self.acl.covers(std::slice::from_ref(*id), change))
                    })
                    .map(|(id, _)| id.clone())
                    .collect()
            }
        }
    }

    /// Whether some epoch matches the current membership.
    pub fn has_usable_epoch(&mut self) -> bool {
        !self.usable_epochs().is_empty()
    }

    /// A usable epoch whose `chain` key local identity `me` holds.
    pub fn epoch_for(&mut self, me: &PublicKey, chain: Chain) -> Option<(MsgId, EpochKeys)> {
        let ring = self.keyring.get(me)?.clone();
        self.usable_epochs().into_iter().rev().find_map(|id| {
            let keys = ring.get(&id)?;
            keys.key(chain)?;
            Some((id, keys.clone()))
        })
    }

    /// Every epoch key local identity `me` holds.
    pub fn held_keys(&self, me: &PublicKey) -> Vec<(MsgId, EpochKeys)> {
        self.keyring
            .get(me)
            .map(|ring| {
                ring.iter()
                    .map(|(id, keys)| (id.clone(), keys.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The recipients of every epoch, by the operation that created it.
    pub(crate) fn epoch_recipients(&self) -> &BTreeMap<MsgId, BTreeSet<PublicKey>> {
        &self.epochs
    }

    /// Whether `keys` open a held entry sealed under `epoch` and `chain`.
    /// None when no such entry is held, so the key cannot be checked yet.
    pub(crate) fn opens(
        &self,
        epoch: &MsgId,
        chain: Chain,
        keys: &EpochKeys,
        registry: &Registry,
    ) -> Option<bool> {
        let (envelope, sealed) =
            self.entries
                .values()
                .find_map(|entry| match &entry.envelope.body {
                    Body::Sealed(sealed) if sealed.epoch == *epoch && sealed.chain == chain => {
                        Some((&entry.envelope, sealed))
                    }
                    _ => None,
                })?;
        let slot = Slot {
            channel: &self.id,
            author: &envelope.author,
            seq: envelope.seq,
        };
        Some(sealed.open(slot, keys, registry).is_ok())
    }

    /// Gives local identity `me` keys of an epoch delivered from elsewhere,
    /// under the rule of key updates: keys held are completed, never
    /// replaced. True when something was added.
    pub(crate) fn install_keys(&mut self, me: &PublicKey, epoch: &MsgId, keys: EpochKeys) -> bool {
        if !self.epochs.contains_key(epoch) {
            return false;
        }
        let ring = self.keyring.entry(me.clone()).or_default();
        let added = match ring.get_mut(epoch) {
            None => {
                ring.insert(epoch.clone(), keys);
                true
            }
            Some(held) if held.content.is_none() && held.control == keys.control => {
                held.content = keys.content;
                held.content.is_some()
            }
            Some(_) => false,
        };
        if added {
            self.dirty.insert(me.clone());
            self.opened.clear();
        }
        added
    }

    /// Unwraps keys addressed to local identities using the ACL records in a checkpoint.
    pub fn restore_keys(&mut self, locals: &Locals, registry: &Registry) {
        let deliveries: Vec<_> = self
            .order
            .iter()
            .filter_map(|id| {
                let entry = self.entries.get(id)?;
                match &entry.envelope.body {
                    Body::Acl(op) if op.keys().is_some() => {
                        Some((id.clone(), entry.envelope.clone()))
                    }
                    _ => None,
                }
            })
            .collect();
        for (id, envelope) in deliveries {
            if let Body::Acl(op) = &envelope.body
                && let Some(keys) = op.keys()
            {
                self.absorb(&id, &envelope, keys, locals, registry);
            }
        }
    }
}
