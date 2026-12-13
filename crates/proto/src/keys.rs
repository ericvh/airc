//! Channel keys: epochs, wraps, and sealed bodies.
//!
//! Read access is possession of an epoch key. An epoch is created by a
//! membership operation that carries a fresh [`KeyUpdate`], and is identified
//! by that operation's envelope ID. See `docs/crypto.md`, "Read access".

use core::fmt;

use airc_crypto::{
    Digest, Entropy, KemCiphertext, KemPublicKey, KemSecretKey, PublicKey, Registry, Suite,
    SuiteId, SymmetricKey,
};
use serde::{Deserialize, Serialize};

use crate::encoding::{check_max, decode_strict, domain_hash, encode};
use crate::{Body, ChannelId, Error, MsgId, Result, limits};

const WRAP_CONTEXT: &str = "airc key wrap v1";
const ENTRY_CONTEXT: &str = "airc entry key v1";

/// Key chain of a channel.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
pub enum Chain {
    /// Protects control entries. Held in full by every member and observer.
    Control,
    /// Protects conversation and task entries. Held according to history
    /// access.
    Content,
}

/// Keys of one epoch, as held by one identity.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EpochKeys {
    /// Control-chain key.
    #[serde(with = "airc_crypto::bytes")]
    pub control: Vec<u8>,
    /// Content-chain key. Absent for an identity without access to the
    /// epoch's content.
    #[serde(with = "airc_crypto::bytes::option")]
    pub content: Option<Vec<u8>>,
    #[serde(skip)]
    derived: DerivedKeys,
}

/// Most entry keys an epoch keeps derived: one per chain and author.
const MAX_DERIVED_KEYS: usize = 1_024;

/// The entry keys derived from an epoch's chain keys, by chain and author.
/// An entry key depends on nothing else, so an author's entries derive it
/// once instead of hashing the author's key, up to 2 KB, for each entry
/// (ADR 0089). Not part of the keys' value: equal keys are equal whatever
/// they have derived, and clones share what they derive.
#[derive(Clone, Default)]
struct DerivedKeys(
    std::sync::Arc<std::sync::Mutex<std::collections::BTreeMap<(Chain, PublicKey), SymmetricKey>>>,
);

impl PartialEq for DerivedKeys {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for DerivedKeys {}

impl fmt::Debug for EpochKeys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "EpochKeys(content: {})", self.content.is_some())
    }
}

impl EpochKeys {
    /// Generates the keys of a new epoch.
    pub fn generate(
        suite: SuiteId,
        registry: &Registry,
        entropy: &mut dyn Entropy,
    ) -> Result<Self> {
        let len = registry.get(suite)?.aead_key_len();
        let mut control = vec![0u8; len];
        let mut content = vec![0u8; len];
        entropy.fill(&mut control)?;
        entropy.fill(&mut content)?;
        Ok(Self::new(control, Some(content)))
    }

    /// Keys of an epoch: its control key, and its content key if held.
    pub fn new(control: Vec<u8>, content: Option<Vec<u8>>) -> Self {
        Self {
            control,
            content,
            derived: DerivedKeys::default(),
        }
    }

    /// The key of `author`'s entries on `chain`, derived once by `derive`.
    fn entry_key(
        &self,
        chain: Chain,
        author: &PublicKey,
        derive: impl FnOnce() -> Result<SymmetricKey>,
    ) -> Result<SymmetricKey> {
        let lock = || {
            self.derived
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
        };
        if let Some(key) = lock().get(&(chain, author.clone())) {
            return Ok(key.clone());
        }
        let key = derive()?;
        let mut derived = lock();
        if derived.len() >= MAX_DERIVED_KEYS {
            derived.clear();
        }
        derived.insert((chain, author.clone()), key.clone());
        Ok(key)
    }

    /// Key of `chain`, if held.
    pub fn key(&self, chain: Chain) -> Option<&[u8]> {
        match chain {
            Chain::Control => Some(&self.control),
            Chain::Content => self.content.as_deref(),
        }
    }

    /// The same epoch without its content key.
    pub fn control_only(&self) -> Self {
        Self::new(self.control.clone(), None)
    }
}

/// Keys delivered to one recipient by one operation.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct KeyBundle {
    /// Keys of the epoch the operation creates, if it creates one.
    pub fresh: Option<EpochKeys>,
    /// Keys of earlier epochs, by the ID of the operation that created each.
    pub earlier: Vec<(MsgId, EpochKeys)>,
}

/// A [`KeyBundle`] encrypted to one recipient's KEM key.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Wrap {
    /// Identity the bundle is for.
    pub recipient: PublicKey,
    /// KEM encapsulation for the recipient.
    pub encapsulation: KemCiphertext,
    /// The encrypted bundle.
    #[serde(with = "airc_crypto::bytes")]
    pub ciphertext: Vec<u8>,
}

/// Key delivery carried by a membership operation.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct KeyUpdate {
    /// Whether the operation creates an epoch. Its recipients are then
    /// exactly the recipients of `wraps`.
    pub fresh: bool,
    /// One wrap per recipient, strictly ascending by recipient.
    pub wraps: Vec<Wrap>,
}

impl KeyUpdate {
    /// Recipients, ascending.
    pub fn recipients(&self) -> impl Iterator<Item = &PublicKey> {
        self.wraps.iter().map(|wrap| &wrap.recipient)
    }

    pub(crate) fn validate(&self, suite: SuiteId) -> Result<()> {
        check_max("wraps", limits::MAX_WRAPS, self.wraps.len())?;
        if !self.wraps.is_sorted_by(|a, b| a.recipient < b.recipient) {
            return Err(Error::Invalid("wraps are not strictly ascending"));
        }
        if self
            .wraps
            .iter()
            .any(|w| w.recipient.suite != suite || w.encapsulation.suite != suite)
        {
            return Err(Error::Invalid("wrap uses another suite"));
        }
        if self.fresh && self.wraps.is_empty() {
            return Err(Error::Invalid("fresh epoch without recipients"));
        }
        Ok(())
    }
}

/// Log position of the entry that carries a wrap or a sealed body. Bound
/// into every ciphertext so that it cannot be replayed elsewhere.
#[derive(Clone, Copy, Debug)]
pub struct Slot<'a> {
    /// Channel of the entry.
    pub channel: &'a ChannelId,
    /// Author of the entry.
    pub author: &'a PublicKey,
    /// Position in the author's log.
    pub seq: u64,
}

fn symmetric(suite: SuiteId, bytes: &[u8]) -> SymmetricKey {
    SymmetricKey::new(suite, bytes.to_vec())
}

impl Wrap {
    /// Encrypts `bundle` to `kem`, the KEM key of `recipient`.
    pub fn seal(
        slot: Slot<'_>,
        recipient: &PublicKey,
        kem: &KemPublicKey,
        bundle: &KeyBundle,
        registry: &Registry,
        entropy: &mut dyn Entropy,
    ) -> Result<Self> {
        let suite = registry.get(slot.channel.suite())?;
        let aad = encode(&(slot.channel, slot.author, slot.seq, recipient))?;
        let (encapsulation, ciphertext) =
            seal_once(suite, WRAP_CONTEXT, kem, &aad, &encode(bundle)?, entropy)?;
        Ok(Self {
            recipient: recipient.clone(),
            encapsulation,
            ciphertext,
        })
    }

    /// Decrypts the bundle with the recipient's KEM secret key.
    pub fn open(
        &self,
        slot: Slot<'_>,
        secret: &KemSecretKey,
        registry: &Registry,
    ) -> Result<KeyBundle> {
        let suite = registry.get(slot.channel.suite())?;
        let aad = encode(&(slot.channel, slot.author, slot.seq, &self.recipient))?;
        decode_strict(&open_once(
            suite,
            WRAP_CONTEXT,
            secret,
            &self.encapsulation,
            &aad,
            &self.ciphertext,
        )?)
    }
}

/// Seals `plaintext` to `recipient` under a fresh encapsulation in `suite`,
/// authenticating `aad`: the AEAD key is derived under `context` from the
/// encapsulated secret. Each encapsulation yields a new key that seals this
/// one message, so the nonce is fixed at zero and never repeats under a key.
/// Returns the encapsulation and the ciphertext.
pub(crate) fn seal_once(
    suite: &dyn Suite,
    context: &str,
    recipient: &KemPublicKey,
    aad: &[u8],
    plaintext: &[u8],
    entropy: &mut dyn Entropy,
) -> Result<(KemCiphertext, Vec<u8>)> {
    let (encapsulation, shared) = suite.encapsulate(recipient, entropy)?;
    let key = suite.derive_key(context, shared.expose(), suite.aead_key_len());
    let nonce = vec![0u8; suite.aead_nonce_len()];
    let ciphertext = suite.seal(&key, &nonce, aad, plaintext)?;
    Ok((encapsulation, ciphertext))
}

/// Opens what [`seal_once`] sealed under `context` with the recipient's
/// KEM secret key.
pub(crate) fn open_once(
    suite: &dyn Suite,
    context: &str,
    secret: &KemSecretKey,
    encapsulation: &KemCiphertext,
    aad: &[u8],
    ciphertext: &[u8],
) -> Result<Vec<u8>> {
    let shared = suite.decapsulate(secret, encapsulation)?;
    let key = suite.derive_key(context, shared.expose(), suite.aead_key_len());
    let nonce = vec![0u8; suite.aead_nonce_len()];
    Ok(suite.open(&key, &nonce, aad, ciphertext)?)
}

/// An encrypted body.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Sealed {
    /// Chain whose key encrypts the body.
    pub chain: Chain,
    /// Epoch whose key encrypts the body: the ID of the operation that
    /// created it.
    pub epoch: MsgId,
    /// AEAD ciphertext of the encoded body.
    #[serde(with = "airc_crypto::bytes")]
    pub ciphertext: Vec<u8>,
}

impl Sealed {
    /// Plaintext lengths are padded to the next 256-byte boundary before
    /// adding the cipher suite's authentication data.
    const PADDING_BLOCK: usize = 256;

    /// Per-author key and per-entry nonce. A log position holds one entry,
    /// so the pair never repeats for an author that does not fork its log.
    fn cipher(
        slot: Slot<'_>,
        chain: Chain,
        keys: &EpochKeys,
        registry: &Registry,
    ) -> Result<(SymmetricKey, Vec<u8>)> {
        let suite = registry.get(slot.channel.suite())?;
        let epoch_key = keys
            .key(chain)
            .ok_or(Error::Invalid("no key for the chain"))?;
        let key = keys.entry_key(chain, slot.author, || {
            let mut material = epoch_key.to_vec();
            material.extend(encode(slot.author)?);
            let key = suite.derive_key(ENTRY_CONTEXT, &material, suite.aead_key_len());
            Ok(symmetric(slot.channel.suite(), key.expose()))
        })?;
        let mut nonce = vec![0u8; suite.aead_nonce_len()];
        let seq = slot.seq.to_le_bytes();
        let n = seq.len().min(nonce.len());
        nonce[..n].copy_from_slice(&seq[..n]);
        Ok((key, nonce))
    }

    fn check_class(chain: Chain, body: &Body) -> Result<()> {
        if matches!(
            body,
            Body::Acl(_) | Body::KeyRequest { .. } | Body::Sealed(_) | Body::Detachable(_)
        ) {
            return Err(Error::Invalid("body kind cannot be sealed"));
        }
        if body.is_control() != (chain == Chain::Control) {
            return Err(Error::Invalid("body is sealed under the wrong chain"));
        }
        Ok(())
    }

    /// Encrypts `body` for the entry at `slot` under `epoch`.
    pub fn seal(
        slot: Slot<'_>,
        chain: Chain,
        epoch: &MsgId,
        keys: &EpochKeys,
        body: &Body,
        registry: &Registry,
    ) -> Result<Self> {
        Self::check_class(chain, body)?;
        body.validate(slot.channel, slot.author, slot.seq, registry)?;
        let suite = registry.get(slot.channel.suite())?;
        let (key, nonce) = Self::cipher(slot, chain, keys, registry)?;
        let aad = encode(&(slot.channel, slot.author, slot.seq, chain, epoch))?;
        let encoded = encode(body)?;
        let length =
            u32::try_from(encoded.len()).map_err(|_| Error::Invalid("sealed body is too large"))?;
        check_max(
            "sealed plaintext",
            limits::MAX_SEALED_BODY_BYTES,
            encoded.len(),
        )?;
        let mut plaintext = length.to_le_bytes().to_vec();
        plaintext.extend_from_slice(&encoded);
        plaintext.resize(plaintext.len().next_multiple_of(Self::PADDING_BLOCK), 0);
        let ciphertext = suite.seal(&key, &nonce, &aad, &plaintext)?;
        check_max(
            "sealed body",
            limits::MAX_SEALED_BODY_BYTES,
            ciphertext.len(),
        )?;
        Ok(Self {
            chain,
            epoch: epoch.clone(),
            ciphertext,
        })
    }

    /// Decrypts and validates the body of the entry at `slot`.
    pub fn open(&self, slot: Slot<'_>, keys: &EpochKeys, registry: &Registry) -> Result<Body> {
        let suite = registry.get(slot.channel.suite())?;
        let (key, nonce) = Self::cipher(slot, self.chain, keys, registry)?;
        let aad = encode(&(slot.channel, slot.author, slot.seq, self.chain, &self.epoch))?;
        check_max(
            "sealed body",
            limits::MAX_SEALED_BODY_BYTES,
            self.ciphertext.len(),
        )?;
        let plaintext = suite.open(&key, &nonce, &aad, &self.ciphertext)?;
        let invalid = Error::Invalid("invalid sealed body padding");
        let (length, rest) = plaintext
            .split_first_chunk::<4>()
            .ok_or_else(|| invalid.clone())?;
        let length = u32::from_le_bytes(*length) as usize;
        let (encoded, padding) = rest
            .split_at_checked(length)
            .ok_or_else(|| invalid.clone())?;
        if plaintext.len() != (4 + length).next_multiple_of(Self::PADDING_BLOCK)
            || padding.iter().any(|byte| *byte != 0)
        {
            return Err(invalid);
        }
        let body: Body = decode_strict(encoded)?;
        Self::check_class(self.chain, &body)?;
        body.validate(slot.channel, slot.author, slot.seq, registry)?;
        Ok(body)
    }
}

/// A sealed body of envelope version 21 and later, detachable from its
/// signed header.
///
/// The envelope signs [`Detachable::header`]: the chain, the epoch, the
/// commitment, and the retraction target, with an empty ciphertext. The
/// ciphertext travels beside them. A header without its ciphertext still
/// verifies, keeps its log position, and forms fork proofs. A ciphertext
/// is accepted when its commitment matches.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Detachable {
    /// The sealed body. Its ciphertext is empty when the body is not held.
    pub sealed: Sealed,
    /// Body commitment: the suite hash of the ciphertext under
    /// [`Detachable::DOMAIN`].
    pub commitment: Digest,
    /// For a retraction, the entry it retracts. Visible, so that a replica
    /// without keys can check the retractor's authority and discard the
    /// target's body. `None` on every other body.
    pub retracts: Option<MsgId>,
}

impl Detachable {
    /// Domain of the body commitment.
    pub const DOMAIN: &'static str = "airc/body/v1";

    /// The commitment to `ciphertext` in `suite`.
    pub fn commit_to(ciphertext: &[u8], suite: SuiteId, registry: &Registry) -> Result<Digest> {
        domain_hash(registry, suite, Self::DOMAIN, ciphertext)
    }

    /// Commits to `sealed`, a body of the channel in `suite`.
    pub fn new(
        sealed: Sealed,
        retracts: Option<MsgId>,
        suite: SuiteId,
        registry: &Registry,
    ) -> Result<Self> {
        let commitment = Self::commit_to(&sealed.ciphertext, suite, registry)?;
        Ok(Self {
            sealed,
            commitment,
            retracts,
        })
    }

    /// Whether the ciphertext is held.
    pub fn has_body(&self) -> bool {
        !self.sealed.ciphertext.is_empty()
    }

    /// The same body without its ciphertext: the form the envelope signs.
    pub fn header(&self) -> Self {
        Self {
            sealed: Sealed {
                chain: self.sealed.chain,
                epoch: self.sealed.epoch.clone(),
                ciphertext: Vec::new(),
            },
            commitment: self.commitment.clone(),
            retracts: self.retracts.clone(),
        }
    }

    /// Checks references, the target's chain, and, when the ciphertext is
    /// held, its size and commitment.
    pub(crate) fn validate(&self, suite: SuiteId, registry: &Registry) -> Result<()> {
        crate::ids::check_refs(
            std::iter::once(&self.sealed.epoch).chain(&self.retracts),
            suite,
            crate::body::MESSAGE_REFERENCE,
        )?;
        if self.commitment.suite != suite {
            return Err(Error::Invalid("body commitment uses another suite"));
        }
        check_max(
            "body commitment",
            limits::MAX_DIGEST_BYTES,
            self.commitment.bytes.len(),
        )?;
        if self.retracts.is_some() && self.sealed.chain != Chain::Control {
            return Err(Error::Invalid("a retraction is a control entry"));
        }
        if self.has_body() {
            check_max(
                "sealed body",
                limits::MAX_SEALED_BODY_BYTES,
                self.sealed.ciphertext.len(),
            )?;
            if Self::commit_to(&self.sealed.ciphertext, suite, registry)? != self.commitment {
                return Err(Error::Invalid("body does not match its commitment"));
            }
        }
        Ok(())
    }
}
