//! Checkpoint rows: one per held entry, keyed by its ID.
//!
//! An entry is written to the store once, and again only when retention
//! prunes its content or a pruned entry is fetched again.

use std::sync::Arc;

use std::collections::BTreeMap;

use airc_crypto::PublicKey;
use airc_proto::{Envelope, MsgId, Signed, decode_strict, encode};
use serde::{Deserialize, Serialize};

use super::{Channel, Entry, Held};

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
            held: signed.map_or(Held::Unsigned, Held::Memory),
            envelope: Arc::new(envelope),
            arrived_ms,
        })
    }
}

/// Key of the row of entry `id`.
pub(crate) fn row_key(id: &MsgId) -> airc_proto::Result<Vec<u8>> {
    encode(id)
}

fn row_value(entry: &Entry, signed: Option<&Signed<Envelope>>) -> airc_proto::Result<Vec<u8>> {
    let state = match (signed, entry.arrived_ms) {
        (Some(signed), None) => EntryState::Held(signed),
        (None, None) => EntryState::Pruned(&entry.envelope),
        (Some(signed), Some(arrived_ms)) => EntryState::TimedHeld(signed, arrived_ms),
        (None, Some(arrived_ms)) => EntryState::TimedPruned(&entry.envelope, arrived_ms),
    };
    encode(&state)
}

/// The row a newly stored entry has: its key and value, as a checkpoint
/// writes them for an entry held with its signed envelope.
pub(crate) fn entry_row(
    id: &MsgId,
    signed: &Signed<Envelope>,
    arrived_ms: Option<u64>,
) -> airc_proto::Result<(Vec<u8>, Vec<u8>)> {
    let state = match arrived_ms {
        None => EntryState::<_, &Envelope>::Held(signed),
        Some(arrived_ms) => EntryState::TimedHeld(signed, arrived_ms),
    };
    Ok((row_key(id)?, encode(&state)?))
}

/// The signed envelope and arrival time a row holds, if the entry is not
/// pruned.
pub(crate) fn held_in_row(value: &[u8]) -> Option<(Signed<Envelope>, Option<u64>)> {
    match decode_strict::<EntryState<Signed<Envelope>, Envelope>>(value).ok()? {
        EntryState::Held(signed) => Some((signed, None)),
        EntryState::TimedHeld(signed, arrived_ms) => Some((signed, Some(arrived_ms))),
        EntryState::Pruned(_) | EntryState::TimedPruned(..) => None,
    }
}

/// The signed envelope a row holds, if the entry is not pruned.
pub(super) fn signed_in_row(value: &[u8]) -> Option<Signed<Envelope>> {
    match decode_strict::<EntryState<Signed<Envelope>, Envelope>>(value).ok()? {
        EntryState::Held(signed) | EntryState::TimedHeld(signed, _) => Some(signed),
        EntryState::Pruned(_) | EntryState::TimedPruned(..) => None,
    }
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

thread_local! {
    /// Where [`entries`] reads the signed envelopes of saved entries back
    /// while it encodes version 3, which holds them in the state.
    static VERSION_3_ROWS: std::cell::RefCell<Option<Arc<dyn crate::SavedRows>>> =
        const { std::cell::RefCell::new(None) };
}

/// Runs [`version_3`] encoding with `rows` to read saved entries back from.
#[cfg(any(test, feature = "test-utils"))]
pub(crate) fn version_3_reading<T>(
    rows: Option<Arc<dyn crate::SavedRows>>,
    encoding: impl FnOnce() -> T,
) -> T {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            VERSION_3_ROWS.set(None);
        }
    }
    VERSION_3_ROWS.set(rows);
    let _reset = Reset;
    version_3(encoding)
}

thread_local! {
    /// Whether [`key_index`] encodes and decodes as checkpoint versions 3
    /// to 16 did: with the index in the state.
    static INLINE_KEY_INDEXES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Runs `encoding` with the key indexes of replicas encoded and decoded
/// as checkpoint versions 3 to 16 did: in the state, each entry naming
/// its author's whole key. [`Channel::finish_restore`] builds them again
/// from the entries.
pub(crate) fn inline_key_indexes<T>(encoding: impl FnOnce() -> T) -> T {
    struct Reset(bool);
    impl Drop for Reset {
        fn drop(&mut self) {
            INLINE_KEY_INDEXES.set(self.0);
        }
    }
    let _reset = Reset(INLINE_KEY_INDEXES.replace(true));
    encoding()
}

/// An index of entries keyed by their author's key within the encoded
/// state.
///
/// Since checkpoint version 17 it encodes to nothing: it repeated a key of
/// up to 2 KB for every entry, and the entries' rows already hold what it
/// is built from (ADR 0089). Inside [`inline_key_indexes`] it is the map
/// earlier versions wrote.
pub(super) mod key_index {
    use std::collections::BTreeMap;

    use airc_proto::MsgId;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    use super::INLINE_KEY_INDEXES;

    pub(in crate::channel) fn serialize<K: Serialize, S: Serializer>(
        index: &BTreeMap<K, MsgId>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        if INLINE_KEY_INDEXES.get() {
            index.serialize(serializer)
        } else {
            serializer.serialize_unit()
        }
    }

    pub(in crate::channel) fn deserialize<'de, K, D>(
        deserializer: D,
    ) -> Result<BTreeMap<K, MsgId>, D::Error>
    where
        K: Deserialize<'de> + Ord,
        D: Deserializer<'de>,
    {
        // The map read is kept so that the strict decoding, which encodes
        // the value again to compare, sees the same bytes; restoring builds
        // the same map from the entries.
        if INLINE_KEY_INDEXES.get() {
            return <BTreeMap<K, MsgId>>::deserialize(deserializer);
        }
        <()>::deserialize(deserializer)?;
        Ok(BTreeMap::new())
    }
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

    use std::borrow::Cow;

    use super::{EntryState, VERSION_3, VERSION_3_ROWS, row_key, signed_in_row};
    use crate::channel::{Entry, Held, IdMap};

    pub(in crate::channel) fn serialize<S: Serializer>(
        entries: &IdMap<Entry>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        if !VERSION_3.get() {
            return serializer.serialize_unit();
        }
        let states = entries
            .iter()
            .map(|(id, entry)| {
                let state = match &entry.held {
                    Held::Memory(signed) => EntryState::Held(Cow::Borrowed(signed)),
                    Held::Unsigned => EntryState::Pruned(&*entry.envelope),
                    Held::Saved => {
                        let signed = VERSION_3_ROWS.with_borrow(|rows| {
                            let value = rows.as_ref()?.row(&row_key(id).ok()?)?;
                            signed_in_row(&value)
                        });
                        EntryState::Held(Cow::Owned(signed.ok_or_else(|| {
                            serde::ser::Error::custom("a saved row cannot be read")
                        })?))
                    }
                };
                Ok((id, state))
            })
            .collect::<Result<BTreeMap<_, _>, S::Error>>()?;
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

    /// Completes a replica whose entries were restored from checkpoint
    /// rows: their arrival order, then the indexes by author key.
    pub(crate) fn finish_restore(&mut self) {
        self.restore_arrival_order();
        self.rebuild_key_indexes();
    }

    /// Checkpoint rows can arrive in any order, including inside a version 3 snapshot.
    fn restore_arrival_order(&mut self) {
        for (index, id) in self.order.iter().enumerate() {
            if let Some(entry) = self.entries.get_mut(id) {
                entry.arrival = index;
            }
        }
    }

    /// Builds the indexes by author key from the restored entries, as
    /// storing them in arrival order built them, and gives each author's
    /// entries one shared copy of its key. No entry is ever removed from a
    /// replica, so the result equals the indexes the checkpoint was taken
    /// from.
    fn rebuild_key_indexes(&mut self) {
        let mut keys: BTreeMap<PublicKey, PublicKey> = BTreeMap::new();
        self.slots.clear();
        self.idem.clear();
        self.author_names.clear();
        for id in &self.order {
            let Some(entry) = self.entries.get_mut(id) else {
                continue;
            };
            let author = keys
                .entry(entry.envelope.author.clone())
                .or_insert_with_key(Clone::clone)
                .clone();
            if let Some(envelope) = Arc::get_mut(&mut entry.envelope) {
                envelope.author = author.clone();
            }
            if keys.len() > self.author_names.len() {
                self.author_names
                    .insert(airc_proto::author_name(&author), author.clone());
            }
            let seq = entry.envelope.seq;
            self.slots
                .entry((author.clone(), seq))
                .or_insert_with(|| id.clone());
            if let Some(key) = entry.envelope.idem {
                let slot = self.idem.entry((author, key)).or_insert_with(|| id.clone());
                if self
                    .entries
                    .get(slot)
                    .is_some_and(|held| held.envelope.seq > seq)
                {
                    *slot = id.clone();
                }
            }
        }
    }

    /// Rows of every held entry, or of those not yet saved.
    pub(crate) fn rows(&self, all: bool) -> airc_proto::Result<Vec<(Vec<u8>, Vec<u8>)>> {
        let row = |(id, entry): (&MsgId, &Entry)| {
            let signed = match &entry.held {
                Held::Unsigned => None,
                Held::Memory(signed) => Some(signed.clone()),
                Held::Saved => Some(
                    self.signed(id)
                        .ok_or(airc_proto::Error::Invalid("a saved row cannot be read"))?,
                ),
            };
            Ok((row_key(id)?, row_value(entry, signed.as_ref())?))
        };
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

    /// IDs of the entries in arrival order: after a restore, those the
    /// checkpoint state holds.
    pub(crate) fn ordered_ids(&self) -> &[MsgId] {
        &self.order
    }

    /// Notes that the driver wrote the row of entry `id` as it was stored:
    /// the next checkpoint does not write it again. An entry changed since,
    /// as a discarded body changes it, keeps its row due. Whether the row
    /// now holds the entry as it is.
    pub(crate) fn row_written(&mut self, id: &MsgId) -> bool {
        let written = self
            .entries
            .get(id)
            .is_some_and(|entry| matches!(entry.held, Held::Memory(_)));
        if written {
            self.unsaved.remove(id);
        }
        written
    }

    /// With rows to read it back from, lets the signed envelope of entry
    /// `id`, whose row holds it, leave memory.
    pub(crate) fn release_signed(&mut self, id: &MsgId) {
        if self.saved_rows.is_some()
            && !self.unsaved.contains(id)
            && let Some(entry) = self.entries.get_mut(id)
            && matches!(entry.held, Held::Memory(_))
        {
            entry.held = Held::Saved;
        }
    }

    /// Marks every entry as saved. With `rows` to read them back from,
    /// the signed envelopes leave memory: every entry now has its row
    /// (ADR 0089).
    pub(crate) fn saved(&mut self, rows: Option<&Arc<dyn crate::SavedRows>>) {
        self.unsaved.clear();
        if let Some(rows) = rows {
            self.read_saved_rows(rows);
            for entry in self.entries.values_mut() {
                if matches!(entry.held, Held::Memory(_)) {
                    entry.held = Held::Saved;
                }
            }
        }
    }

    /// Number of entries whose signed envelope is in memory.
    #[cfg(any(test, feature = "test-utils"))]
    pub(crate) fn signed_in_memory(&self) -> usize {
        self.entries
            .values()
            .filter(|entry| matches!(entry.held, Held::Memory(_)))
            .count()
    }

    /// Reads the signed envelopes of saved entries from `rows`.
    pub(crate) fn read_saved_rows(&mut self, rows: &Arc<dyn crate::SavedRows>) {
        self.saved_rows = Some(Arc::clone(rows));
    }

    /// Adds an entry read from a checkpoint row. It counts as saved, and
    /// leaves its signed envelope in the row when the replica reads rows.
    pub(crate) fn restore_entry(&mut self, id: MsgId, mut entry: Entry) {
        if self.saved_rows.is_some() && matches!(entry.held, Held::Memory(_)) {
            entry.held = Held::Saved;
        }
        // Nothing enforced a restored retraction since the restart: check
        // them all at the next recheck.
        if self.index_revision(&id, &entry.envelope) {
            self.revisions.mark_recheck();
        }
        self.entries.insert(id, entry);
        self.summary_changed();
    }
}
