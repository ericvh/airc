//! Pinned owner histories and the durable evidence used to resolve them.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Bound::{Excluded, Unbounded};

use airc_crypto::{PublicKey, Registry};
use airc_proto::owner::{OwnerExchange, OwnerId, OwnerRecord, OwnerRecordId, VerifiedOwnerHistory};
use airc_proto::{ChannelId, Delegation, Principal, Signed, limits, verify_chain_with};

use super::{Node, Stored};
use crate::owner::{OwnerConflict, OwnerResolution, resolve_histories};

type EncodedPath = Vec<Vec<u8>>;
pub(super) type SavedContacts = BTreeMap<OwnerId, Vec<EncodedPath>>;
/// The pinned owner histories as [`Contacts::snapshot`] lends them.
pub(super) type SavedContactsRef<'a> = BTreeMap<&'a OwnerId, Vec<&'a EncodedPath>>;

struct ContactPath {
    history: VerifiedOwnerHistory,
    records: EncodedPath,
}

type ContactPaths = BTreeMap<OwnerRecordId, ContactPath>;

#[derive(Default)]
pub(super) struct Contacts {
    paths: BTreeMap<OwnerId, ContactPaths>,
    unavailable: BTreeSet<PublicKey>,
}

fn contact_resolution(paths: &ContactPaths) -> OwnerResolution<'_> {
    resolve_histories(paths.values().map(|path| &path.history))
}

fn has_signing_key(paths: &ContactPaths, key: &PublicKey) -> bool {
    paths
        .values()
        .any(|path| path.history.signing_keys().any(|known| known == key))
}

fn path_prefix<'a>(paths: &'a ContactPaths, tip: &OwnerRecordId) -> Option<&'a [Vec<u8>]> {
    paths
        .get(tip)
        .map(|path| path.records.as_slice())
        .or_else(|| {
            paths.values().find_map(|path| {
                path.history
                    .records()
                    .iter()
                    .position(|id| id == tip)
                    .map(|end| &path.records[..=end])
            })
        })
}

impl Contacts {
    fn accept(&mut self, history: VerifiedOwnerHistory, records: EncodedPath) -> bool {
        let paths = self.paths.entry(history.owner().clone()).or_default();
        let candidate = history.records();
        if paths
            .values()
            .any(|path| path.history.records().starts_with(candidate))
        {
            return false;
        }
        // A verified extension carries every endorsement decision in its
        // prefix. Competing tips remain evidence even after a newer recovery.
        paths.retain(|_, path| !candidate.starts_with(path.history.records()));
        let head = candidate
            .last()
            .expect("verified history has an enrollment")
            .clone();
        paths.insert(head, ContactPath { history, records });
        true
    }

    pub(super) fn replay(
        &mut self,
        owner: &OwnerId,
        records: EncodedPath,
        registry: &Registry,
    ) -> crate::Result<bool> {
        let history = verify_path(owner, &records, registry)?;
        Ok(self.accept(history, records))
    }

    pub(super) fn snapshot(&self) -> SavedContactsRef<'_> {
        self.paths
            .iter()
            .map(|(owner, paths)| (owner, paths.values().map(|path| &path.records).collect()))
            .collect()
    }

    pub(super) fn restore(saved: SavedContacts, registry: &Registry) -> crate::Result<Self> {
        let mut contacts = Self::default();
        for (owner, paths) in saved {
            if paths.is_empty() {
                return Err(airc_proto::Error::Invalid("pinned owner has no history").into());
            }
            for path in paths {
                contacts.replay(&owner, path, registry)?;
            }
        }
        Ok(contacts)
    }

    pub(super) fn accepts_signing_key(&self, key: &PublicKey) -> bool {
        !self.unavailable.contains(key)
    }

    /// Trusted active history that carries the original anchor. An alias
    /// from a losing or disputed path has no signing authority.
    pub(super) fn history_for_anchor(
        &self,
        anchor: &PublicKey,
        conflict: &'static str,
    ) -> crate::Result<Option<&VerifiedOwnerHistory>> {
        let mut owners = self
            .paths
            .values()
            .filter(|paths| has_signing_key(paths, anchor));
        let history = if let Some(paths) = owners.next() {
            if owners.next().is_some() {
                return Err(airc_proto::Error::Invalid(conflict).into());
            }
            let OwnerResolution::Active(history) = contact_resolution(paths) else {
                return Err(crate::Error::UnavailableSigner);
            };
            if !history.signing_keys().any(|key| key == anchor) {
                return Err(crate::Error::UnavailableSigner);
            }
            Some(history)
        } else {
            None
        };
        let signer = history.map_or(anchor, |history| &history.keys().signing);
        if !self.accepts_signing_key(signer) {
            return Err(crate::Error::UnavailableSigner);
        }
        Ok(history)
    }

    fn lifecycle_pins<'a>(
        &'a self,
        scoped: Option<&'a Self>,
    ) -> impl Iterator<Item = (&'a OwnerId, &'a ContactPaths)> + Clone {
        self.paths
            .iter()
            .chain(scoped.into_iter().flat_map(|scope| &scope.paths))
    }

    fn carries_lifecycle_pin<'a>(
        &'a self,
        scoped: Option<&'a Self>,
        anchor: &PublicKey,
        supplied: Option<&'a OwnerId>,
    ) -> crate::Result<Option<&'a OwnerId>> {
        let mut pin = supplied;
        for (known, paths) in self.lifecycle_pins(scoped) {
            if !has_signing_key(paths, anchor) {
                continue;
            }
            if pin.is_some_and(|expected| expected != known) {
                return Err(airc_proto::Error::Invalid(
                    "lifecycle anchor has conflicting owner pins",
                )
                .into());
            }
            pin = Some(known);
        }
        Ok(pin)
    }

    fn lifecycle_paths<'a>(
        &'a self,
        scoped: Option<&'a Self>,
        pin: &'a OwnerId,
    ) -> impl Iterator<Item = &'a VerifiedOwnerHistory> + Clone {
        self.lifecycle_pins(scoped)
            .filter(move |(known, _)| *known == pin)
            .flat_map(|(_, paths)| paths.values().map(|path| &path.history))
    }

    /// Resolve the carried history with the local pin, scoped evidence,
    /// and all their known branches.
    pub(super) fn lifecycle_owner_history<'a>(
        &'a self,
        scoped: Option<&'a Self>,
        anchor: &PublicKey,
        supplied: Option<&'a VerifiedOwnerHistory>,
    ) -> crate::Result<Option<&'a VerifiedOwnerHistory>> {
        let Some(pin) =
            self.carries_lifecycle_pin(scoped, anchor, supplied.map(VerifiedOwnerHistory::owner))?
        else {
            if !self.accepts_signing_key(anchor) {
                return Err(crate::Error::UnavailableSigner);
            }
            return Ok(None);
        };
        let candidates = self.lifecycle_paths(scoped, pin).chain(supplied);
        match resolve_histories(candidates) {
            OwnerResolution::Active(latest)
                if latest.signing_keys().any(|key| key == anchor)
                    && supplied.is_none_or(|sent| latest.records() == sent.records()) =>
            {
                Ok(Some(latest))
            }
            _ => Err(crate::Error::UnavailableSigner),
        }
    }

    /// An additional path worth recording even when its proof was refused.
    /// Two incompatible tips in one authority epoch establish the dispute.
    pub(super) fn new_lifecycle_conflict(
        &self,
        scoped: Option<&Self>,
        anchor: &PublicKey,
        candidate: &VerifiedOwnerHistory,
    ) -> bool {
        let pin = candidate.owner();
        if self
            .carries_lifecycle_pin(scoped, anchor, Some(pin))
            .is_err()
        {
            return false;
        }
        let known = self.lifecycle_paths(scoped, pin);
        let resolution = resolve_histories(known.clone());
        if known
            .clone()
            .any(|path| path.records().starts_with(candidate.records()))
        {
            return false;
        }
        match resolve_histories(known.chain(std::iter::once(candidate))) {
            OwnerResolution::Disputed(OwnerConflict::Recovery) => {
                resolution != OwnerResolution::Disputed(OwnerConflict::Recovery)
            }
            OwnerResolution::Disputed(OwnerConflict::Rotation) => {
                !matches!(resolution, OwnerResolution::Disputed(_))
            }
            _ => false,
        }
    }

    pub(super) fn knows_lifecycle_path(&self, candidate: &VerifiedOwnerHistory) -> bool {
        self.holds_tip(
            candidate.owner(),
            candidate.records().last().expect("verified enrollment"),
        )
    }

    pub(super) fn remember_lifecycle_path(
        &mut self,
        path: VerifiedOwnerHistory,
        records: Vec<Vec<u8>>,
    ) {
        if self.accept(path, records) {
            self.refresh_unavailable();
        }
    }

    pub(super) fn accepts_lifecycle_signer(
        &self,
        signer: &PublicKey,
        selected: Option<&VerifiedOwnerHistory>,
    ) -> bool {
        let Some(selected) =
            selected.filter(|history| history.signing_keys().any(|key| key == signer))
        else {
            return self.accepts_signing_key(signer);
        };
        &selected.keys().signing == signer
            && (self.accepts_signing_key(signer)
                || self.paths.iter().all(|(owner, paths)| {
                    owner == selected.owner()
                        || !has_signing_key(paths, signer)
                        || matches!(contact_resolution(paths), OwnerResolution::Active(history) if &history.keys().signing == signer)
                }))
    }

    /// Maps an original channel anchor to one trusted active owner history.
    pub(super) fn migration_owner<'a>(
        &'a self,
        anchor: &'a PublicKey,
    ) -> crate::Result<(airc_proto::migration::MigrationOwner, &'a PublicKey)> {
        use airc_proto::migration::MigrationOwner;

        Ok(
            match self.history_for_anchor(anchor, "migration anchor has conflicting owner pins")? {
                Some(history) => (
                    MigrationOwner::Enrolled(history.owner().clone()),
                    &history.keys().signing,
                ),
                None => (MigrationOwner::Legacy(anchor.clone()), anchor),
            },
        )
    }

    pub(super) fn refresh_unavailable(&mut self) {
        self.unavailable.clear();
        for paths in self.paths.values() {
            let active = match contact_resolution(paths) {
                OwnerResolution::Active(history) => Some(&history.keys().signing),
                OwnerResolution::Disputed(_) | OwnerResolution::Unknown => None,
            };
            self.unavailable.extend(
                paths
                    .values()
                    .flat_map(|path| path.history.signing_keys())
                    .filter(|key| Some(*key) != active)
                    .cloned(),
            );
        }
    }

    pub(super) fn holds_tip(&self, owner: &OwnerId, tip: &OwnerRecordId) -> bool {
        self.known_prefix(owner, tip).is_some()
    }

    pub(super) fn known_prefix(&self, owner: &OwnerId, tip: &OwnerRecordId) -> Option<&[Vec<u8>]> {
        path_prefix(self.paths.get(owner)?, tip)
    }

    pub(super) fn preferred_prefixes(&self, owner: &OwnerId) -> Vec<OwnerRecordId> {
        let Some(paths) = self.paths.get(owner) else {
            return Vec::new();
        };
        let OwnerResolution::Active(path) = contact_resolution(paths) else {
            return vec![owner.0.clone()];
        };
        let records = path.records();
        let mut prefixes = Vec::new();
        let mut index = records.len() - 1;
        let mut step = 1usize;
        while index != 0 && prefixes.len() + 1 < limits::MAX_OWNER_PREFIXES {
            prefixes.push(records[index].clone());
            index = index.saturating_sub(step);
            step = step.saturating_mul(2);
        }
        prefixes.push(owner.0.clone());
        prefixes
    }

    fn accepts_network_path(&self, history: &VerifiedOwnerHistory) -> bool {
        let Some(paths) = self.paths.get(history.owner()) else {
            return false;
        };
        if contact_resolution(paths) == OwnerResolution::Disputed(OwnerConflict::Recovery) {
            return false;
        }
        let authority = history.authority();
        let mut competing = 0;
        let mut extends = false;
        for path in paths.values() {
            let known = path.history.authority();
            if known == authority {
                extends |= history.records().starts_with(path.history.records());
                competing += 1;
            }
        }
        // Two tips witness ordinary equivocation. More tips under the same
        // authority cannot change that result or supersede independent recovery.
        extends || competing < 2
    }
}

impl Node {
    /// Verifies current delegation authority, including retirement and
    /// disputes in the node's pinned histories.
    pub fn verify_current_delegation(
        &self,
        chain: &[Signed<Delegation>],
        subject: &PublicKey,
        channel: Option<&ChannelId>,
        now_ms: u64,
    ) -> crate::Result<Principal> {
        let mut unavailable = false;
        let principal =
            verify_chain_with(chain, subject, channel, now_ms, &self.registry, |key| {
                unavailable |= !self.contacts.accepts_signing_key(key);
                Ok(())
            })?;
        if unavailable {
            return Err(crate::Error::UnavailableSigner);
        }
        Ok(principal)
    }

    pub(super) fn verify_membership_delegation(
        &self,
        chain: &[Signed<Delegation>],
        subject: &PublicKey,
        channel: &ChannelId,
        now_ms: u64,
    ) -> crate::Result<()> {
        self.verify_current_delegation(chain, subject, Some(channel), now_ms)
            .map(drop)
            .map_err(|error| match error {
                crate::Error::UnavailableSigner => error,
                _ => crate::Reject::Chain.into(),
            })
    }

    pub(super) fn require_current_signer(&self, key: &PublicKey) -> crate::Result<()> {
        if !self.contacts.accepts_signing_key(key) {
            return Err(crate::Error::UnavailableSigner);
        }
        Ok(())
    }

    pub(super) fn require_current_direct_parties(
        &self,
        me: &PublicKey,
        peer: &PublicKey,
    ) -> crate::Result<()> {
        self.require_current_signer(me)?;
        self.require_current_signer(peer)
    }

    /// Checks whether a local identity's current chain can be used to ask
    /// for new membership. Previously accepted memberships are independent.
    pub fn check_join_authority(
        &self,
        me: &PublicKey,
        channel: &ChannelId,
        now_ms: u64,
    ) -> crate::Result<()> {
        let local = self.locals.get(me).ok_or(crate::Error::UnknownIdentity)?;
        self.require_lifecycle_writable(channel)?;
        self.verify_current_delegation(&local.chain, me, Some(channel), now_ms)?;
        Ok(())
    }

    /// Pins an independently authenticated enrollment and verifies the supplied
    /// history. The caller supplies the pin obtained over its trusted route.
    /// Replaying an already known path does not append another journal record.
    pub fn pin_owner(&mut self, pin: OwnerId, records: &[OwnerRecord]) -> crate::Result<bool> {
        let history = VerifiedOwnerHistory::verify(&pin, records, &self.registry)?;
        let records = records
            .iter()
            .map(OwnerRecord::to_bytes)
            .collect::<airc_proto::Result<Vec<_>>>()?;
        Ok(self.accept_owner_history(history, records))
    }

    fn accept_owner_history(
        &mut self,
        history: VerifiedOwnerHistory,
        records: EncodedPath,
    ) -> bool {
        let owner = history.owner().clone();
        if self.contacts.accept(history, records.clone()) {
            self.stored.push(Stored::OwnerHistory { owner, records });
            self.refresh_contact_bindings();
            true
        } else {
            false
        }
    }

    pub(super) fn learn_owner_path(
        &mut self,
        owner: &OwnerId,
        tip: &OwnerRecordId,
        records: EncodedPath,
    ) -> crate::Result<bool> {
        if !self.contacts.paths.contains_key(owner) {
            return Ok(false);
        }
        let history = verify_path(owner, &records, &self.registry)?;
        if history.records().last() != Some(tip) {
            return Err(airc_proto::Error::Invalid("owner transfer tip mismatch").into());
        }
        if !self.contacts.accepts_network_path(&history) {
            return Ok(false);
        }
        Ok(self.accept_owner_history(history, records))
    }

    fn local_owner_paths(&self, owner: &OwnerId) -> Option<&ContactPaths> {
        self.contacts.paths.get(owner).filter(|paths| {
            paths.values().any(|path| {
                path.history
                    .signing_keys()
                    .any(|key| self.locals.contains_key(key))
            })
        })
    }

    pub(super) fn holds_owner_signer(&self, owner: &OwnerId) -> bool {
        self.local_owner_paths(owner).is_some()
    }

    pub(super) fn local_owner_listing(
        &self,
        owner: OwnerId,
        after: Option<OwnerRecordId>,
        have: Vec<OwnerRecordId>,
    ) -> Option<OwnerExchange> {
        let paths = self.local_owner_paths(&owner)?;
        let start = after.as_ref().map_or(Unbounded, Excluded);
        let next = paths.range((start, Unbounded)).next();
        let tip = next.map(|(tip, _)| tip.clone());
        let shared = next.and_then(|(_, path)| {
            have.into_iter()
                .find(|id| path.history.records().contains(id))
        });
        Some(OwnerExchange::Tip {
            owner,
            after,
            tip,
            shared,
        })
    }

    pub(super) fn local_owner_records(
        &self,
        owner: &OwnerId,
        tip: &OwnerRecordId,
    ) -> Option<Option<&[Vec<u8>]>> {
        let paths = self.local_owner_paths(owner)?;
        Some(path_prefix(paths, tip))
    }

    /// Learns a verified path for a contact with an existing trusted pin.
    pub fn learn_owner_history(
        &mut self,
        pin: &OwnerId,
        records: &[OwnerRecord],
    ) -> crate::Result<bool> {
        if !self.contacts.paths.contains_key(pin) {
            return Err(airc_proto::Error::Invalid("owner enrollment is not pinned").into());
        }
        self.pin_owner(pin.clone(), records)
    }

    /// The owners this node pins.
    pub fn pinned_owners(&self) -> impl Iterator<Item = &OwnerId> {
        self.contacts.paths.keys()
    }

    /// The verified paths retained for `owner`, each with its encoded
    /// records, enrollment first.
    pub fn owner_paths(&self, owner: &OwnerId) -> Vec<(&VerifiedOwnerHistory, &[Vec<u8>])> {
        self.contacts
            .paths
            .get(owner)
            .into_iter()
            .flat_map(|paths| paths.values())
            .map(|path| (&path.history, path.records.as_slice()))
            .collect()
    }

    /// Resolves this contact against its retained, verified evidence.
    pub fn owner_contact(&self, owner: &OwnerId) -> OwnerResolution<'_> {
        let Some(paths) = self.contacts.paths.get(owner) else {
            return OwnerResolution::Unknown;
        };
        contact_resolution(paths)
    }

    pub(super) fn restore_owner_history(
        &mut self,
        owner: &OwnerId,
        records: EncodedPath,
    ) -> crate::Result<()> {
        if self.contacts.replay(owner, records, &self.registry)? {
            self.refresh_contact_bindings();
        }
        Ok(())
    }

    pub(super) fn refresh_contact_bindings(&mut self) {
        self.contacts.refresh_unavailable();
        let mut invalidated = BTreeSet::new();
        for (peer, bindings) in &mut self.peers {
            let before = bindings.len();
            bindings.retain(|key, _| self.contacts.accepts_signing_key(key));
            if bindings.len() != before {
                invalidated.insert(peer);
            }
        }
        // The queued output was selected under the previous bindings. A
        // subsequent sync can send it under the peer's current authority.
        self.outbox
            .retain(|outbound| !invalidated.contains(&outbound.datagram.to));
    }
}

fn verify_path(
    owner: &OwnerId,
    records: &[Vec<u8>],
    registry: &Registry,
) -> crate::Result<VerifiedOwnerHistory> {
    let decoded = records
        .iter()
        .map(|bytes| OwnerRecord::from_bytes(bytes))
        .collect::<airc_proto::Result<Vec<_>>>()?;
    Ok(VerifiedOwnerHistory::verify(owner, &decoded, registry)?)
}
