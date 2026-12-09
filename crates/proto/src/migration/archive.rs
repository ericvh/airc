//! History archives: source epoch keys sealed to one KEM key, with the
//! source envelopes that check them.
//!
//! An archive is the trusted local alternative to history keys from a peer.
//! A daemon exports the epoch keys one identity holds; a recovered owner's
//! daemon imports them and installs each key only once it opens a held
//! source envelope of its epoch. The keys are sealed; the envelopes are the
//! signed source entries as any replica or mailbox holds them.
//!
//! Version 1 is one file, [`HistoryArchive`]. Version 2 is a
//! [`HistoryManifest`] with the sealed keys and the commitments of ordered
//! [`HistoryArchivePart`]s, which carry the envelopes: an archive larger
//! than one local API request travels in parts, each checked on its own.

use airc_crypto::{Entropy, KemCiphertext, KemPublicKey, KemSecretKey, Registry};
use serde::{Deserialize, Serialize};

use super::validate_digest;
use crate::encoding::{Detached, check_max, encode, take, take_seq};
use crate::keys::{open_once, seal_once};
use crate::{ChannelId, Envelope, EpochKeys, Error, MsgId, Result, Signed, limits};

mod parts;

pub use parts::{HistoryArchivePart, HistoryManifest};

/// The format version of an archive file: 1 for a [`HistoryArchive`], 2
/// for a [`HistoryManifest`]. `None` for an empty input.
pub fn history_archive_version(bytes: &[u8]) -> Option<u8> {
    bytes.first().copied()
}

const VERSION: u8 = 1;
const CODEC: Detached = Detached {
    what: "history archive bytes",
    version: VERSION,
    max: limits::MAX_HISTORY_ARCHIVE_BYTES,
    unsupported: "unsupported history archive version",
};
/// Derivation context of the key that seals an archive's epoch keys.
const KEY_CONTEXT: &str = "airc history archive v1";

#[derive(Serialize, Deserialize)]
struct Header {
    source: ChannelId,
    recipient: KemPublicKey,
    encapsulation: KemCiphertext,
    #[serde(with = "airc_crypto::bytes")]
    keys: Vec<u8>,
}

/// Epoch keys of one source channel sealed to a recipient KEM key, and the
/// source envelopes needed to check them. See `docs/succession.md`,
/// "History archive".
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct HistoryArchive {
    source: ChannelId,
    recipient: KemPublicKey,
    encapsulation: KemCiphertext,
    keys: Vec<u8>,
    envelopes: Vec<Signed<Envelope>>,
}

impl HistoryArchive {
    /// Seals `keys`, strictly ascending by epoch, to `recipient`, in its
    /// suite, beside `envelopes` of `source`.
    pub fn seal(
        source: ChannelId,
        recipient: &KemPublicKey,
        keys: &[(MsgId, EpochKeys)],
        envelopes: Vec<Signed<Envelope>>,
        registry: &Registry,
        entropy: &mut dyn Entropy,
    ) -> Result<Self> {
        validate_keys(&source, keys, registry)?;
        let suite = registry.get(recipient.suite)?;
        suite.validate_kem_key(recipient)?;
        let aad = associated(&source, recipient)?;
        let (encapsulation, sealed) = seal_once(
            suite,
            KEY_CONTEXT,
            recipient,
            &aad,
            &encode(&keys)?,
            entropy,
        )?;
        let archive = Self {
            source,
            recipient: recipient.clone(),
            encapsulation,
            keys: sealed,
            envelopes,
        };
        archive.validate_envelopes(registry)?;
        CODEC.check_size(&archive.encoded())?;
        Ok(archive)
    }

    /// The source channel whose epochs the archive holds keys of.
    pub fn source(&self) -> &ChannelId {
        &self.source
    }

    /// The KEM key the epoch keys are sealed to.
    pub fn recipient(&self) -> &KemPublicKey {
        &self.recipient
    }

    /// The signed source envelopes, each verified when decoded.
    pub fn envelopes(&self) -> &[Signed<Envelope>] {
        &self.envelopes
    }

    /// Opens the epoch keys with the recipient's KEM secret key. They are
    /// not yet checked against any envelope.
    pub fn open_keys(
        &self,
        secret: &KemSecretKey,
        registry: &Registry,
    ) -> Result<Vec<(MsgId, EpochKeys)>> {
        let suite = registry.get(self.recipient.suite)?;
        let aad = associated(&self.source, &self.recipient)?;
        let plaintext = open_once(
            suite,
            KEY_CONTEXT,
            secret,
            &self.encapsulation,
            &aad,
            &self.keys,
        )?;
        decode_keys(&self.source, &plaintext, registry)
    }

    /// Encodes the archive behind its version byte.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        CODEC.encode(&self.encoded())
    }

    /// Decodes an archive of this version within the size bound, and checks
    /// that every envelope is signed by its author and belongs to the
    /// source.
    pub fn from_bytes(bytes: &[u8], registry: &Registry) -> Result<Self> {
        let payload = CODEC.payload(bytes)?;
        let ((header, count), rest): ((Header, usize), _) = take(payload)?;
        check_max(
            "history archive envelopes",
            limits::MAX_HISTORY_ARCHIVE_ENVELOPES,
            count,
        )?;
        let (envelopes, rest) = take_seq(rest, count)?;
        let archive = Self {
            source: header.source,
            recipient: header.recipient,
            encapsulation: header.encapsulation,
            keys: header.keys,
            envelopes,
        };
        CODEC.finish(&archive.encoded(), rest, bytes)?;
        validate_digest(archive.source.digest(), registry)?;
        let suite = registry.get(archive.recipient.suite)?;
        suite.validate_kem_key(&archive.recipient)?;
        if archive.encapsulation.suite != archive.recipient.suite {
            return Err(Error::Invalid(
                "history archive encapsulation uses another suite",
            ));
        }
        archive.validate_envelopes(registry)?;
        Ok(archive)
    }

    fn encoded(&self) -> (HeaderRef<'_>, &[Signed<Envelope>]) {
        (
            HeaderRef {
                source: &self.source,
                recipient: &self.recipient,
                encapsulation: &self.encapsulation,
                keys: &self.keys,
            },
            &self.envelopes,
        )
    }

    fn validate_envelopes(&self, registry: &Registry) -> Result<()> {
        check_max(
            "history archive envelopes",
            limits::MAX_HISTORY_ARCHIVE_ENVELOPES,
            self.envelopes.len(),
        )?;
        for signed in &self.envelopes {
            if Envelope::open(signed, registry)?.envelope.channel != self.source {
                return Err(Error::Invalid(
                    "history archive envelope belongs to another channel",
                ));
            }
        }
        Ok(())
    }
}

/// The borrowed form of [`Header`], with the same encoding.
#[derive(Serialize)]
struct HeaderRef<'a> {
    source: &'a ChannelId,
    recipient: &'a KemPublicKey,
    encapsulation: &'a KemCiphertext,
    #[serde(with = "airc_crypto::bytes")]
    keys: &'a Vec<u8>,
}

/// What the sealed keys are bound to: the format version, the source, and
/// the recipient.
fn associated(source: &ChannelId, recipient: &KemPublicKey) -> Result<Vec<u8>> {
    encode(&(VERSION, source, recipient))
}

/// Decodes the canonical list of epoch keys an archive sealed, and checks
/// it against the source.
fn decode_keys(
    source: &ChannelId,
    plaintext: &[u8],
    registry: &Registry,
) -> Result<Vec<(MsgId, EpochKeys)>> {
    let (count, rest): (usize, _) = take(plaintext)?;
    check_max(
        "history archive epochs",
        limits::MAX_HISTORY_ARCHIVE_EPOCHS,
        count,
    )?;
    let (keys, rest): (Vec<(MsgId, EpochKeys)>, _) = take_seq(rest, count)?;
    if !rest.is_empty() || encode(&keys)? != plaintext {
        return Err(Error::Invalid("history archive keys are not canonical"));
    }
    validate_keys(source, &keys, registry)?;
    Ok(keys)
}

fn validate_keys(
    source: &ChannelId,
    keys: &[(MsgId, EpochKeys)],
    registry: &Registry,
) -> Result<()> {
    check_max(
        "history archive epochs",
        limits::MAX_HISTORY_ARCHIVE_EPOCHS,
        keys.len(),
    )?;
    if !keys.is_sorted_by(|a, b| a.0 < b.0) {
        return Err(Error::Invalid(
            "history archive epochs are not strictly ascending",
        ));
    }
    let len = registry.get(source.suite())?.aead_key_len();
    for (epoch, held) in keys {
        if epoch.0.suite != source.suite()
            || held.control.len() != len
            || held
                .content
                .as_ref()
                .is_some_and(|content| content.len() != len)
        {
            return Err(Error::Invalid(
                "history archive key does not fit the source suite",
            ));
        }
    }
    Ok(())
}
