//! Key update validation, local keyrings, usable epochs, key requests,
//! key entitlement, and KEM key confirmation.

use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};

use airc_crypto::{PublicKey, Registry};
use airc_proto::{
    AclOp, Body, Chain, Envelope, EpochKeys, HistoryAccess, KeyUpdate, MsgId, Sealed, Signed,
};

use super::{Channel, Locals, Reject};
use crate::acl::Member;

// A second wrap can supply content for an epoch already held in control-only form.
fn complete_epoch_key(held: &mut EpochKeys, delivered: EpochKeys) -> bool {
    if held.content.is_some() || held.control != delivered.control {
        return false;
    }
    held.content = delivered.content;
    held.content.is_some()
}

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
        if let Some((a, b)) = &self.direct {
            let got: BTreeSet<&PublicKey> = keys.recipients().filter_map(|r| r.key()).collect();
            return if !keys.is_named() && got == BTreeSet::from([a, b]) {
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
            return if keys.is_for(expected) {
                Ok(())
            } else {
                Err(Reject::Keys)
            };
        }
        let mut expected: BTreeSet<&PublicKey> = state.members.keys().collect();
        let exact = match op {
            // Checked without state: the creator and every observer.
            AclOp::Create(..)
            | AclOp::Leave
            | AclOp::Mailbox { .. }
            | AclOp::Demote { .. }
            | AclOp::ChannelPolicy { .. } => {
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
                    expected.retain(|identity| !state.members[*identity].issued_by(subject));
                }
                true
            }
            AclOp::Rekey(keys) => keys.fresh,
            AclOp::Rotate { .. } => unreachable!("rotation checked separately"),
        };
        // Recipients named by fingerprint (envelope version 22) are among
        // the identities the operation can deliver to.
        let Some(resolved) =
            keys.recipient_keys(state.members.keys().chain(expected.iter().copied()))
        else {
            return Err(Reject::Keys);
        };
        let got: BTreeSet<&PublicKey> = resolved.iter().collect();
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
            // Named recipients are members once the operation applies, or
            // were before it.
            let after = self.acl.state_at(std::slice::from_ref(id));
            let before = self.acl.state_at(&envelope.auth);
            let recipients = keys
                .recipient_keys(
                    after
                        .members
                        .keys()
                        .chain(before.members.keys())
                        .chain([&envelope.author]),
                )
                .unwrap_or_default();
            self.epochs
                .insert(id.clone(), recipients.into_iter().collect());
        }
        let slot = envelope.slot();
        let named = keys.is_named();
        let local = |wrap: &airc_proto::Wrap| {
            locals
                .iter()
                .find(|(key, _)| wrap.recipient == airc_proto::Recipient::of(key, named))
        };
        // Whether a local identity gained a key that can open a held entry.
        // The epoch this update creates seals none yet: an entry sealed
        // under it waits until the update is stored.
        let mut opens_more = false;
        for wrap in &keys.wraps {
            let Some((identity, secret)) = local(wrap) else {
                continue;
            };
            let Ok(bundle) = wrap.open(slot, secret, registry) else {
                self.failed.push((identity.clone(), id.clone()));
                continue;
            };
            let fresh = bundle.fresh.filter(|_| keys.fresh).map(|k| (id.clone(), k));
            for (epoch, delivered) in fresh.into_iter().chain(bundle.earlier) {
                if !self.epochs.contains_key(&epoch) || !self.shares_archived_key(&epoch) {
                    continue;
                }
                let ring = self.keyring.entry(identity.clone()).or_default();
                match ring.get_mut(&epoch) {
                    None => {
                        opens_more |= epoch != *id;
                        ring.insert(epoch, delivered);
                    }
                    Some(held) => opens_more |= complete_epoch_key(held, delivered),
                }
            }
        }
        if opens_more {
            self.forget_refs();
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
        self.keyring.get(me).map_or_default(|ring| {
            ring.iter()
                .map(|(id, keys)| (id.clone(), keys.clone()))
                .collect()
        })
    }

    /// The recipients of every epoch, by the operation that created it.
    pub(crate) fn epoch_recipients(&self) -> &BTreeMap<MsgId, BTreeSet<PublicKey>> {
        &self.epochs
    }

    /// Whether `keys` open a held entry sealed under `epoch` and `chain`:
    /// of those held with their ciphertext, the one with the lowest ID.
    /// None when no such entry is held, so the key cannot be checked yet.
    pub(crate) fn opens(
        &self,
        epoch: &MsgId,
        chain: Chain,
        keys: &EpochKeys,
        registry: &Registry,
    ) -> Option<bool> {
        let (id, _, _) = self
            .sealed_entries()
            .filter(|(_, _, sealed)| sealed.epoch == *epoch && sealed.chain == chain)
            .min_by_key(|(id, _, _)| *id)?;
        // The held envelope may leave its content ciphertext out.
        let envelope = self.full_envelope(id)?;
        let sealed = envelope.body.sealed()?;
        Some(sealed.open(envelope.slot(), keys, registry).is_ok())
    }

    /// The epochs and chains of the sealed entries held with their
    /// ciphertext: those a key can open here.
    pub(crate) fn sealed_epochs(&self) -> BTreeSet<(MsgId, Chain)> {
        self.sealed_entries()
            .map(|(_, _, sealed)| (sealed.epoch.clone(), sealed.chain))
            .collect()
    }

    /// The signed entries that let another replica check `keys`: every ACL
    /// operation inside any cutover boundary, which together admit the
    /// epochs, and for each epoch and chain whose key is in `keys` the
    /// smallest sealed entry held with its ciphertext. In arrival order, so
    /// that each entry's dependencies come before it.
    pub(crate) fn key_evidence(&self, keys: &[(MsgId, EpochKeys)]) -> Vec<Signed<Envelope>> {
        let mut smallest: BTreeMap<(MsgId, Chain), (usize, MsgId)> = BTreeMap::new();
        let held: BTreeMap<&MsgId, &EpochKeys> = keys.iter().map(|(id, k)| (id, k)).collect();
        for (id, entry) in &self.entries {
            let (true, Some(sealed)) = (entry.is_signed(), entry.envelope.body.sealed()) else {
                continue;
            };
            if !entry.has_body()
                || self.outside_boundary(&entry.envelope.author, entry.envelope.seq)
                || !self.archive_allows(id)
            {
                continue;
            }
            if held
                .get(&sealed.epoch)
                .is_none_or(|keys| keys.key(sealed.chain).is_none())
            {
                continue;
            }
            let Some(signed) = self.signed(id) else {
                continue;
            };
            let size = signed.payload().len();
            smallest
                .entry((sealed.epoch.clone(), sealed.chain))
                .and_modify(|held| {
                    // Of equal sizes, the lowest ID.
                    if (size, id) < (held.0, &held.1) {
                        *held = (size, id.clone());
                    }
                })
                .or_insert((size, id.clone()));
        }
        let chosen: BTreeSet<&MsgId> = smallest.values().map(|(_, id)| id).collect();
        self.order
            .iter()
            .filter_map(|id| self.entries.get(id).map(|entry| (id, entry)))
            .filter(|(id, entry)| {
                let envelope = &entry.envelope;
                !self.outside_boundary(&envelope.author, envelope.seq)
                    && (matches!(envelope.body, Body::Acl(_)) || chosen.contains(id))
            })
            .filter_map(|(id, _)| self.archive_transfer(id))
            .collect()
    }

    /// Sealed entries held with their ciphertext, which retention may have
    /// discarded.
    fn sealed_entries(&self) -> impl Iterator<Item = (&MsgId, &Envelope, &Sealed)> {
        self.entries
            .iter()
            .filter(|(id, entry)| {
                entry.holds_body()
                    && self.archive_allows(id)
                    && (!self.is_archived()
                        || !self.outside_boundary(&entry.envelope.author, entry.envelope.seq))
            })
            .filter_map(|(id, entry)| match &entry.envelope.body {
                body if let Some(sealed) = body.sealed() => Some((id, &*entry.envelope, sealed)),
                _ => None,
            })
    }

    /// Gives local identity `me` keys of an epoch delivered from elsewhere,
    /// under the rule of key updates: keys held are completed, never
    /// replaced. True when something was added.
    pub(crate) fn install_keys(&mut self, me: &PublicKey, epoch: &MsgId, keys: EpochKeys) -> bool {
        if !self.epochs.contains_key(epoch) || !self.shares_archived_key(epoch) {
            return false;
        }
        let ring = self.keyring.entry(me.clone()).or_default();
        let added = match ring.get_mut(epoch) {
            None => {
                ring.insert(epoch.clone(), keys);
                true
            }
            Some(held) => complete_epoch_key(held, keys),
        };
        if added {
            self.dirty.insert(me.clone());
            self.opened.clear();
            self.forget_refs();
            self.forget_counted();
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
        let recovery: BTreeMap<_, BTreeSet<_>> = if self.is_archived() {
            locals
                .keys()
                .filter_map(|author| {
                    let epochs: BTreeSet<_> = self
                        .archive_exclusions(author)
                        .iter()
                        .filter_map(|id| {
                            let epoch = &self.entries[id].envelope.body.sealed()?.epoch;
                            (!self.shares_archived_key(epoch)).then(|| epoch.clone())
                        })
                        .collect();
                    (!epochs.is_empty()).then_some((author.clone(), epochs))
                })
                .collect()
        } else {
            BTreeMap::new()
        };
        for (id, envelope) in deliveries {
            if let Body::Acl(op) = &envelope.body
                && let Some(keys) = op.keys()
            {
                if self.archive_allows(&id) {
                    self.absorb(&id, &envelope, keys, locals, registry);
                }
                if !recovery.is_empty() {
                    self.restore_excluded_keys(&id, &envelope, keys, locals, registry, &recovery);
                }
            }
        }
    }

    /// Restores only the out-of-bound epochs of an author's retained
    /// excluded entries, for explicit recovery by that local author.
    fn restore_excluded_keys(
        &mut self,
        id: &MsgId,
        envelope: &Envelope,
        keys: &KeyUpdate,
        locals: &Locals,
        registry: &Registry,
        recovery: &BTreeMap<PublicKey, BTreeSet<MsgId>>,
    ) {
        let named = keys.is_named();
        for wrap in &keys.wraps {
            let Some((identity, epochs)) = recovery
                .iter()
                .find(|(key, _)| wrap.recipient == airc_proto::Recipient::of(key, named))
            else {
                continue;
            };
            let Some(secret) = locals.get(identity) else {
                continue;
            };
            let Ok(bundle) = wrap.open(envelope.slot(), secret, registry) else {
                continue;
            };
            let ring = self.keyring.entry(identity.clone()).or_default();
            let fresh = bundle
                .fresh
                .filter(|_| keys.fresh)
                .map(|key| (id.clone(), key));
            for (epoch, delivered) in fresh.into_iter().chain(bundle.earlier) {
                if epochs.contains(&epoch) {
                    match ring.entry(epoch) {
                        Entry::Vacant(entry) => {
                            entry.insert(delivered);
                        }
                        Entry::Occupied(mut entry) => {
                            complete_epoch_key(entry.get_mut(), delivered);
                        }
                    }
                }
            }
        }
    }
}

impl Channel {
    /// Key requests no later delivery has answered, with their authors.
    pub fn open_requests(&self) -> Vec<(MsgId, PublicKey)> {
        self.requests
            .iter()
            .map(|(id, author)| (id.clone(), author.clone()))
            .collect()
    }

    /// Whether this identity has an open key request.
    pub fn has_open_request(&self, identity: &PublicKey) -> bool {
        self.requests.values().any(|author| author == identity)
    }

    /// Stops tracking a key request.
    pub fn close_request(&mut self, id: &MsgId) {
        self.requests.remove(id);
    }

    /// Operations whose wrap for a local identity did not open, found
    /// since the last call.
    pub fn take_failed(&mut self) -> Vec<(PublicKey, MsgId)> {
        std::mem::take(&mut self.failed)
    }

    /// The keys local identity `holder` holds that `member` is entitled
    /// to: every control key, and the content key of each epoch the member
    /// was a recipient of, or of every epoch with full history.
    pub fn entitled(&mut self, holder: &PublicKey, member: &PublicKey) -> Vec<(MsgId, EpochKeys)> {
        let current = self.acl.current();
        let member_state = current.members.get(member);
        self.held_keys(holder)
            .into_iter()
            .map(|(epoch, keys)| {
                let content = member_state.is_some_and(|record| {
                    record.history == HistoryAccess::Full
                        || self
                            .epochs
                            .get(&epoch)
                            .is_some_and(|recipients| record.reads_epoch(member, recipients))
                });
                let keys = if content { keys } else { keys.control_only() };
                (epoch, keys)
            })
            .collect()
    }

    /// The KEM key recorded for a current member of this group channel,
    /// if the member has confirmed it: it wrote the entry that admitted it,
    /// as a creator does, or a valid version 17 or later entry under that admission.
    pub fn confirmed_kem(&mut self, who: &PublicKey) -> Option<airc_crypto::KemPublicKey> {
        if self.direct.is_some() {
            return None;
        }
        let member = self.acl.current().members.get(who)?.clone();
        let confirms = |held: &Member| {
            held.admitted_by == member.admitted_by && held.kem_key == member.kem_key
        };
        if self
            .entries
            .get(&member.admitted_by)
            .is_some_and(|entry| entry.envelope.author == *who)
        {
            return Some(member.kem_key);
        }
        let own: Vec<MsgId> = self
            .slots()
            .range((who.clone(), 0)..=(who.clone(), u64::MAX))
            .rev()
            .filter(|&(_, id)| {
                self.entries[id].envelope.version >= airc_proto::KEM_CONFIRMATION_VERSION
            })
            .map(|(_, id)| id.clone())
            .collect();
        for id in own {
            if !self.is_valid(&id) {
                continue;
            }
            let auth = self.entries[&id].envelope.auth.clone();
            if self
                .acl
                .state_at(&auth)
                .members
                .get(who)
                .is_some_and(confirms)
            {
                return Some(member.kem_key);
            }
        }
        None
    }
}
