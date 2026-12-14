//! Checkpoint rows: one per held entry, keyed by its ID.
//!
//! An entry is written to the store once, and again only when retention
//! prunes its content or a pruned entry is fetched again.

use std::sync::Arc;

use std::collections::BTreeMap;

use airc_crypto::{KeyFingerprint, PublicKey, Signature};
use airc_proto::{ChannelId, Envelope, MsgId, Signed, decode_strict, encode};
use serde::{Deserialize, Serialize};

use super::{Channel, Entry, Held};

/// The start of the key of an author row: no entry ID encodes to it, as a
/// suite ID is never zero.
const AUTHOR_ROW: [u8; 2] = [0, b'a'];
/// The start of the key of a run row, which holds a run's signature.
const RUN_ROW: [u8; 2] = [0, b'r'];

#[derive(Serialize, Deserialize)]
enum EntryState<Held, Pruned> {
    Held(Held),
    Pruned(Pruned),
    TimedHeld(Held, u64),
    TimedPruned(Pruned, u64),
    /// Journal version 38: a held entry whose row leaves out its author's
    /// key, which the channel's author row holds once (ADR 0089).
    Keyless(KeylessHeld),
    /// Checkpoint version 19: the entry's index in its replica's arrival
    /// order, around its state. The replica's state then keeps only the
    /// number of entries it orders (ADR 0089).
    Placed(u32, Box<EntryState<Held, Pruned>>),
    /// Journal version 40: a held entry of a signed run, whose row leaves
    /// out its author's key and its run's signature, which rows of the
    /// channel hold once (ADR 0090).
    RunKeyless(RunHeld),
}

/// A held entry of a signed run without its author's key and its run's
/// signature, and its arrival time.
#[derive(Serialize, Deserialize)]
struct RunHeld {
    /// The author's name, as [`airc_proto::author_name`] gives it.
    author: KeyFingerprint,
    /// The signed payload without the author's key.
    #[serde(with = "airc_crypto::bytes")]
    payload: Vec<u8>,
    first: u64,
    count: u32,
    path: Vec<airc_crypto::Digest>,
    /// The name of the run's signature: see [`run_name`].
    run: KeyFingerprint,
    arrived_ms: Option<u64>,
}

/// The name of a run's signature, which keys the row that holds it.
fn run_name(signature: &Signature) -> KeyFingerprint {
    run_name_of(signature.suite, &signature.bytes)
}

/// [`run_name`] of a signature of `suite` with `bytes`.
fn run_name_of(suite: airc_crypto::SuiteId, bytes: &[u8]) -> KeyFingerprint {
    KeyFingerprint::of("airc/run-signature/v1", &[&suite.0.to_be_bytes(), bytes])
}

/// The key of the row that holds the signature `run` names, of `channel`.
pub(crate) fn run_row_key(
    channel: &ChannelId,
    run: &KeyFingerprint,
) -> airc_proto::Result<Vec<u8>> {
    Ok([&RUN_ROW[..], &encode(&(channel, run))?].concat())
}

/// The channel and run a run row's key names, if `key` is one.
pub(crate) fn run_row_of(key: &[u8]) -> Option<(ChannelId, KeyFingerprint)> {
    decode_strict(key.strip_prefix(&RUN_ROW[..])?).ok()
}

impl RunHeld {
    /// The entry's row state, for an entry of `author` whose signature is
    /// a run proof, and the proof read in place; `None` for any other.
    fn of<'a>(
        signed: &'a Signed<Envelope>,
        author: &PublicKey,
        arrived_ms: Option<u64>,
    ) -> Option<(Self, airc_proto::RunProofView<'a>)> {
        if signed.payload().first() != Some(&airc_proto::RUN_ENVELOPE_VERSION) {
            return None;
        }
        let proof = airc_proto::RunProofView::of(signed.signature()).ok()?;
        let payload = airc_proto::cut_author_key(signed.payload())?;
        let held = Self {
            author: airc_proto::author_name(author),
            payload,
            first: proof.first(),
            count: proof.count(),
            path: Vec::new(),
            run: run_name_of(signed.signature().suite, proof.signature_bytes()),
            arrived_ms,
        };
        Some((held, proof))
    }

    /// The signed envelope, with the author's key and the run's signature
    /// the row names.
    fn signed(&self, author: &PublicKey, run: &Signature) -> Option<Signed<Envelope>> {
        if airc_proto::author_name(author) != self.author || run_name(run) != self.run {
            return None;
        }
        let payload = airc_proto::join_author(&self.payload, author).ok()?;
        let proof = airc_proto::RunProof {
            first: self.first,
            count: self.count,
            path: self.path.clone(),
            signature: run.clone(),
        };
        Some(Signed::from_parts(payload, proof.to_signature().ok()?))
    }

    /// The channel the payload names.
    fn channel(&self) -> Option<ChannelId> {
        airc_proto::payload_channel(&self.payload)
    }

    /// The signed envelope, with the author's key and the run's signature
    /// read from `rows`.
    fn read(&self, rows: &dyn crate::SavedRows) -> Option<Signed<Envelope>> {
        let channel = self.channel()?;
        let author: PublicKey =
            decode_strict(&rows.row(&author_row_key(&channel, &self.author).ok()?)?).ok()?;
        let run: Signature =
            decode_strict(&rows.row(&run_row_key(&channel, &self.run).ok()?)?).ok()?;
        self.signed(&author, &run)
    }
}

impl<Held, Pruned> EntryState<Held, Pruned> {
    /// The state a row holds, and the arrival index it places it at.
    fn unplaced(self) -> airc_proto::Result<(Option<u32>, Self)> {
        match self {
            Self::Placed(arrival, state) => match *state {
                Self::Placed(..) => Err(airc_proto::Error::Invalid("a row places its entry twice")),
                state => Ok((Some(arrival), state)),
            },
            state => Ok((None, state)),
        }
    }
}

/// A held entry's signed envelope without its author's key, and its
/// arrival time.
#[derive(Serialize, Deserialize)]
struct KeylessHeld {
    /// The author's name, as [`airc_proto::author_name`] gives it.
    author: KeyFingerprint,
    /// The signed payload without the author's key
    /// ([`airc_proto::cut_author`]).
    #[serde(with = "airc_crypto::bytes")]
    payload: Vec<u8>,
    signature: Signature,
    arrived_ms: Option<u64>,
}

impl KeylessHeld {
    /// The row state of an entry of `author` held with `signed`.
    fn of(signed: &Signed<Envelope>, author: &PublicKey, arrived_ms: Option<u64>) -> Option<Self> {
        Some(Self {
            author: airc_proto::author_name(author),
            payload: airc_proto::cut_author_key(signed.payload())?,
            signature: signed.signature().clone(),
            arrived_ms,
        })
    }

    /// The signed envelope, with the key of the author the row names.
    fn signed(&self, author: &PublicKey) -> Option<Signed<Envelope>> {
        if airc_proto::author_name(author) != self.author {
            return None;
        }
        let payload = airc_proto::join_author(&self.payload, author).ok()?;
        Some(Signed::from_parts(payload, self.signature.clone()))
    }

    /// The channel the payload names.
    fn channel(&self) -> Option<ChannelId> {
        airc_proto::payload_channel(&self.payload)
    }
}

/// The key of the row that holds the key of `channel`'s author `author`.
pub(crate) fn author_row_key(
    channel: &ChannelId,
    author: &KeyFingerprint,
) -> airc_proto::Result<Vec<u8>> {
    Ok([&AUTHOR_ROW[..], &encode(&(channel, author))?].concat())
}

/// The channel and author an author row's key names, if `key` is one.
pub(crate) fn author_row_of(key: &[u8]) -> Option<(ChannelId, KeyFingerprint)> {
    decode_strict(key.strip_prefix(&AUTHOR_ROW[..])?).ok()
}

/// The row that holds `author`'s key for `channel`.
fn author_row(channel: &ChannelId, author: &PublicKey) -> airc_proto::Result<(Vec<u8>, Vec<u8>)> {
    Ok((
        author_row_key(channel, &airc_proto::author_name(author))?,
        encode(author)?,
    ))
}

impl EntryState<Signed<Envelope>, Envelope> {
    /// The entry, with the authors' keys `authors` names and the runs'
    /// signatures `runs` names.
    fn into_entry(
        self,
        authors: &dyn Fn(&KeyFingerprint) -> Option<PublicKey>,
        runs: &dyn Fn(&KeyFingerprint) -> Option<Signature>,
    ) -> airc_proto::Result<Entry> {
        let missing = || airc_proto::Error::Invalid("a row names an author no row holds");
        let (signed, envelope, arrived_ms) = match self {
            Self::RunKeyless(held) => {
                let author = authors(&held.author).ok_or_else(missing)?;
                let run = runs(&held.run)
                    .ok_or(airc_proto::Error::Invalid("a row names a run no row holds"))?;
                let signed = held.signed(&author, &run).ok_or_else(missing)?;
                let envelope = decode_strict(signed.payload())?;
                (Some(signed), envelope, held.arrived_ms)
            }
            Self::Keyless(keyless) => {
                let author = authors(&keyless.author).ok_or_else(missing)?;
                let signed = keyless.signed(&author).ok_or_else(missing)?;
                let envelope = decode_strict(signed.payload())?;
                (Some(signed), envelope, keyless.arrived_ms)
            }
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
            Self::Placed(..) => {
                return Err(airc_proto::Error::Invalid("a row places its entry twice"));
            }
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
            shed: None,
        })
    }
}

/// Key of the row of entry `id`.
pub(crate) fn row_key(id: &MsgId) -> airc_proto::Result<Vec<u8>> {
    encode(id)
}

/// The rows of authors' keys and runs' signatures the store holds: those
/// [`entry_rows`] leaves out, and notes as it writes the others.
struct Saved<'a> {
    authors: &'a mut std::collections::HashSet<KeyFingerprint>,
    runs: &'a mut std::collections::HashSet<KeyFingerprint>,
}

/// The row of an entry, and for one held with its signed envelope the rows
/// that hold its author's key and its run's signature, which the entry's
/// row leaves out: all of them, or those `saved` does not hold.
fn entry_rows(
    id: &MsgId,
    entry: &Entry,
    signed: Option<&Signed<Envelope>>,
    mut saved: Option<Saved<'_>>,
) -> airc_proto::Result<Vec<(Vec<u8>, Vec<u8>)>> {
    let key = row_key(id)?;
    let (author, channel) = (&entry.envelope.author, &entry.envelope.channel);
    let arrival = u32::try_from(entry.arrival)
        .map_err(|_| airc_proto::Error::Invalid("an entry has no arrival index"))?;
    // Inside [`order_ids`], rows as versions 3 to 18 wrote them.
    let place = |state| {
        if ORDER_IDS.get() {
            state
        } else {
            EntryState::Placed(arrival, Box::new(state))
        }
    };
    // The row of the author's key, or of a run's signature, is written
    // unless the store holds it.
    if !ORDER_IDS.get()
        && let Some(signed) = signed
        && let Some((mut held, proof)) = RunHeld::of(signed, author, entry.arrived_ms)
    {
        let mut rows = Vec::with_capacity(3);
        if saved
            .as_mut()
            .is_none_or(|saved| saved.authors.insert(held.author))
        {
            rows.push(author_row(channel, author)?);
        }
        if saved
            .as_mut()
            .is_none_or(|saved| saved.runs.insert(held.run))
        {
            let run = Signature::new(signed.signature().suite, proof.signature_bytes().to_vec());
            rows.push((run_row_key(channel, &held.run)?, encode(&run)?));
        }
        held.path = proof.into_path();
        let state = place(EntryState::<(), ()>::RunKeyless(held));
        rows.insert(0, (key, encode(&state)?));
        return Ok(rows);
    }
    if let Some(signed) = signed
        && let Some(keyless) = KeylessHeld::of(signed, author, entry.arrived_ms)
    {
        let name = keyless.author;
        let state = place(EntryState::<(), ()>::Keyless(keyless));
        let mut rows = vec![(key, encode(&state)?)];
        if saved
            .as_mut()
            .is_none_or(|saved| saved.authors.insert(name))
        {
            rows.push(author_row(channel, author)?);
        }
        return Ok(rows);
    }
    let state = match (signed, entry.arrived_ms) {
        (Some(signed), None) => EntryState::Held(signed),
        (None, None) => EntryState::Pruned(&entry.envelope),
        (Some(signed), Some(arrived_ms)) => EntryState::TimedHeld(signed, arrived_ms),
        (None, Some(arrived_ms)) => EntryState::TimedPruned(&entry.envelope, arrived_ms),
    };
    let state = if ORDER_IDS.get() {
        state
    } else {
        EntryState::Placed(arrival, Box::new(state))
    };
    Ok(vec![(key, encode(&state)?)])
}

/// The signed envelope and arrival time a row holds, if the entry is not
/// pruned. A row without the author's key takes it from `rows`.
pub(crate) fn held_in_row(
    value: &[u8],
    rows: &dyn crate::SavedRows,
) -> Option<(Signed<Envelope>, Option<u64>)> {
    let state = decode_strict::<EntryState<Signed<Envelope>, Envelope>>(value).ok()?;
    match state.unplaced().ok()?.1 {
        EntryState::Held(signed) => Some((signed, None)),
        EntryState::TimedHeld(signed, arrived_ms) => Some((signed, Some(arrived_ms))),
        EntryState::Keyless(keyless) => {
            let key = author_row_key(&keyless.channel()?, &keyless.author).ok()?;
            let author: PublicKey = decode_strict(&rows.row(&key)?).ok()?;
            Some((keyless.signed(&author)?, keyless.arrived_ms))
        }
        EntryState::RunKeyless(held) => Some((held.read(rows)?, held.arrived_ms)),
        EntryState::Pruned(_) | EntryState::TimedPruned(..) | EntryState::Placed(..) => None,
    }
}

/// The signed envelope a row of `author`'s entry holds, if the entry is
/// not pruned.
pub(super) fn signed_in_row(
    value: &[u8],
    author: &PublicKey,
    rows: &dyn crate::SavedRows,
) -> Option<Signed<Envelope>> {
    let state = decode_strict::<EntryState<Signed<Envelope>, Envelope>>(value).ok()?;
    match state.unplaced().ok()?.1 {
        EntryState::Held(signed) | EntryState::TimedHeld(signed, _) => Some(signed),
        EntryState::Keyless(keyless) => keyless.signed(author),
        EntryState::RunKeyless(held) => held.read(rows),
        EntryState::Pruned(_) | EntryState::TimedPruned(..) | EntryState::Placed(..) => None,
    }
}

/// Whether an entry's row holds its arrival index, as rows since
/// checkpoint version 19 do.
pub(crate) fn row_is_placed(value: &[u8]) -> bool {
    decode_strict::<EntryState<Signed<Envelope>, Envelope>>(value)
        .is_ok_and(|state| matches!(state, EntryState::Placed(..)))
}

/// Decodes a row into the entry's ID, the entry, with the authors' keys
/// `authors` names, and the arrival index the row places it at, which rows
/// since checkpoint version 19 hold.
pub(crate) fn decode_row(
    key: &[u8],
    value: &[u8],
    authors: &dyn Fn(&KeyFingerprint) -> Option<PublicKey>,
    runs: &dyn Fn(&KeyFingerprint) -> Option<Signature>,
) -> airc_proto::Result<(MsgId, Entry, Option<u32>)> {
    let id: MsgId = decode_strict(key)?;
    let state: EntryState<Signed<Envelope>, Envelope> = decode_strict(value)?;
    let (arrival, state) = state.unplaced()?;
    Ok((id, state.into_entry(authors, runs)?, arrival))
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

    pub(in crate::channel) fn serialize<K: Serialize + Ord, S: Serializer>(
        index: &BTreeMap<K, u32>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        if INLINE_KEY_INDEXES.get() {
            // Earlier versions named each entry by ID: inside
            // [`super::view_ids`], which remembers the arrival order.
            return index
                .iter()
                .map(|(key, arrival)| {
                    super::id_at(*arrival)
                        .map(|id| (key, id))
                        .ok_or_else(|| serde::ser::Error::custom("an index names no held entry"))
                })
                .collect::<Result<BTreeMap<_, _>, S::Error>>()?
                .serialize(serializer);
        }
        serializer.serialize_unit()
    }

    pub(in crate::channel) fn deserialize<'de, K, D>(
        deserializer: D,
    ) -> Result<BTreeMap<K, u32>, D::Error>
    where
        K: Deserialize<'de> + Ord,
        D: Deserializer<'de>,
    {
        // The map read is kept so that the strict decoding, which encodes
        // the value again to compare, sees the same bytes; restoring builds
        // the same map from the entries.
        if INLINE_KEY_INDEXES.get() {
            return <BTreeMap<K, MsgId>>::deserialize(deserializer)?
                .into_iter()
                .map(|(key, id)| {
                    super::arrival_of(&id)
                        .map(|arrival| (key, arrival))
                        .ok_or_else(|| serde::de::Error::custom("an index names no held entry"))
                })
                .collect();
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
                            let rows = rows.as_ref()?;
                            let value = rows.row(&row_key(id).ok()?)?;
                            signed_in_row(&value, &entry.envelope.author, rows.as_ref())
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
                    .into_entry(&|_| None, &|_| None)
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
        self.rebuild_tips();
    }

    /// Builds the tips, the entries no held entry refers to, and the
    /// references to entries not held, from the restored entries.
    fn rebuild_tips(&mut self) {
        let mut referenced = std::collections::HashSet::new();
        for entry in self.entries.values() {
            let envelope = &entry.envelope;
            referenced.extend(
                envelope
                    .prev
                    .iter()
                    .chain(&envelope.parents)
                    .chain(&envelope.auth),
            );
        }
        self.tips = self
            .entries
            .keys()
            .filter(|id| !referenced.contains(id))
            .cloned()
            .collect();
        self.awaited = referenced
            .into_iter()
            .filter(|id| !self.entries.contains_key(*id))
            .cloned()
            .collect();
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
        self.slot_index.clear();
        self.idem_index.clear();
        self.author_names.clear();
        for (index, id) in self.order.iter().enumerate() {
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
            let index = super::arrival_index(index);
            self.slot_index
                .entry((author.clone(), seq))
                .or_insert(index);
            if let Some(key) = entry.envelope.idem {
                let slot = self.idem_index.entry((author, key)).or_insert(index);
                if self
                    .entries
                    .get(&self.order[*slot as usize])
                    .is_some_and(|held| held.envelope.seq > seq)
                {
                    *slot = index;
                }
            }
        }
    }

    /// Rows of every held entry, or of those not yet saved, with the rows
    /// that hold their authors' keys.
    pub(crate) fn rows(&self, all: bool) -> airc_proto::Result<Vec<(Vec<u8>, Vec<u8>)>> {
        let rows = |(id, entry): (&MsgId, &Entry)| {
            let signed = match &entry.held {
                Held::Unsigned => None,
                Held::Memory(signed) => Some(signed.clone()),
                Held::Saved => Some(
                    self.signed(id)
                        .ok_or(airc_proto::Error::Invalid("a saved row cannot be read"))?,
                ),
            };
            entry_rows(id, entry, signed.as_ref(), None)
        };
        let mut all_rows = BTreeMap::new();
        let mut add = |rows: Vec<(Vec<u8>, Vec<u8>)>| all_rows.extend(rows);
        if all {
            for entry in &self.entries {
                add(rows(entry)?);
            }
        } else {
            for id in &self.unsaved {
                add(rows((id, &self.entries[id]))?);
            }
        }
        Ok(all_rows.into_iter().collect())
    }

    /// The rows of entry `id`, just stored with its signed envelope, for the
    /// driver to write as it records the entry: the row that holds its
    /// author's key only when this process has not written it before.
    pub(crate) fn stored_rows(
        &mut self,
        id: &MsgId,
        signed: &Signed<Envelope>,
    ) -> airc_proto::Result<Vec<(Vec<u8>, Vec<u8>)>> {
        let entry = self
            .entries
            .get(id)
            .ok_or(airc_proto::Error::Invalid("no such entry"))?;
        // The rows of authors' keys and runs' signatures this process
        // wrote before are not written again.
        entry_rows(
            id,
            entry,
            Some(signed),
            Some(Saved {
                authors: &mut self.saved_authors,
                runs: &mut self.saved_runs,
            }),
        )
    }

    /// Keys of the rows of every held entry and of the rows that hold its
    /// authors' keys: what is deleted when the replica is.
    pub(crate) fn row_keys(&self) -> impl Iterator<Item = Vec<u8>> + '_ {
        let runs = self
            .saved_runs
            .iter()
            .filter_map(|run| run_row_key(&self.id, run).ok());
        let entries = self
            .entries
            .keys()
            .filter_map(|id| row_key(id).ok())
            .chain(runs);
        let authors = self
            .author_names
            .keys()
            .filter_map(|author| author_row_key(&self.id, author).ok());
        entries.chain(authors)
    }

    /// Notes the authors whose keys the store holds in rows, so that they
    /// are not written again.
    pub(crate) fn note_saved_authors(&mut self, authors: impl IntoIterator<Item = KeyFingerprint>) {
        self.saved_authors.extend(authors);
    }

    /// Notes the run of `signed`, if it is an entry of one, as held by the
    /// store in a row.
    fn note_run_of(&mut self, signed: &Signed<Envelope>) {
        if signed.payload().first() == Some(&airc_proto::RUN_ENVELOPE_VERSION)
            && let Ok(proof) = airc_proto::RunProofView::of(signed.signature())
        {
            self.saved_runs.insert(run_name_of(
                signed.signature().suite,
                proof.signature_bytes(),
            ));
        }
    }

    /// Notes the runs whose signatures the store holds in rows, so that
    /// they are not written again and are deleted with the replica.
    pub(crate) fn note_saved_runs(&mut self, runs: impl IntoIterator<Item = KeyFingerprint>) {
        self.saved_runs.extend(runs);
    }

    /// IDs of the entries in arrival order: after a restore, those the
    /// checkpoint state holds.
    pub(crate) fn ordered_ids(&self) -> &[MsgId] {
        &self.order
    }

    /// Restores entry `id` from its row at arrival index `arrival` of the
    /// order a version 19 state sized. A row past it belongs to an entry
    /// the journal's tail stores again, and is left: false.
    pub(crate) fn place_restored(
        &mut self,
        arrival: u32,
        id: MsgId,
        entry: Entry,
    ) -> airc_proto::Result<bool> {
        let Some(position) = self.order.get_mut(arrival as usize) else {
            return Ok(false);
        };
        if *position != unplaced_id() {
            return Err(airc_proto::Error::Invalid(
                "two rows hold one arrival index",
            ));
        }
        *position = id.clone();
        self.restore_entry(id, entry);
        Ok(true)
    }

    /// Fails when the restored order has a position no row filled.
    pub(crate) fn check_placed(&self) -> airc_proto::Result<()> {
        if self.order.iter().any(|id| *id == unplaced_id()) {
            return Err(airc_proto::Error::Invalid("an ordered entry has no row"));
        }
        Ok(())
    }

    /// Marks every entry's row due: rows written before checkpoint version
    /// 19 do not hold their arrival index.
    pub(crate) fn rewrite_rows(&mut self) {
        self.unsaved = self.entries.keys().cloned().collect();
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
        // The rows just written hold the signatures of these entries' runs:
        // noted, so that deleting the replica deletes them (ADR 0090).
        for id in std::mem::take(&mut self.unsaved) {
            if let Some(signed) = self.signed(&id) {
                self.note_run_of(&signed);
            }
        }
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
        self.entries.insert(id.clone(), entry);
        self.shed_body(&id);
        self.summary_changed();
    }
}
thread_local! {
    /// Whether views encode and decode their entries as checkpoint versions
    /// 3 to 17 did, by ID, and the arrival order of the replica being
    /// encoded or decoded, with each ID's index in it.
    static VIEW_IDS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static ARRIVALS: std::cell::RefCell<Option<Arrivals>> = const { std::cell::RefCell::new(None) };
}

/// A replica's arrival order while its views are encoded or decoded by ID.
struct Arrivals {
    order: Vec<MsgId>,
    index: std::collections::HashMap<MsgId, u32>,
}

/// Runs `encoding` with views encoded and decoded as checkpoint versions
/// 3 to 17 did: each entry by its ID. Since version 18 a view holds each
/// entry's index in its replica's arrival order (ADR 0089).
pub(crate) fn view_ids<T>(encoding: impl FnOnce() -> T) -> T {
    struct Reset(bool);
    impl Drop for Reset {
        fn drop(&mut self) {
            VIEW_IDS.set(self.0);
            ARRIVALS.set(None);
        }
    }
    let _reset = Reset(VIEW_IDS.replace(true));
    encoding()
}

/// Remembers a replica's arrival order inside [`view_ids`], so that its
/// views, encoded after it, can name entries by ID.
fn remember_arrivals(order: &[MsgId]) {
    if !VIEW_IDS.get() {
        return;
    }
    let index = order
        .iter()
        .enumerate()
        .filter_map(|(position, id)| Some((id.clone(), u32::try_from(position).ok()?)))
        .collect();
    ARRIVALS.set(Some(Arrivals {
        order: order.to_vec(),
        index,
    }));
}

thread_local! {
    /// Whether replicas encode and decode their arrival order as checkpoint
    /// versions 3 to 18 did: every entry's ID.
    static ORDER_IDS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Runs `encoding` with each replica's arrival order encoded and decoded
/// as checkpoint versions 3 to 18 did: as the IDs of its entries. Since
/// version 19 the state holds the number of entries, and each entry's row
/// its index (ADR 0089).
pub(crate) fn order_ids<T>(encoding: impl FnOnce() -> T) -> T {
    struct Reset(bool);
    impl Drop for Reset {
        fn drop(&mut self) {
            ORDER_IDS.set(self.0);
        }
    }
    let _reset = Reset(ORDER_IDS.replace(true));
    encoding()
}

/// What a position of a restored arrival order holds until its entry's
/// row fills it: no entry has this ID, as a suite ID is never zero.
pub(crate) fn unplaced_id() -> MsgId {
    MsgId(airc_crypto::Digest::from_slice(
        airc_crypto::SuiteId(0),
        &[],
    ))
}

/// A replica's tips: since checkpoint version 19 nothing, as restoring
/// builds them from the entries; inside [`order_ids`] the set earlier
/// versions wrote, which restoring replaces.
pub(super) mod tips {
    use std::collections::BTreeSet;

    use airc_proto::MsgId;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub(in crate::channel) fn serialize<S: Serializer>(
        tips: &BTreeSet<MsgId>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        if super::ORDER_IDS.get() {
            return tips.serialize(serializer);
        }
        serializer.serialize_unit()
    }

    pub(in crate::channel) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<BTreeSet<MsgId>, D::Error> {
        if super::ORDER_IDS.get() {
            return BTreeSet::deserialize(deserializer);
        }
        <()>::deserialize(deserializer)?;
        Ok(BTreeSet::new())
    }
}

/// The arrival order of a replica: since checkpoint version 19 the number
/// of its entries, each placed again from its row as the state is restored;
/// inside [`order_ids`] its entries' IDs, inside [`view_ids`] also
/// remembered for its views.
pub(super) mod arrival_order {
    use airc_proto::MsgId;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub(in crate::channel) fn serialize<S: Serializer>(
        order: &[MsgId],
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        if super::ORDER_IDS.get() {
            super::remember_arrivals(order);
            return order.serialize(serializer);
        }
        u32::try_from(order.len())
            .map_err(|_| serde::ser::Error::custom("a replica holds 2^32 entries"))?
            .serialize(serializer)
    }

    pub(in crate::channel) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<MsgId>, D::Error> {
        if super::ORDER_IDS.get() {
            let order = Vec::<MsgId>::deserialize(deserializer)?;
            super::remember_arrivals(&order);
            return Ok(order);
        }
        let len = u32::deserialize(deserializer)?;
        Ok(vec![super::unplaced_id(); len as usize])
    }
}

/// The ID at arrival index `arrival` of the remembered order.
fn id_at(arrival: u32) -> Option<MsgId> {
    ARRIVALS.with_borrow(|arrivals| {
        arrivals
            .as_ref()?
            .order
            .get(usize::try_from(arrival).ok()?)
            .cloned()
    })
}

/// The arrival index of `id` in the remembered order.
fn arrival_of(id: &MsgId) -> Option<u32> {
    ARRIVALS.with_borrow(|arrivals| arrivals.as_ref()?.index.get(id).copied())
}

fn ids<E: serde::ser::Error>(arrivals: &[u32]) -> Result<Vec<MsgId>, E> {
    arrivals
        .iter()
        .map(|arrival| id_at(*arrival).ok_or_else(|| E::custom("a view names no held entry")))
        .collect()
}

fn arrivals<E: serde::de::Error>(ids: &[MsgId]) -> Result<Vec<u32>, E> {
    ids.iter()
        .map(|id| arrival_of(id).ok_or_else(|| E::custom("a view names no held entry")))
        .collect()
}

/// A stream of a view: arrival indices, or inside [`view_ids`] entry IDs.
pub(super) mod positions {
    use airc_proto::MsgId;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub(in crate::channel) fn serialize<S: Serializer>(
        positions: &[u32],
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        if super::VIEW_IDS.get() {
            return super::ids::<S::Error>(positions)?.serialize(serializer);
        }
        positions.serialize(serializer)
    }

    pub(in crate::channel) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<u32>, D::Error> {
        if super::VIEW_IDS.get() {
            return super::arrivals(&Vec::<MsgId>::deserialize(deserializer)?);
        }
        Vec::deserialize(deserializer)
    }
}

/// A view's sub-channel streams, as [`positions`] encodes each.
pub(super) mod tagged_positions {
    use std::collections::BTreeMap;

    use airc_proto::MsgId;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub(in crate::channel) fn serialize<S: Serializer>(
        tagged: &BTreeMap<MsgId, Vec<u32>>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        if super::VIEW_IDS.get() {
            return tagged
                .iter()
                .map(|(sub, positions)| Ok((sub, super::ids::<S::Error>(positions)?)))
                .collect::<Result<BTreeMap<_, _>, S::Error>>()?
                .serialize(serializer);
        }
        tagged.serialize(serializer)
    }

    pub(in crate::channel) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<BTreeMap<MsgId, Vec<u32>>, D::Error> {
        if super::VIEW_IDS.get() {
            return BTreeMap::<MsgId, Vec<MsgId>>::deserialize(deserializer)?
                .into_iter()
                .map(|(sub, ids)| Ok((sub, super::arrivals(&ids)?)))
                .collect();
        }
        BTreeMap::deserialize(deserializer)
    }
}

/// The entries a view holds, as a bitmap of arrival indices in roaring's
/// portable form, or inside [`view_ids`] a set of entry IDs.
pub(super) mod seen {
    use std::collections::BTreeSet;

    use airc_proto::MsgId;
    use roaring::RoaringBitmap;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub(in crate::channel) fn serialize<S: Serializer>(
        seen: &RoaringBitmap,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        if super::VIEW_IDS.get() {
            let positions: Vec<u32> = seen.iter().collect();
            return super::ids::<S::Error>(&positions)?
                .into_iter()
                .collect::<BTreeSet<_>>()
                .serialize(serializer);
        }
        let mut bytes = Vec::with_capacity(seen.serialized_size());
        seen.serialize_into(&mut bytes)
            .map_err(serde::ser::Error::custom)?;
        serializer.serialize_bytes(&bytes)
    }

    pub(in crate::channel) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<RoaringBitmap, D::Error> {
        if super::VIEW_IDS.get() {
            let ids: Vec<MsgId> = BTreeSet::<MsgId>::deserialize(deserializer)?
                .into_iter()
                .collect();
            return Ok(super::arrivals(&ids)?.into_iter().collect());
        }
        let bytes = <&[u8]>::deserialize(deserializer)?;
        RoaringBitmap::deserialize_from(bytes).map_err(serde::de::Error::custom)
    }
}
