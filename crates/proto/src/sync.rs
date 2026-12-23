use airc_crypto::{KemPublicKey, KeyFingerprint, PublicKey, Registry};
use serde::{Deserialize, Serialize};

use crate::encoding::check_max;
use crate::encoding::decode_whole;
use crate::{
    ChannelId, Delegation, Envelope, Error, MsgId, Result, Signable, Signed, TransportBinding,
    limits,
};

/// Version of the peer-to-peer sync format. It is the first byte of a sync
/// datagram.
pub const WIRE_VERSION: u8 = 11;

/// Oldest sync version this build reads, and writes to a peer that sends it.
pub const MIN_WIRE_VERSION: u8 = 9;

/// First sync version whose summaries report bare positions.
pub const BARE_WIRE_VERSION: u8 = 10;

/// First sync version whose envelope batches carry each author's key once
/// instead of once per envelope, and whose summaries name each author by
/// [`author_name`] instead of its key (ADR 0089).
pub const KEYLESS_WIRE_VERSION: u8 = 11;

/// Most author names [`author_name`] keeps; at the bound all are dropped.
const MAX_AUTHOR_NAMES: usize = 4_096;

pub use keyless::{cut_author, cut_author_key, join_author, payload_channel};

/// The name of `key` in a sync 11 summary: a SHA-384 fingerprint of its
/// suite and bytes, 48 bytes instead of up to 2 KB. Kept per process, as a
/// round names the same authors to every peer.
pub fn author_name(key: &PublicKey) -> KeyFingerprint {
    type Names = std::sync::Mutex<std::collections::HashMap<PublicKey, KeyFingerprint>>;
    static NAMES: std::sync::OnceLock<Names> = std::sync::OnceLock::new();
    let names = NAMES.get_or_init(Default::default);
    if let Some(name) = names.lock().expect("author names").get(key) {
        return *name;
    }
    let name = KeyFingerprint::of(
        "airc/summary-author/v1",
        &[&key.suite.0.to_be_bytes(), &key.bytes],
    );
    let mut held = names.lock().expect("author names");
    if held.len() >= MAX_AUTHOR_NAMES {
        held.clear();
    }
    held.insert(key.clone(), name);
    name
}

/// Whether this build reads sync datagrams of `version` and can write them.
pub const fn supports_wire_version(version: u8) -> bool {
    MIN_WIRE_VERSION <= version && version <= WIRE_VERSION
}

/// A control datagram a peer can read independently of the sync version.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VersionNotice(pub std::num::NonZeroU8);

impl VersionNotice {
    const PREFIX: [u8; 6] = *b"\0AIRC\x01";

    /// The notice for the sync version this build uses.
    pub const CURRENT: Self = Self(std::num::NonZeroU8::new(WIRE_VERSION).unwrap());

    /// Encodes the fixed notice independently of the normal wire codec.
    pub fn to_bytes(self) -> [u8; 7] {
        let mut bytes = [0; 7];
        bytes[..6].copy_from_slice(&Self::PREFIX);
        bytes[6] = self.0.get();
        bytes
    }

    /// Reads only a complete, recognized notice.
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let (version, prefix) = bytes.split_last()?;
        if prefix != Self::PREFIX {
            return None;
        }
        std::num::NonZeroU8::new(*version).map(Self)
    }
}

/// Release and protocol versions reported by a peer's authenticated endpoint.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeerRelease {
    /// The AiRC daemon's package version. This build sends the release
    /// version alone; earlier builds also sent the source commit.
    pub version: String,
    /// The sync version the daemon sends.
    pub sync: u8,
    /// The highest envelope version the daemon reads.
    pub envelope: u8,
}

impl PeerRelease {
    const PREFIX: &[u8] = b"\0AIRC\x03\x01";
    /// Longest package version an advertisement carries.
    const MAX_VERSION_BYTES: usize = 64;

    /// Advertises the versions of this build in a separate control frame:
    /// the sync version, which selects the version written to the receiver,
    /// the highest envelope version, and [`crate::RELEASE_VERSION`]. The
    /// source commit of [`crate::BUILD_VERSION`] stays local.
    pub fn current_frame() -> Vec<u8> {
        let mut bytes = Self::PREFIX.to_vec();
        bytes.extend([WIRE_VERSION, crate::MAX_ENVELOPE_VERSION]);
        bytes.extend_from_slice(crate::RELEASE_VERSION.as_bytes());
        bytes
    }

    /// Reads a complete advertisement with a bounded, printable version string.
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let [sync, envelope, version @ ..] = bytes.strip_prefix(Self::PREFIX)? else {
            return None;
        };
        if *sync == 0
            || *envelope == 0
            || !(1..=Self::MAX_VERSION_BYTES).contains(&version.len())
            || !version
                .iter()
                .all(|byte| byte.is_ascii_alphanumeric() || b".+-".contains(byte))
        {
            return None;
        }
        Some(Self {
            version: std::str::from_utf8(version).ok()?.to_owned(),
            sync: *sync,
            envelope: *envelope,
        })
    }
}

/// What a peer holds of one author's log in one channel.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct AuthorLog {
    /// The author.
    pub author: PublicKey,
    /// Held log positions as inclusive ranges, ascending. Never empty.
    pub ranges: Vec<(u64, u64)>,
    /// ID of the entry at the highest held position. Two peers that hold
    /// different entries there have evidence of a fork.
    pub head: MsgId,
}

/// Positions of one author's log that a peer holds as a header alone while
/// it still wants the body: no retraction that holds removed it. Sync 10.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct BareLog {
    /// The author.
    pub author: PublicKey,
    /// The positions as inclusive ranges, ascending. Never empty.
    pub ranges: Vec<(u64, u64)>,
    /// ID of the header at the highest position of each range, in the
    /// order of `ranges`. A peer that holds a different entry there has
    /// evidence of a fork.
    pub heads: Vec<MsgId>,
}

/// Inclusive upper bound and exclusive lower bound for a sync page.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug, Default, Serialize, Deserialize)]
pub struct LogWindow {
    /// Last position belonging to the preceding page, if any.
    pub after: Option<(PublicKey, u64)>,
    /// Last position this page covers. None includes everything after the lower bound.
    pub through: Option<(PublicKey, u64)>,
}

impl LogWindow {
    /// Whether an author's log position belongs to this page.
    pub fn contains(&self, author: &PublicKey, seq: u64) -> bool {
        self.after
            .as_ref()
            .is_none_or(|(key, at)| (author, seq) > (key, *at))
            && self
                .through
                .as_ref()
                .is_none_or(|(key, at)| (author, seq) <= (key, *at))
    }

    /// The positions of `author`'s log that belong to this page, as one
    /// inclusive range, or `None` when the page holds none of them.
    pub fn positions(&self, author: &PublicKey) -> Option<(u64, u64)> {
        let first = match &self.after {
            None => 0,
            Some((key, _)) if key < author => 0,
            Some((key, at)) if key == author => at.checked_add(1)?,
            Some(_) => return None,
        };
        let last = match &self.through {
            None => u64::MAX,
            Some((key, _)) if key > author => u64::MAX,
            Some((key, at)) if key == author => *at,
            Some(_) => return None,
        };
        (first <= last).then_some((first, last))
    }
}

/// What a peer holds of one channel.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Summary {
    /// The channel.
    pub channel: ChannelId,
    /// Held logs, ascending by author.
    pub have: Vec<AuthorLog>,
    /// Earliest proven fork position for each known forked author.
    pub forks: std::collections::BTreeMap<PublicKey, u64>,
    /// Sub-channel IDs the sender wishes to receive.
    pub subscribed: std::collections::BTreeSet<MsgId>,
    /// Requested content retention cutoff in Unix milliseconds.
    pub retain_since_ms: Option<u64>,
    /// Effective retention floor already established by the receiver.
    pub retain_from_ms: Option<u64>,
    /// Part of the log covered by this summary.
    pub window: LogWindow,
    /// Whether this page requests the main stream in addition to tagged content.
    pub main: bool,
    /// Positions held as a header alone whose body the sender still wants,
    /// ascending by author. `have` does not report them. A sync 9 summary
    /// has no such field and decodes with none.
    pub bare: Vec<BareLog>,
}

impl Summary {
    /// The summary of a peer that holds nothing of `channel` and asks for
    /// its main stream.
    pub fn empty(channel: ChannelId) -> Self {
        Self {
            channel,
            have: Vec::new(),
            forks: std::collections::BTreeMap::new(),
            subscribed: std::collections::BTreeSet::new(),
            retain_since_ms: None,
            retain_from_ms: None,
            window: LogWindow::default(),
            main: true,
            bare: Vec::new(),
        }
    }

    /// Whether this page asks for entries of the sub-channel `sub`, or of
    /// the main stream when there is none.
    #[must_use]
    pub fn asks_for(&self, sub: Option<&MsgId>) -> bool {
        sub.map_or(self.main, |sub| self.subscribed.contains(sub))
    }
}

/// Request to be admitted to a group channel, sent to the endpoint of a
/// member that issued an invitation.
///
/// The secret is what the invitation gave out. It travels only inside the
/// encrypted connection to the inviter's endpoint.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct JoinRequest {
    /// The channel.
    pub channel: ChannelId,
    /// Identity asking to be admitted. Signs the request.
    pub identity: PublicKey,
    /// Key that channel keys are to be wrapped to.
    pub kem_key: KemPublicKey,
    /// Delegation chain of the identity, root first.
    pub chain: Vec<Signed<Delegation>>,
    /// Secret of the invitation.
    pub secret: [u8; 16],
    /// The requester's clock, Unix milliseconds.
    pub timestamp_ms: u64,
}

impl Signable for JoinRequest {
    const DOMAIN: &'static str = "airc/join/v1";

    fn signer(&self) -> &PublicKey {
        &self.identity
    }

    fn validate(&self, _registry: &Registry) -> Result<()> {
        if self.channel.is_direct() {
            return Err(Error::Invalid("join request for a direct channel"));
        }
        let suite = self.channel.suite();
        if self.identity.suite != suite || self.kem_key.suite != suite {
            return Err(Error::Invalid(
                "join request keys are not of the channel suite",
            ));
        }
        check_max(
            "delegation chain",
            limits::MAX_CHAIN_LINKS,
            self.chain.len(),
        )
    }
}

/// Message between two peers.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Wire {
    /// Anti-entropy round. The receiver sends the envelopes the sender lacks
    /// and may read, and answers with its own summaries unless `reply` is
    /// set.
    Sync {
        /// Proof of the identities the sending endpoint speaks for.
        bindings: Vec<Signed<TransportBinding>>,
        /// Channels the sender shares with the receiver.
        summaries: Vec<Summary>,
        /// Set on the answer to a round, which is not answered again.
        reply: bool,
    },
    /// Envelopes, at most [`crate::limits::MAX_BATCH`].
    Envelopes(Vec<Signed<Envelope>>),
    /// Two different envelopes signed for one log position.
    Fork {
        /// One of the envelopes.
        first: Signed<Envelope>,
        /// The other.
        second: Signed<Envelope>,
    },
    /// Request to be admitted under an invitation.
    Join(Signed<JoinRequest>),
    /// Requests a held envelope by message ID, independent of local retention.
    Fetch {
        /// Channel containing the message.
        channel: ChannelId,
        /// Message to fetch.
        message: MsgId,
    },
    /// Answer to a fetch. The recipient may read it without retaining it.
    History(Signed<Envelope>),
    /// [`Wire::Sync`] as sync 11 carries it: its summaries name authors by
    /// [`author_name`]. Decoding a sync 11 datagram gives it; the receiver
    /// resolves the names to the keys it holds ([`NamedSummary::resolve`]).
    #[serde(skip)]
    NamedSync {
        /// Proof of the identities the sending endpoint speaks for.
        bindings: Vec<Signed<TransportBinding>>,
        /// Channels the sender shares with the receiver.
        summaries: Vec<NamedSummary>,
        /// Set on the answer to a round, which is not answered again.
        reply: bool,
    },
}

/// A [`Summary`] whose authors are named by [`author_name`]. The window's
/// bounds keep their keys.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct NamedSummary {
    /// The channel.
    pub channel: ChannelId,
    /// Held logs, as [`Summary::have`].
    pub have: Vec<NamedLog>,
    /// Earliest proven fork position of each forked author.
    pub forks: std::collections::BTreeMap<KeyFingerprint, u64>,
    /// As [`Summary::subscribed`].
    pub subscribed: std::collections::BTreeSet<MsgId>,
    /// As [`Summary::retain_since_ms`].
    pub retain_since_ms: Option<u64>,
    /// As [`Summary::retain_from_ms`].
    pub retain_from_ms: Option<u64>,
    /// As [`Summary::window`].
    pub window: LogWindow,
    /// As [`Summary::main`].
    pub main: bool,
    /// Positions held as a header alone, as [`Summary::bare`].
    pub bare: Vec<NamedBare>,
}

/// An [`AuthorLog`] whose author is named by [`author_name`].
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct NamedLog {
    /// The author's name.
    pub author: KeyFingerprint,
    /// As [`AuthorLog::ranges`].
    pub ranges: Vec<(u64, u64)>,
    /// As [`AuthorLog::head`].
    pub head: MsgId,
}

/// A [`BareLog`] whose author is named by [`author_name`].
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct NamedBare {
    /// The author's name.
    pub author: KeyFingerprint,
    /// As [`BareLog::ranges`].
    pub ranges: Vec<(u64, u64)>,
    /// As [`BareLog::heads`].
    pub heads: Vec<MsgId>,
}

impl From<&Summary> for NamedSummary {
    fn from(summary: &Summary) -> Self {
        Self {
            channel: summary.channel.clone(),
            have: summary
                .have
                .iter()
                .map(|log| NamedLog {
                    author: author_name(&log.author),
                    ranges: log.ranges.clone(),
                    head: log.head.clone(),
                })
                .collect(),
            forks: summary
                .forks
                .iter()
                .map(|(author, seq)| (author_name(author), *seq))
                .collect(),
            subscribed: summary.subscribed.clone(),
            retain_since_ms: summary.retain_since_ms,
            retain_from_ms: summary.retain_from_ms,
            window: summary.window.clone(),
            main: summary.main,
            bare: summary
                .bare
                .iter()
                .map(|log| NamedBare {
                    author: author_name(&log.author),
                    ranges: log.ranges.clone(),
                    heads: log.heads.clone(),
                })
                .collect(),
        }
    }
}

impl NamedSummary {
    /// The summary with each author's name replaced by the key `key` gives
    /// for it. An author without a key is left out: the receiver holds
    /// none of its entries, so nothing it sends or asks for depends on it.
    /// Logs stay in the order of their keys.
    pub fn resolve(self, key: impl Fn(&KeyFingerprint) -> Option<PublicKey>) -> Summary {
        let mut have: Vec<AuthorLog> = self
            .have
            .into_iter()
            .filter_map(|log| {
                Some(AuthorLog {
                    author: key(&log.author)?,
                    ranges: log.ranges,
                    head: log.head,
                })
            })
            .collect();
        have.sort_by(|a, b| a.author.cmp(&b.author));
        let mut bare: Vec<BareLog> = self
            .bare
            .into_iter()
            .filter_map(|log| {
                Some(BareLog {
                    author: key(&log.author)?,
                    ranges: log.ranges,
                    heads: log.heads,
                })
            })
            .collect();
        bare.sort_by(|a, b| a.author.cmp(&b.author));
        Summary {
            channel: self.channel,
            have,
            forks: self
                .forks
                .into_iter()
                .filter_map(|(name, seq)| Some((key(&name)?, seq)))
                .collect(),
            subscribed: self.subscribed,
            retain_since_ms: self.retain_since_ms,
            retain_from_ms: self.retain_from_ms,
            window: self.window,
            main: self.main,
            bare,
        }
    }
}

/// The parts of a sync message that do not depend on how its summaries
/// name authors: [`Wire::sync_parts`].
pub struct SyncParts<'a> {
    /// Proof of the identities the sending endpoint speaks for.
    pub bindings: &'a [Signed<TransportBinding>],
    /// The channel of each summary, in order.
    pub channels: Vec<&'a ChannelId>,
    /// Set on the answer to a round.
    pub reply: bool,
}

impl Wire {
    /// The parts of a [`Wire::Sync`] or a [`Wire::NamedSync`].
    pub fn sync_parts(&self) -> Option<SyncParts<'_>> {
        match self {
            Self::Sync {
                bindings,
                summaries,
                reply,
            } => Some(SyncParts {
                bindings,
                channels: summaries.iter().map(|summary| &summary.channel).collect(),
                reply: *reply,
            }),
            Self::NamedSync {
                bindings,
                summaries,
                reply,
            } => Some(SyncParts {
                bindings,
                channels: summaries.iter().map(|summary| &summary.channel).collect(),
                reply: *reply,
            }),
            _ => None,
        }
    }

    /// Encodes the message as a datagram: the version byte, then the
    /// canonical encoding.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        self.to_bytes_as(WIRE_VERSION)
    }

    /// Encodes the message as a datagram of sync `version`, one that
    /// [`supports_wire_version`] accepts. A version before
    /// [`BARE_WIRE_VERSION`] leaves out the summaries' `bare` positions;
    /// every other message encodes as in sync 10.
    pub fn to_bytes_as(&self, version: u8) -> Result<Vec<u8>> {
        use crate::encoding::encode_frame;
        if !supports_wire_version(version) {
            return Err(Error::Encode(format!("unsupported wire version {version}")));
        }
        match self {
            Self::Sync {
                bindings,
                summaries,
                reply,
            } if version < BARE_WIRE_VERSION => encode_frame(
                &[version, v9::SYNC_TAG],
                &v9::Sync {
                    bindings: bindings.clone(),
                    summaries: summaries.iter().map(v9::Summary::from).collect(),
                    reply: *reply,
                },
            ),
            Self::Envelopes(batch) if version >= KEYLESS_WIRE_VERSION => encode_frame(
                &[version, keyless::ENVELOPES_TAG],
                &keyless::Batch::from(batch.as_slice()),
            ),
            Self::Sync {
                bindings,
                summaries,
                reply,
            } if version >= KEYLESS_WIRE_VERSION => encode_frame(
                &[version, v9::SYNC_TAG],
                &(
                    bindings,
                    summaries.iter().map(NamedSummary::from).collect::<Vec<_>>(),
                    reply,
                ),
            ),
            Self::NamedSync {
                bindings,
                summaries,
                reply,
            } if version >= KEYLESS_WIRE_VERSION => {
                encode_frame(&[version, v9::SYNC_TAG], &(bindings, summaries, reply))
            }
            Self::NamedSync { .. } => Err(Error::Encode(
                "named summaries need sync 11 or later".to_owned(),
            )),
            _ => encode_frame(&[version], self),
        }
    }

    /// Decodes a datagram of a version [`supports_wire_version`] accepts.
    /// A datagram of another version is refused, so a later format can be
    /// told apart from a malformed message. A batch of more than
    /// [`crate::limits::MAX_BATCH`] envelopes is refused; since sync 11, a
    /// batch of more than [`crate::limits::MAX_BATCH`] signatures to
    /// verify or [`crate::limits::MAX_BATCH_ENTRIES`] envelopes.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let wire = match bytes.split_first() {
            Some((&version, rest)) if supports_wire_version(version) => match rest {
                [v9::SYNC_TAG, fields @ ..] if version < BARE_WIRE_VERSION => {
                    decode_whole::<v9::Sync>(fields)?.into()
                }
                [keyless::ENVELOPES_TAG, fields @ ..] if version >= KEYLESS_WIRE_VERSION => {
                    Self::Envelopes(decode_whole::<keyless::Batch>(fields)?.envelopes()?)
                }
                [v9::SYNC_TAG, fields @ ..] if version >= KEYLESS_WIRE_VERSION => {
                    let (bindings, summaries, reply) = decode_whole(fields)?;
                    Self::NamedSync {
                        bindings,
                        summaries,
                        reply,
                    }
                }
                _ => decode_whole(rest)?,
            },
            Some(_) => return Err(Error::Invalid("unsupported wire version")),
            None => return Err(Error::Invalid("empty datagram")),
        };
        if let Self::Envelopes(batch) = &wire
            && bytes
                .first()
                .is_none_or(|version| *version < KEYLESS_WIRE_VERSION)
        {
            crate::encoding::check_max("envelope batch", crate::limits::MAX_BATCH, batch.len())?;
        }
        Ok(wire)
    }
}

/// Sync 11 form of [`Wire::Envelopes`]: each author's key once per batch,
/// and each payload as runs of bytes and references to the batch's keys:
/// its author's key, and in a key update each recipient's key that occurs
/// more than once in the batch. The receiver joins the runs again, so
/// payloads, IDs and signatures are unchanged.
mod keyless {
    use airc_crypto::{Digest, PublicKey, Signature};
    use serde::{Deserialize, Serialize};

    use crate::{Body, ChannelId, Envelope, Error, Result, RunProof, Signed};

    /// The postcard tag of [`super::Wire::Envelopes`]: its variant index.
    pub(super) const ENVELOPES_TAG: u8 = 1;

    /// Payloads at least this long are decoded to find the keys of a key
    /// update; shorter ones lose only their author's key.
    const KEY_UPDATE_BYTES: usize = 4 * 1024;

    /// Most bytes a batch's payloads may join to: a datagram's limit
    /// (`airc_net::MAX_DATAGRAM_BYTES`), which the full payloads had to fit,
    /// so that a few references cannot expand to more.
    const MAX_JOINED_BYTES: usize = 2 * 1024 * 1024;

    #[derive(Serialize, Deserialize)]
    pub(super) struct Batch {
        keys: Vec<PublicKey>,
        /// The signatures of the runs the batch's entries belong to, each
        /// once (ADR 0090).
        runs: Vec<Signature>,
        items: Vec<Item>,
    }

    /// What signs an item: its own signature, or its run proof without the
    /// run's signature, which [`Batch::runs`] holds.
    #[derive(Serialize, Deserialize)]
    enum Seal {
        Whole(Signature),
        Run {
            first: u64,
            count: u32,
            path: Vec<Digest>,
            run: u32,
        },
    }

    #[derive(Serialize, Deserialize)]
    struct Item {
        /// Index in [`Batch::keys`] of the author's key, cut from its place
        /// after the version and the channel, or `None` for a payload sent
        /// whole.
        author: Option<u32>,
        /// The payload without the keys cut from it.
        #[serde(with = "airc_crypto::bytes")]
        payload: Vec<u8>,
        /// Each other key cut: its position in the whole payload and its
        /// index in [`Batch::keys`], ascending by position.
        inserts: Vec<(u32, u32)>,
        seal: Seal,
    }

    /// Where the author's key lies in an envelope's payload, and the key:
    /// after the version and the channel.
    fn author_span(payload: &[u8]) -> Option<(usize, usize, PublicKey)> {
        let (_, rest) = postcard::take_from_bytes::<u8>(payload).ok()?;
        let (_, rest) = postcard::take_from_bytes::<ChannelId>(rest).ok()?;
        let start = payload.len() - rest.len();
        let (author, rest) = postcard::take_from_bytes::<PublicKey>(rest).ok()?;
        Some((start, payload.len() - rest.len(), author))
    }

    /// The spans of `payload` that encode keys, in order and apart: the
    /// author's, then each key update recipient's after it.
    fn key_spans(payload: &[u8]) -> Vec<(usize, usize, PublicKey)> {
        let Some(author) = author_span(payload) else {
            return Vec::new();
        };
        let mut from = author.1;
        let mut spans = vec![author];
        if payload.len() < KEY_UPDATE_BYTES {
            return spans;
        }
        let Ok(envelope) = crate::decode_strict::<Envelope>(payload) else {
            return spans;
        };
        let Body::Acl(op) = &envelope.body else {
            return spans;
        };
        for wrap in op.keys().map_or(&[][..], |update| &update.wraps) {
            // A recipient named by its fingerprint carries no key to cut.
            let Some(recipient) = wrap.recipient.key() else {
                continue;
            };
            let Ok(encoded) = crate::encode(recipient) else {
                continue;
            };
            // Wraps follow one another, so each recipient lies shortly
            // after the one before.
            if let Some(offset) = payload[from..]
                .windows(encoded.len())
                .position(|window| window == encoded)
            {
                let start = from + offset;
                from = start + encoded.len();
                spans.push((start, from, recipient.clone()));
            }
        }
        spans
    }

    impl From<&[Signed<Envelope>]> for Batch {
        fn from(envelopes: &[Signed<Envelope>]) -> Self {
            let spans: Vec<_> = envelopes
                .iter()
                .map(|signed| key_spans(signed.payload()))
                .collect();
            // An author's key is cut always; a recipient's only when the
            // batch holds it more than once, as it travels once anyway.
            let mut occurrences: std::collections::HashMap<&PublicKey, usize> =
                std::collections::HashMap::new();
            for (_, _, key) in spans.iter().flatten() {
                *occurrences.entry(key).or_default() += 1;
            }
            let mut keys: Vec<PublicKey> = Vec::new();
            let mut index_of = |key: &PublicKey| {
                let index = keys.iter().position(|held| held == key).unwrap_or_else(|| {
                    keys.push(key.clone());
                    keys.len() - 1
                });
                u32::try_from(index).ok()
            };
            let mut runs: Vec<Signature> = Vec::new();
            let mut seal = |signed: &Signed<Envelope>| {
                // A run proof is read only from an envelope of the run
                // version, whose payload begins with it.
                let proof = (signed.payload().first() == Some(&crate::RUN_ENVELOPE_VERSION))
                    .then(|| RunProof::decode(signed.signature()).ok())
                    .flatten();
                let Some(proof) = proof else {
                    return Seal::Whole(signed.signature().clone());
                };
                let index = runs
                    .iter()
                    .position(|held| *held == proof.signature)
                    .unwrap_or_else(|| {
                        runs.push(proof.signature.clone());
                        runs.len() - 1
                    });
                match u32::try_from(index) {
                    Ok(run) => Seal::Run {
                        first: proof.first,
                        count: proof.count,
                        path: proof.path,
                        run,
                    },
                    Err(_) => Seal::Whole(signed.signature().clone()),
                }
            };
            let items = envelopes
                .iter()
                .zip(&spans)
                .map(|(signed, spans)| {
                    let whole = signed.payload();
                    let mut author = None;
                    let mut payload = Vec::with_capacity(whole.len());
                    let mut inserts = Vec::new();
                    let mut at = 0;
                    for (number, (start, end, key)) in spans.iter().enumerate() {
                        if number > 0 && occurrences[key] < 2 {
                            continue;
                        }
                        let (Some(index), Ok(position)) = (index_of(key), u32::try_from(*start))
                        else {
                            continue;
                        };
                        if number == 0 {
                            author = Some(index);
                        } else {
                            inserts.push((position, index));
                        }
                        payload.extend_from_slice(&whole[at..*start]);
                        at = *end;
                    }
                    payload.extend_from_slice(&whole[at..]);
                    Item {
                        author,
                        payload,
                        inserts,
                        seal: seal(signed),
                    }
                })
                .collect();
            Self { keys, runs, items }
        }
    }

    impl Batch {
        /// The envelopes with their keys put back.
        pub(super) fn envelopes(self) -> Result<Vec<Signed<Envelope>>> {
            let invalid = || Error::Invalid("keyless envelope batch");
            crate::encoding::check_max(
                "envelope batch",
                crate::limits::MAX_BATCH_ENTRIES,
                self.items.len(),
            )?;
            let wholes = self
                .items
                .iter()
                .filter(|item| matches!(item.seal, Seal::Whole(_)))
                .count();
            crate::encoding::check_max(
                "envelope batch signatures",
                crate::limits::MAX_BATCH,
                wholes + self.runs.len(),
            )?;
            let keys = self
                .keys
                .iter()
                .map(crate::encode)
                .collect::<Result<Vec<_>>>()?;
            let mut joined = 0usize;
            self.items
                .into_iter()
                .map(|item| {
                    let mut cuts = Vec::with_capacity(item.inserts.len() + 1);
                    if let Some(index) = item.author {
                        let (_, rest) = postcard::take_from_bytes::<u8>(&item.payload)
                            .map_err(|_| invalid())?;
                        let (_, rest) =
                            postcard::take_from_bytes::<ChannelId>(rest).map_err(|_| invalid())?;
                        cuts.push((item.payload.len() - rest.len(), index));
                    }
                    cuts.extend(
                        item.inserts
                            .iter()
                            .map(|(position, index)| (*position as usize, *index)),
                    );
                    // Sized once: the cut payload and every key put back,
                    // each found before the bound below admits the join.
                    let size = cuts
                        .iter()
                        .try_fold(item.payload.len(), |size, (_, index)| {
                            keys.get(*index as usize).map(|key| size + key.len())
                        });
                    let mut whole = Vec::with_capacity(size.unwrap_or(0).min(MAX_JOINED_BYTES));
                    let mut from = 0;
                    for (position, index) in cuts {
                        let key = keys.get(index as usize).ok_or_else(invalid)?;
                        // Positions are in the whole payload, ascending.
                        let take = position
                            .checked_sub(whole.len())
                            .filter(|take| from + take <= item.payload.len())
                            .ok_or_else(invalid)?;
                        whole.extend_from_slice(&item.payload[from..from + take]);
                        from += take;
                        whole.extend_from_slice(key);
                        joined += take + key.len();
                        if joined > MAX_JOINED_BYTES {
                            return Err(invalid());
                        }
                    }
                    whole.extend_from_slice(&item.payload[from..]);
                    joined += item.payload.len() - from;
                    if joined > MAX_JOINED_BYTES {
                        return Err(invalid());
                    }
                    check_payload(&whole)?;
                    let signature = match item.seal {
                        Seal::Whole(signature) => signature,
                        Seal::Run {
                            first,
                            count,
                            path,
                            run,
                        } => RunProof {
                            first,
                            count,
                            path,
                            signature: self.runs.get(run as usize).ok_or_else(invalid)?.clone(),
                        }
                        .to_signature()?,
                    };
                    Ok(Signed::from_parts(whole, signature))
                })
                .collect()
        }
    }

    /// Refuses a joined payload longer than any envelope may be.
    /// An envelope's signed payload without its author's key, and the key:
    /// what storage that holds each key once keeps of the payload. `None`
    /// for bytes that do not begin as an envelope payload.
    pub fn cut_author(payload: &[u8]) -> Option<(Vec<u8>, PublicKey)> {
        let (start, end, author) = author_span(payload)?;
        Some(([&payload[..start], &payload[end..]].concat(), author))
    }

    /// [`cut_author`] without the key, which it does not decode: for a
    /// caller that holds the key already.
    pub fn cut_author_key(payload: &[u8]) -> Option<Vec<u8>> {
        let (_, rest) = postcard::take_from_bytes::<u8>(payload).ok()?;
        let (_, rest) = postcard::take_from_bytes::<ChannelId>(rest).ok()?;
        let start = payload.len() - rest.len();
        let (_, rest) = postcard::take_from_bytes::<airc_crypto::SuiteId>(rest).ok()?;
        let (_, rest) = postcard::take_from_bytes::<&[u8]>(rest).ok()?;
        let end = payload.len() - rest.len();
        Some([&payload[..start], &payload[end..]].concat())
    }

    /// The channel an envelope payload names, whole or cut by
    /// [`cut_author`]: its channel precedes the author's key.
    pub fn payload_channel(payload: &[u8]) -> Option<ChannelId> {
        let (_, rest) = postcard::take_from_bytes::<u8>(payload).ok()?;
        postcard::take_from_bytes::<ChannelId>(rest)
            .ok()
            .map(|(channel, _)| channel)
    }

    /// The payload [`cut_author`] cut, with `author`'s key put back: the
    /// signed bytes exactly.
    pub fn join_author(cut: &[u8], author: &PublicKey) -> Result<Vec<u8>> {
        let invalid = || Error::Invalid("payload without its author");
        let (_, rest) = postcard::take_from_bytes::<u8>(cut).map_err(|_| invalid())?;
        let (_, rest) = postcard::take_from_bytes::<ChannelId>(rest).map_err(|_| invalid())?;
        let at = cut.len() - rest.len();
        let key = crate::encode(author)?;
        let mut whole = Vec::with_capacity(cut.len() + key.len());
        whole.extend_from_slice(&cut[..at]);
        whole.extend_from_slice(&key);
        whole.extend_from_slice(&cut[at..]);
        check_payload(&whole)?;
        Ok(whole)
    }

    fn check_payload(payload: &[u8]) -> Result<()> {
        crate::encoding::check_max(
            "payload",
            <Envelope as crate::Signable>::MAX_PAYLOAD_BYTES,
            payload.len(),
        )
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn references_that_join_past_a_datagram_are_refused() {
            let key = PublicKey::new(airc_crypto::suites::Hybrid::ID, vec![7; 2049]);
            let encoded = crate::encode(&key).unwrap().len();
            let references = |count: usize| Batch {
                keys: vec![key.clone()],
                runs: Vec::new(),
                items: vec![Item {
                    author: None,
                    payload: Vec::new(),
                    inserts: (0..count)
                        .map(|n| (u32::try_from(n * encoded).unwrap(), 0))
                        .collect(),
                    seal: Seal::Whole(Signature::new(key.suite, vec![0; 8])),
                }],
            };
            // A few bytes per reference would otherwise expand to a key
            // each, past what the full payloads could have carried.
            assert!(
                references(MAX_JOINED_BYTES / encoded + 1)
                    .envelopes()
                    .is_err()
            );
            assert!(references(MAX_ENVELOPE_KEYS).envelopes().is_ok());
        }

        /// Keys a payload of a key update may hold, far below the bound.
        const MAX_ENVELOPE_KEYS: usize = 256;
    }
}

/// Sync 9 form of [`Wire::Sync`]: summaries without `bare`. Every other
/// message encodes as in sync 10, so only this variant has a mirror.
mod v9 {
    use serde::{Deserialize, Serialize};

    use crate::{ChannelId, MsgId, Signed, TransportBinding};

    /// The postcard tag of [`super::Wire::Sync`]: the varint of its variant
    /// index, 0.
    pub(super) const SYNC_TAG: u8 = 0;

    /// The fields of [`super::Wire::Sync`], after its tag.
    #[derive(Serialize, Deserialize)]
    pub(super) struct Sync {
        pub(super) bindings: Vec<Signed<TransportBinding>>,
        pub(super) summaries: Vec<Summary>,
        pub(super) reply: bool,
    }

    impl From<Sync> for super::Wire {
        fn from(sync: Sync) -> Self {
            Self::Sync {
                bindings: sync.bindings,
                summaries: sync.summaries.into_iter().map(Into::into).collect(),
                reply: sync.reply,
            }
        }
    }

    /// [`super::Summary`] without its last field, `bare`.
    #[derive(Serialize, Deserialize)]
    pub(super) struct Summary {
        channel: ChannelId,
        have: Vec<super::AuthorLog>,
        forks: std::collections::BTreeMap<airc_crypto::PublicKey, u64>,
        subscribed: std::collections::BTreeSet<MsgId>,
        retain_since_ms: Option<u64>,
        retain_from_ms: Option<u64>,
        window: super::LogWindow,
        main: bool,
    }

    impl From<&super::Summary> for Summary {
        fn from(summary: &super::Summary) -> Self {
            Self {
                channel: summary.channel.clone(),
                have: summary.have.clone(),
                forks: summary.forks.clone(),
                subscribed: summary.subscribed.clone(),
                retain_since_ms: summary.retain_since_ms,
                retain_from_ms: summary.retain_from_ms,
                window: summary.window.clone(),
                main: summary.main,
            }
        }
    }

    impl From<Summary> for super::Summary {
        fn from(summary: Summary) -> Self {
            Self {
                channel: summary.channel,
                have: summary.have,
                forks: summary.forks,
                subscribed: summary.subscribed,
                retain_since_ms: summary.retain_since_ms,
                retain_from_ms: summary.retain_from_ms,
                window: summary.window,
                main: summary.main,
                bare: Vec::new(),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_names_the_positions_it_contains() {
        let key = |byte: u8| airc_crypto::PublicKey::new(airc_crypto::SuiteId(1), vec![byte; 32]);
        let window = LogWindow {
            after: Some((key(2), 5)),
            through: Some((key(4), 9)),
        };
        for (author, expected) in [
            (key(1), None),
            (key(2), Some((6, u64::MAX))),
            (key(3), Some((0, u64::MAX))),
            (key(4), Some((0, 9))),
            (key(5), None),
        ] {
            assert_eq!(window.positions(&author), expected);
            if let Some((first, last)) = expected {
                assert!(window.contains(&author, first) && window.contains(&author, last));
                assert!(first == 0 || !window.contains(&author, first - 1));
            }
        }
        assert_eq!(LogWindow::default().positions(&key(1)), Some((0, u64::MAX)));
    }

    #[test]
    fn the_sync_9_mirror_follows_the_sync_tag() {
        let channel = crate::ChannelId::Group(airc_crypto::Digest::new(
            airc_crypto::SuiteId(1),
            vec![0; 32],
        ));
        let sync = Wire::Sync {
            bindings: Vec::new(),
            summaries: vec![Summary::empty(channel)],
            reply: true,
        };
        let current = sync.to_bytes().unwrap();
        let old = sync.to_bytes_as(MIN_WIRE_VERSION).unwrap();
        assert_eq!(current[1], v9::SYNC_TAG);
        // The summary's empty `bare` is the byte before `reply`, the last.
        let bare = current.len() - 2;
        assert_eq!(old[1..], [&current[1..bare], &current[bare + 1..]].concat());
    }

    #[test]
    fn peer_release_is_bounded_and_outside_the_sync_codec() {
        let bytes = PeerRelease::current_frame();
        let release = PeerRelease::from_bytes(&bytes).unwrap();
        assert_eq!(release.version, crate::RELEASE_VERSION);
        assert_eq!(release.sync, WIRE_VERSION);
        assert_eq!(release.envelope, crate::MAX_ENVELOPE_VERSION);
        assert!(Wire::from_bytes(&bytes).is_err());
        assert!(VersionNotice::from_bytes(&bytes).is_none());

        for bytes in [
            &b"\0AIRC\x03\x02\x08\x11a"[..],
            b"\0AIRC\x03\x01\x00\x11a",
            b"\0AIRC\x03\x01\x08\x00a",
            b"\0AIRC\x03\x01\x08\x11",
            b"\0AIRC\x03\x01\x08\x11a\n",
        ] {
            assert!(PeerRelease::from_bytes(bytes).is_none());
        }
        let mut long = PeerRelease::current_frame();
        long.extend([b'a'; PeerRelease::MAX_VERSION_BYTES]);
        assert!(PeerRelease::from_bytes(&long).is_none());
    }

    /// The frame carries the manifest version and no source commit, in the
    /// layout earlier builds read: a frame with a commit, as they sent it,
    /// still parses.
    #[test]
    fn peer_release_carries_no_source_commit() {
        let bytes = PeerRelease::current_frame();
        let prefix = b"\0AIRC\x03\x01";
        let mut expected = prefix.to_vec();
        expected.extend([WIRE_VERSION, crate::MAX_ENVELOPE_VERSION]);
        expected.extend_from_slice(env!("CARGO_PKG_VERSION").as_bytes());
        assert_eq!(bytes, expected);
        let version = std::str::from_utf8(&bytes[prefix.len() + 2..]).unwrap();
        assert!(
            !version.contains("+g") && !version.contains(".g"),
            "{version}"
        );
        assert!(!version.contains("dirty"), "{version}");

        let mut earlier = prefix.to_vec();
        earlier.extend([9, 21]);
        earlier.extend_from_slice(b"0.1.0+g0123456789ab.dirty");
        let release = PeerRelease::from_bytes(&earlier).unwrap();
        assert_eq!(
            (release.version.as_str(), release.sync, release.envelope),
            ("0.1.0+g0123456789ab.dirty", 9, 21)
        );
    }

    #[test]
    fn version_notice_keeps_a_fixed_frame_outside_the_wire_codec() {
        let frozen = *b"\0AIRC\x01\x07";
        let notice = VersionNotice(std::num::NonZeroU8::new(7).unwrap());
        assert_eq!(notice.to_bytes(), frozen);
        assert_eq!(VersionNotice::from_bytes(&frozen), Some(notice));
        assert!(Wire::from_bytes(&frozen).is_err());
        for invalid in [
            &b"\0AIRC\x01"[..],
            b"\0AIRC\x01\0",
            b"\0AIRC\x01\x07x",
            b"\0AIRC\x02\x07",
        ] {
            assert_eq!(VersionNotice::from_bytes(invalid), None);
        }
    }
}
