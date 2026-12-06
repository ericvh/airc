//! Checkpoint rows: one per held entry, keyed by its ID.
//!
//! An entry is written to the store once, and again only when retention
//! prunes its content or a pruned entry is fetched again.

use airc_proto::{Envelope, MsgId, PROTOCOL_VERSION, Signed, decode_strict, encode};
use serde::{Deserialize, Serialize};

use super::{Channel, Entry};

#[derive(Serialize, Deserialize)]
enum EntryState<Held, Pruned> {
    Held(Held),
    Pruned(Pruned),
}

/// Key of the row of entry `id`.
pub(crate) fn row_key(id: &MsgId) -> airc_proto::Result<Vec<u8>> {
    encode(id)
}

fn row_value(entry: &Entry) -> airc_proto::Result<Vec<u8>> {
    match &entry.signed {
        Some(signed) => encode(&EntryState::<_, &Envelope>::Held(signed)),
        None => encode(&EntryState::<&Signed<Envelope>, _>::Pruned(&entry.envelope)),
    }
}

/// Decodes a row into the entry's ID and the entry.
pub(crate) fn decode_row(key: &[u8], value: &[u8]) -> airc_proto::Result<(MsgId, Entry)> {
    let id: MsgId = decode_strict(key)?;
    let state: EntryState<Signed<Envelope>, Envelope> = decode_strict(value)?;
    let (signed, envelope) = match state {
        EntryState::Held(signed) => {
            let envelope = decode_strict(signed.payload())?;
            (Some(signed), envelope)
        }
        EntryState::Pruned(envelope) => (None, envelope),
    };
    if envelope.version != PROTOCOL_VERSION {
        return Err(airc_proto::Error::Invalid(
            "unsupported checkpoint envelope version",
        ));
    }
    Ok((id, Entry { signed, envelope }))
}

impl Channel {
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
        self.entries.insert(id, entry);
    }
}
