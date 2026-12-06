//! Serialize each held envelope once and decode it on restore.

use std::collections::BTreeMap;

use airc_proto::{Envelope, MsgId, PROTOCOL_VERSION, Signed, decode_strict};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

use super::Entry;

#[derive(Serialize, Deserialize)]
enum EntryState<Held, Pruned> {
    Held(Held),
    Pruned(Pruned),
}

pub(super) fn serialize<S: Serializer>(
    entries: &BTreeMap<MsgId, Entry>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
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

pub(super) fn deserialize<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<MsgId, Entry>, D::Error> {
    type HeldEntries = BTreeMap<MsgId, EntryState<Signed<Envelope>, Envelope>>;
    HeldEntries::deserialize(deserializer)?
        .into_iter()
        .map(|(id, state)| {
            let (signed, envelope) = match state {
                EntryState::Held(signed) => {
                    let envelope = decode_strict(signed.payload()).map_err(de::Error::custom)?;
                    (Some(signed), envelope)
                }
                EntryState::Pruned(envelope) => (None, envelope),
            };
            if envelope.version != PROTOCOL_VERSION {
                return Err(de::Error::custom("unsupported checkpoint envelope version"));
            }
            Ok((id, Entry { signed, envelope }))
        })
        .collect()
}
