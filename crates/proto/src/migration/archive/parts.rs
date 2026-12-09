//! Version 2 of a history archive: a manifest with the sealed epoch keys
//! and the commitments of ordered parts, which carry the source envelopes.
//! Each part fits one local API request and is checked against its
//! commitment on its own, so an import can stop and resume and report the
//! parts it still lacks. See `docs/succession.md`, "Multi-part archives".

use airc_crypto::{Digest, Entropy, KemCiphertext, KemPublicKey, KemSecretKey, Registry};
use serde::{Deserialize, Serialize};

use super::super::{MigrationId, validate_digest};
use super::{decode_keys, validate_keys};
use crate::encoding::{Detached, check_max, domain_hash, encode, take, take_seq};
use crate::keys::{open_once, seal_once};
use crate::{ChannelId, Envelope, EpochKeys, Error, MsgId, Result, Signed, limits};

const MANIFEST_VERSION: u8 = 2;
const MANIFEST: Detached = Detached {
    what: "history archive manifest bytes",
    version: MANIFEST_VERSION,
    max: limits::MAX_HISTORY_ARCHIVE_PART_BYTES,
    unsupported: "unsupported history archive version",
};
const PART: Detached = Detached {
    what: "history archive part bytes",
    version: 1,
    max: limits::MAX_HISTORY_ARCHIVE_PART_BYTES,
    unsupported: "unsupported history archive part version",
};
/// Derivation context of the key that seals a manifest's epoch keys.
const KEY_CONTEXT: &str = "airc history archive v2";
/// Domain of a part's commitment in its manifest.
const PART_DOMAIN: &str = "airc/history-archive-part/v1";

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
struct Header {
    source: ChannelId,
    boundary: Option<MigrationId>,
    recipient: KemPublicKey,
    encapsulation: KemCiphertext,
    #[serde(with = "airc_crypto::bytes")]
    keys: Vec<u8>,
    total: u64,
}

/// Version 2 of a history archive: the epoch keys of one source channel
/// sealed to a recipient KEM key, and the commitments of the ordered parts
/// that carry the source envelopes. The sealing binds the source, the
/// recovery boundary, the recipient, the total size of the parts, and every
/// commitment, in that order.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct HistoryManifest {
    header: Header,
    parts: Vec<Digest>,
}

impl HistoryManifest {
    /// Seals `keys`, strictly ascending by epoch, to `recipient`, with the
    /// commitments of `parts`, the encoded parts in order. `boundary` is
    /// the cutover of `source` the exporter applied, if any.
    pub fn seal(
        source: ChannelId,
        boundary: Option<MigrationId>,
        recipient: &KemPublicKey,
        keys: &[(MsgId, EpochKeys)],
        parts: &[Vec<u8>],
        registry: &Registry,
        entropy: &mut dyn Entropy,
    ) -> Result<Self> {
        validate_keys(&source, keys, registry)?;
        check_parts(parts.len())?;
        let total = parts.iter().map(|part| part.len() as u64).sum();
        check_total(total)?;
        let commitments = parts
            .iter()
            .map(|part| part_commitment(&source, part, registry))
            .collect::<Result<Vec<_>>>()?;
        let suite = registry.get(recipient.suite)?;
        suite.validate_kem_key(recipient)?;
        let aad = associated(&source, boundary.as_ref(), recipient, total, &commitments)?;
        let (encapsulation, sealed) = seal_once(
            suite,
            KEY_CONTEXT,
            recipient,
            &aad,
            &encode(&keys)?,
            entropy,
        )?;
        let manifest = Self {
            header: Header {
                source,
                boundary,
                recipient: recipient.clone(),
                encapsulation,
                keys: sealed,
                total,
            },
            parts: commitments,
        };
        MANIFEST.check_size(&manifest.encoded())?;
        Ok(manifest)
    }

    /// The source channel whose epochs the archive holds keys of.
    pub fn source(&self) -> &ChannelId {
        &self.header.source
    }

    /// The cutover of the source the exporter had applied, if any.
    pub fn boundary(&self) -> Option<&MigrationId> {
        self.header.boundary.as_ref()
    }

    /// The KEM key the epoch keys are sealed to.
    pub fn recipient(&self) -> &KemPublicKey {
        &self.header.recipient
    }

    /// The byte length of all parts together.
    pub fn total(&self) -> u64 {
        self.header.total
    }

    /// The commitments of the parts, in order.
    pub fn parts(&self) -> &[Digest] {
        &self.parts
    }

    /// Opens the epoch keys with the recipient's KEM secret key. Opening
    /// authenticates every field of the manifest to that key; the keys are
    /// not yet checked against any envelope.
    pub fn open_keys(
        &self,
        secret: &KemSecretKey,
        registry: &Registry,
    ) -> Result<Vec<(MsgId, EpochKeys)>> {
        let header = &self.header;
        let suite = registry.get(header.recipient.suite)?;
        let aad = associated(
            &header.source,
            header.boundary.as_ref(),
            &header.recipient,
            header.total,
            &self.parts,
        )?;
        let plaintext = open_once(
            suite,
            KEY_CONTEXT,
            secret,
            &header.encapsulation,
            &aad,
            &header.keys,
        )?;
        decode_keys(&header.source, &plaintext, registry)
    }

    /// Whether this manifest commits to `part`, whose encoding has the
    /// commitment `commitment` ([`HistoryArchivePart::commitment`]), at the
    /// part's index.
    pub fn commits_to(&self, part: &HistoryArchivePart, commitment: &Digest) -> bool {
        part.source == self.header.source && self.parts.get(part.index()) == Some(commitment)
    }

    /// Decodes the encoded part `bytes` and checks it against the
    /// commitment at its index.
    pub fn check_part(&self, bytes: &[u8], registry: &Registry) -> Result<HistoryArchivePart> {
        let part = HistoryArchivePart::from_bytes(bytes, registry)?;
        let expected = self.parts.get(part.index()).ok_or(Error::Invalid(
            "history archive part is outside its manifest",
        ))?;
        if part.source != self.header.source
            || part_commitment(&self.header.source, bytes, registry)? != *expected
        {
            return Err(Error::Invalid(
                "history archive part does not match its manifest",
            ));
        }
        Ok(part)
    }

    /// Encodes the manifest behind its version byte.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        MANIFEST.encode(&self.encoded())
    }

    /// Decodes a manifest of this version within the size bound, bounding
    /// the part count before reading the commitments.
    pub fn from_bytes(bytes: &[u8], registry: &Registry) -> Result<Self> {
        let payload = MANIFEST.payload(bytes)?;
        let ((header, count), rest): ((Header, usize), _) = take(payload)?;
        check_parts(count)?;
        let (parts, rest) = take_seq(rest, count)?;
        let manifest = Self { header, parts };
        MANIFEST.finish(&manifest.encoded(), rest, bytes)?;
        let header = &manifest.header;
        validate_digest(header.source.digest(), registry)?;
        if let Some(boundary) = &header.boundary {
            boundary.validate_source(&header.source, registry)?;
        }
        registry
            .get(header.recipient.suite)?
            .validate_kem_key(&header.recipient)?;
        if header.encapsulation.suite != header.recipient.suite {
            return Err(Error::Invalid(
                "history archive encapsulation uses another suite",
            ));
        }
        check_total(header.total)?;
        for part in &manifest.parts {
            if part.suite != header.source.suite() {
                return Err(Error::Invalid(
                    "history archive part commitment uses another suite",
                ));
            }
            validate_digest(part, registry)?;
        }
        Ok(manifest)
    }

    fn encoded(&self) -> (&Header, &[Digest]) {
        (&self.header, &self.parts)
    }
}

/// One part of a multi-part history archive: signed source envelopes, as
/// replicas and mailboxes hold them. Its manifest commits to its bytes.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct HistoryArchivePart {
    source: ChannelId,
    index: u16,
    envelopes: Vec<Signed<Envelope>>,
}

impl HistoryArchivePart {
    /// Splits `envelopes` of `source`, in order, into parts of at most
    /// `part_bytes` each, which is held within the bounds of a part. An
    /// envelope larger than `part_bytes` takes a part of its own.
    pub fn split(
        source: &ChannelId,
        envelopes: Vec<Signed<Envelope>>,
        part_bytes: usize,
        registry: &Registry,
    ) -> Result<Vec<Self>> {
        let limit = part_bytes.clamp(
            limits::MIN_HISTORY_ARCHIVE_PART_BYTES,
            limits::MAX_HISTORY_ARCHIVE_PART_BYTES,
        );
        // The version byte, the source, the index, and the count.
        let overhead = 1 + encode(&(source, u16::MAX, usize::MAX))?.len();
        let mut parts: Vec<Self> = Vec::new();
        let mut size = overhead;
        for signed in envelopes {
            if Envelope::open(&signed, registry)?.envelope.channel != *source {
                return Err(Error::Invalid(
                    "history archive envelope belongs to another channel",
                ));
            }
            let length = postcard::experimental::serialized_size(&signed)
                .map_err(|error| Error::Encode(error.to_string()))?;
            let full = parts.last().is_none_or(|part| {
                size + length > limit
                    || part.envelopes.len() >= limits::MAX_HISTORY_ARCHIVE_ENVELOPES
            });
            if full {
                check_parts(parts.len() + 1)?;
                parts.push(Self {
                    source: source.clone(),
                    index: u16::try_from(parts.len()).expect("bounded part count"),
                    envelopes: Vec::new(),
                });
                size = overhead;
            }
            size += length;
            if let Some(part) = parts.last_mut() {
                part.envelopes.push(signed);
            }
        }
        if parts.is_empty() {
            parts.push(Self {
                source: source.clone(),
                index: 0,
                envelopes: Vec::new(),
            });
        }
        for part in &parts {
            PART.check_size(&part.encoded())?;
        }
        Ok(parts)
    }

    /// The source channel.
    pub fn source(&self) -> &ChannelId {
        &self.source
    }

    /// The commitment a manifest holds for the encoded part `bytes` of
    /// `source`.
    pub fn commitment(source: &ChannelId, bytes: &[u8], registry: &Registry) -> Result<Digest> {
        part_commitment(source, bytes, registry)
    }

    /// The part's position in its manifest.
    pub fn index(&self) -> usize {
        usize::from(self.index)
    }

    /// The signed source envelopes, each verified when decoded.
    pub fn envelopes(&self) -> &[Signed<Envelope>] {
        &self.envelopes
    }

    /// Encodes the part behind its version byte.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        PART.encode(&self.encoded())
    }

    /// Decodes a part within the size bound, and checks that every envelope
    /// is signed by its author and belongs to the source.
    pub fn from_bytes(bytes: &[u8], registry: &Registry) -> Result<Self> {
        let payload = PART.payload(bytes)?;
        let (((source, index), count), rest): (((ChannelId, u16), usize), _) = take(payload)?;
        check_max(
            "history archive envelopes",
            limits::MAX_HISTORY_ARCHIVE_ENVELOPES,
            count,
        )?;
        let (envelopes, rest) = take_seq(rest, count)?;
        let part = Self {
            source,
            index,
            envelopes,
        };
        PART.finish(&part.encoded(), rest, bytes)?;
        validate_digest(part.source.digest(), registry)?;
        check_parts(part.index() + 1)?;
        for signed in &part.envelopes {
            if Envelope::open(signed, registry)?.envelope.channel != part.source {
                return Err(Error::Invalid(
                    "history archive envelope belongs to another channel",
                ));
            }
        }
        Ok(part)
    }

    fn encoded(&self) -> ((&ChannelId, u16), &[Signed<Envelope>]) {
        ((&self.source, self.index), &self.envelopes)
    }
}

/// The commitment a manifest holds for the encoded part `bytes`.
fn part_commitment(source: &ChannelId, bytes: &[u8], registry: &Registry) -> Result<Digest> {
    domain_hash(registry, source.suite(), PART_DOMAIN, bytes)
}

/// What a manifest's sealed keys are bound to.
fn associated(
    source: &ChannelId,
    boundary: Option<&MigrationId>,
    recipient: &KemPublicKey,
    total: u64,
    parts: &[Digest],
) -> Result<Vec<u8>> {
    encode(&(MANIFEST_VERSION, source, boundary, recipient, total, parts))
}

fn check_parts(count: usize) -> Result<()> {
    if count == 0 {
        return Err(Error::Invalid("a history archive manifest needs a part"));
    }
    check_max(
        "history archive parts",
        limits::MAX_HISTORY_ARCHIVE_PARTS,
        count,
    )
}

fn check_total(total: u64) -> Result<()> {
    if total > limits::MAX_HISTORY_ARCHIVE_TOTAL_BYTES {
        return Err(Error::Invalid("history archive parts exceed 256 MiB"));
    }
    Ok(())
}
