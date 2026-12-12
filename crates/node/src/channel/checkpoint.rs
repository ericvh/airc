//! Checkpoint rows: one per held entry, keyed by its ID.
//!
//! An entry is written to the store once, and again only when retention
//! prunes its content or a pruned entry is fetched again.

use std::sync::Arc;

use airc_proto::{Envelope, MsgId, Signed, decode_strict, encode};
use serde::{Deserialize, Serialize};

use super::{Channel, Entry};

#[derive(Serialize, Deserialize)]
enum EntryState<Held, Pruned> {
    Held(Held),
    Pruned(Pruned),
    TimedHeld(Held, u64),
    TimedPruned(Pruned, u64),
}

impl EntryState<Signed<Envelope>, Envelope> {
    fn into_entry(self) -> airc_proto::Result<Entry> {
        let (signed, envelope, arrived_ms) = match self {
            Self::Held(signed) => {
                let envelope = decode_strict(signed.payload())?;
                (Some(signed), envelope, None)
            }
            Self::Pruned(envelope) => (None, envelope, None),
            Self::TimedHeld(signed, arrived_ms) => {
                let envelope = decode_strict(signed.payload())?;
                (Some(signed), envelope, Some(arrived_ms))
            }
            Self::TimedPruned(envelope, arrived_ms) => (None, envelope, Some(arrived_ms)),
        };
        if !Envelope::supports_version(envelope.version) {
            return Err(airc_proto::Error::Invalid(
                "unsupported checkpoint envelope version",
            ));
        }
        Ok(Entry {
            arrival: usize::MAX,
            signed,
            envelope: Arc::new(envelope),
            arrived_ms,
        })
    }
}

/// Key of the row of entry `id`.
pub(crate) fn row_key(id: &MsgId) -> airc_proto::Result<Vec<u8>> {
    encode(id)
}

fn row_value(entry: &Entry) -> airc_proto::Result<Vec<u8>> {
    let state = match (&entry.signed, entry.arrived_ms) {
        (Some(signed), None) => EntryState::Held(signed),
        (None, None) => EntryState::Pruned(&entry.envelope),
        (Some(signed), Some(arrived_ms)) => EntryState::TimedHeld(signed, arrived_ms),
        (None, Some(arrived_ms)) => EntryState::TimedPruned(&entry.envelope, arrived_ms),
    };
    encode(&state)
}

/// Decodes a row into the entry's ID and the entry.
pub(crate) fn decode_row(key: &[u8], value: &[u8]) -> airc_proto::Result<(MsgId, Entry)> {
    let id: MsgId = decode_strict(key)?;
    let state: EntryState<Signed<Envelope>, Envelope> = decode_strict(value)?;
    Ok((id, state.into_entry()?))
}

thread_local! {
    /// Whether [`entries`] encodes and decodes as checkpoint version 3 did.
    static VERSION_3: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Runs `encoding` with replicas encoded and decoded as checkpoint version
/// 3 did: with their entries in the replica state. Used to upgrade such a
/// checkpoint, and by the test that writes one.
pub(crate) fn version_3<T>(encoding: impl FnOnce() -> T) -> T {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            VERSION_3.set(false);
        }
    }
    VERSION_3.set(true);
    let _reset = Reset;
    encoding()
}

/// The entries of a replica within its encoded state.
///
/// Since checkpoint version 4 they are rows of their own and this field
/// encodes to nothing: a unit takes no byte in the canonical encoding, so
/// the state reads as if the field were absent. Inside [`version_3`] the
/// field is the map of entries that version 3 wrote in this place.
pub(super) mod entries {
    use std::collections::BTreeMap;

    use airc_proto::{Envelope, MsgId, Signed};
    use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

    use super::{EntryState, VERSION_3};
    use crate::channel::{Entry, IdMap};

    pub(in crate::channel) fn serialize<S: Serializer>(
        entries: &IdMap<Entry>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        if !VERSION_3.get() {
            return serializer.serialize_unit();
        }
        let states: BTreeMap<_, _> = entries
            .iter()
            .map(|(id, entry)| {
                let state = match &entry.signed {
                    Some(signed) => EntryState::Held(signed),
                    None => EntryState::Pruned(&entry.envelope),
                };
                (id, state)
            })
            .collect();
        states.serialize(serializer)
    }

    pub(in crate::channel) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<IdMap<Entry>, D::Error> {
        if !VERSION_3.get() {
            <()>::deserialize(deserializer)?;
            return Ok(IdMap::default());
        }
        type HeldEntries = BTreeMap<MsgId, EntryState<Signed<Envelope>, Envelope>>;
        HeldEntries::deserialize(deserializer)?
            .into_iter()
            .map(|(id, state)| {
                state
                    .into_entry()
                    .map(|entry| (id, entry))
                    .map_err(de::Error::custom)
            })
            .collect()
    }
}

impl Channel {
    /// The checkpoint already contains the arrival order. Size the entry
    /// index once before filling it from separately stored rows.
    pub(crate) fn reserve_checkpoint_entries(&mut self) {
        self.entries
            .reserve(self.order.len().saturating_sub(self.entries.len()));
    }

    /// Checkpoint rows can arrive in any order, including inside a version 3 snapshot.
    pub(crate) fn restore_arrival_order(&mut self) {
        for (index, id) in self.order.iter().enumerate() {
            if let Some(entry) = self.entries.get_mut(id) {
                entry.arrival = index;
            }
        }
    }

    /// Rows of every held entry, or of those not yet saved.
    pub(crate) fn rows(&self, all: bool) -> airc_proto::Result<Vec<(Vec<u8>, Vec<u8>)>> {
        let row = |(id, entry): (&MsgId, &Entry)| Ok((row_key(id)?, row_value(entry)?));
        if all {
            self.entries.iter().map(row).collect()
        } else {
            self.unsaved
                .iter()
                .map(|id| row((id, &self.entries[id])))
                .collect()
        }
    }

    /// IDs of every held entry.
    pub(crate) fn entry_ids(&self) -> impl Iterator<Item = &MsgId> {
        self.entries.keys()
    }

    /// Marks every entry as saved.
    pub(crate) fn saved(&mut self) {
        self.unsaved.clear();
    }

    /// Adds an entry read from a checkpoint row. It counts as saved.
    pub(crate) fn restore_entry(&mut self, id: MsgId, entry: Entry) {
        // Nothing enforced a restored retraction since the restart: check
        // them all at the next recheck.
        if self.index_revision(&id, &entry.envelope) {
            self.revisions.mark_recheck();
        }
        self.entries.insert(id, entry);
        self.summary_changed();
    }
}
