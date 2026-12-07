//! Pinned owner histories and the durable evidence used to resolve them.

use std::collections::{BTreeMap, BTreeSet};

use airc_crypto::{PublicKey, Registry};
use airc_proto::owner::{OwnerId, OwnerRecord, OwnerRecordId, VerifiedOwnerHistory};

use super::{Node, Stored};
use crate::owner::{OwnerResolution, resolve_histories};

type EncodedPath = Vec<Vec<u8>>;
pub(super) type SavedContacts = BTreeMap<OwnerId, Vec<EncodedPath>>;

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
        let decoded = records
            .iter()
            .map(|bytes| OwnerRecord::from_bytes(bytes))
            .collect::<airc_proto::Result<Vec<_>>>()?;
        let history = VerifiedOwnerHistory::verify(owner, &decoded, registry)?;
        Ok(self.accept(history, records))
    }

    pub(super) fn snapshot(&self) -> BTreeMap<&OwnerId, Vec<&EncodedPath>> {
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

    fn refresh_unavailable(&mut self) {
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
}

impl Node {
    /// Pins an independently authenticated enrollment and verifies the supplied
    /// history. The caller supplies the pin obtained over its trusted route.
    /// Replaying an already known path does not append another journal record.
    pub fn pin_owner(&mut self, pin: OwnerId, records: &[OwnerRecord]) -> crate::Result<bool> {
        let history = VerifiedOwnerHistory::verify(&pin, records, &self.registry)?;
        let records = records
            .iter()
            .map(OwnerRecord::to_bytes)
            .collect::<airc_proto::Result<Vec<_>>>()?;
        if self.contacts.accept(history, records.clone()) {
            self.stored.push(Stored::OwnerHistory {
                owner: pin,
                records,
            });
            self.refresh_contact_bindings();
            Ok(true)
        } else {
            Ok(false)
        }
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
            .retain(|datagram| !invalidated.contains(&datagram.to));
    }
}
