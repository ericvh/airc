use core::fmt;
use core::marker::PhantomData;
use std::sync::Arc;

use airc_crypto::{Digest, PublicKey, Registry, SecretKey, Signature};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::encoding::{check_max, decode_strict, domain_hash, encode, framed};
use crate::{Error, Result, limits};

/// A type that is transmitted with a signature by one of its own fields.
pub trait Signable: Serialize + DeserializeOwned {
    /// Domain-separation string. Unique per type and wire version.
    const DOMAIN: &'static str;
    /// Maximum encoded size that can be signed or opened.
    const MAX_PAYLOAD_BYTES: usize = limits::MAX_PAYLOAD_BYTES;

    /// Key that must have produced the signature.
    fn signer(&self) -> &PublicKey;

    /// The encoding the signature and the ID cover, when it differs from
    /// the payload: for an envelope with a detachable body, its header.
    fn signed_payload(&self) -> Result<Option<Vec<u8>>> {
        Ok(None)
    }

    /// [`Signable::signed_payload`] framed under [`Signable::DOMAIN`] as
    /// [`signing_input`] frames it. A type can write it into one buffer.
    fn signed_input(&self) -> Result<Option<Vec<u8>>> {
        Ok(self
            .signed_payload()?
            .map(|payload| signing_input(self.domain(), &payload)))
    }

    /// The payload this value signs: by default its canonical encoding.
    /// A type whose later version appends fields to the encoding of an
    /// earlier one overrides this, [`Signable::decode_payload`] and
    /// [`Signable::domain`] together, so that an earlier version's
    /// payload, ID and signature stay the same.
    fn encode_payload(&self) -> Result<Vec<u8>> {
        encode(self)
    }

    /// Decodes a payload [`Signable::encode_payload`] wrote, strictly.
    fn decode_payload(payload: &[u8]) -> Result<Self> {
        decode_strict(payload)
    }

    /// The domain of this value's signature and ID: [`Signable::DOMAIN`]
    /// unless the value's version names another.
    fn domain(&self) -> &'static str {
        Self::DOMAIN
    }

    /// Structural checks that need no state. Run on both seal and open.
    fn validate(&self, registry: &Registry) -> Result<()>;

    /// Checks `signature` over `input`, whose suite hash is `id`: the
    /// signer's signature over the input, unless the type signs otherwise,
    /// as an envelope of a signed run does (ADR 0090).
    fn verify(
        &self,
        registry: &Registry,
        input: &[u8],
        id: &Digest,
        signature: &Signature,
    ) -> Result<()> {
        let _ = id;
        Ok(registry
            .get(self.signer().suite)?
            .verify(self.signer(), input, signature)?)
    }
}

/// Bytes covered by the signature of a payload in `domain`.
///
/// The object ID is the suite hash of the same bytes.
pub fn signing_input(domain: &str, payload: &[u8]) -> Vec<u8> {
    framed(domain, payload)
}

/// Canonical encoding of a `T` with a signature over it.
///
/// The payload bytes are kept as received. Verification and hashing use those
/// bytes and never a re-encoding. Clones share both immutable buffers.
#[derive(Serialize, Deserialize)]
#[serde(transparent, bound = "")]
pub struct Signed<T> {
    parts: Arc<SignedBytes>,
    #[serde(skip)]
    marker: PhantomData<fn() -> T>,
}

// Keep the original two fields in wire order. Both vectors move into
// one allocation for the shared owner, without copying their contents.
#[derive(Serialize, Deserialize, PartialEq, Eq, Hash)]
struct SignedBytes {
    #[serde(with = "airc_crypto::bytes")]
    payload: Vec<u8>,
    signature: Signature,
}

/// Result of verifying a [`Signed`] value.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Opened<T> {
    /// Decoded and validated value.
    pub value: T,
    /// Suite hash of the signing input.
    pub id: Digest,
}

impl<T> Signed<T> {
    /// Assembles a signed value from wire parts without verifying it.
    pub fn from_parts(payload: Vec<u8>, signature: Signature) -> Self {
        Self {
            parts: Arc::new(SignedBytes { payload, signature }),
            marker: PhantomData,
        }
    }

    /// Encoded payload, exactly as signed.
    pub fn payload(&self) -> &[u8] {
        &self.parts.payload
    }

    /// Signature over the signing input.
    pub fn signature(&self) -> &Signature {
        &self.parts.signature
    }
}

impl<T: Signable> Signed<T> {
    /// Validates, encodes, and signs `value`.
    ///
    /// Fails with [`Error::SignerMismatch`] unless `secret` is the key that
    /// `value` names as its signer.
    pub fn seal(value: &T, secret: &SecretKey, registry: &Registry) -> Result<Self> {
        Ok(Self::sign(value, secret, registry)?.0)
    }

    /// Validates `value` and signs it with `secret`, as [`Signed::seal`]
    /// does, and returns it opened as well: the validated value and its ID,
    /// what [`Signed::open`] would return without verifying the signature
    /// just made.
    pub fn seal_opened(
        value: T,
        secret: &SecretKey,
        registry: &Registry,
    ) -> Result<(Self, Opened<T>)> {
        let (signed, id) = Self::sign(&value, secret, registry)?;
        Ok((signed, Opened { value, id }))
    }

    fn sign(value: &T, secret: &SecretKey, registry: &Registry) -> Result<(Self, Digest)> {
        value.validate(registry)?;
        let suite = registry.get(value.signer().suite)?;
        let payload = value.encode_payload()?;
        check_max("payload", T::MAX_PAYLOAD_BYTES, payload.len())?;
        let input = match value.signed_input()? {
            Some(input) => input,
            None => signing_input(value.domain(), &payload),
        };
        let signature = suite
            .sign_as(secret, value.signer(), &input)?
            .ok_or(Error::SignerMismatch)?;
        Ok((Self::from_parts(payload, signature), suite.hash(&[&input])))
    }

    /// Decodes the payload strictly and computes its ID, without validating
    /// the value or verifying the signature. Nothing [`Peeked`] holds is
    /// authenticated until [`Peeked::open`]: before that, use it only to
    /// recognise a payload already held, whose ID it names exactly.
    pub fn peek(&self, registry: &Registry) -> Result<Peeked<'_, T>> {
        check_max("payload", T::MAX_PAYLOAD_BYTES, self.parts.payload.len())?;
        let value = T::decode_payload(&self.parts.payload)?;
        // A header the signature covers is framed once, for its ID and
        // for the signature check (ADR 0089).
        let input = value.signed_input()?;
        let id = match &input {
            Some(input) => registry.get(value.signer().suite)?.hash(&[input]),
            None => domain_hash(
                registry,
                value.signer().suite,
                value.domain(),
                &self.parts.payload,
            )?,
        };
        Ok(Peeked {
            signed: self,
            value,
            id,
            input,
        })
    }

    /// Decodes the payload strictly and takes `id` as its ID, without
    /// hashing it: for bytes stored with their ID, as a checkpoint row is
    /// stored under it. Nothing is authenticated: use the result only to
    /// restore what this node verified before it stored it
    /// ([`Peeked::reopen`]).
    pub fn peek_known(&self, id: Digest) -> Result<Peeked<'_, T>> {
        check_max("payload", T::MAX_PAYLOAD_BYTES, self.parts.payload.len())?;
        Ok(Peeked {
            signed: self,
            value: T::decode_payload(&self.parts.payload)?,
            id,
            input: None,
        })
    }

    /// Decodes strictly, validates, and verifies the signature.
    pub fn open(&self, registry: &Registry) -> Result<Opened<T>> {
        self.peek(registry)?.open(registry)
    }
}

/// A [`Signed`] payload decoded and identified by [`Signed::peek`], not yet
/// authenticated.
pub struct Peeked<'a, T> {
    signed: &'a Signed<T>,
    value: T,
    id: Digest,
    /// The signing input, when the signature covers a header rather than
    /// the payload.
    input: Option<Vec<u8>>,
}

impl<T: Signable> Peeked<'_, T> {
    /// The decoded value. Not authenticated.
    pub fn value(&self) -> &T {
        &self.value
    }

    /// The ID of the payload: the suite hash of its signing input.
    pub fn id(&self) -> &Digest {
        &self.id
    }

    /// Validates the value without checking the signature, for bytes this
    /// node verified before it wrote them to its own journal: what
    /// [`Peeked::open`] returns for them. Integrity of the journal is the
    /// store's, as it is for state restored from a checkpoint (ADR 0089).
    pub fn reopen(self, registry: &Registry) -> Result<Opened<T>> {
        self.value.validate(registry)?;
        Ok(Opened {
            value: self.value,
            id: self.id,
        })
    }

    /// Verifies the signature and validates the value: what
    /// [`Signed::open`] returns, without decoding and hashing again.
    pub fn open(self, registry: &Registry) -> Result<Opened<T>> {
        let input = match self.input {
            Some(input) => input,
            None => match self.value.signed_input()? {
                Some(input) => input,
                None => signing_input(self.value.domain(), self.signed.payload()),
            },
        };
        self.value
            .verify(registry, &input, &self.id, self.signed.signature())?;
        self.value.validate(registry)?;
        Ok(Opened {
            value: self.value,
            id: self.id,
        })
    }
}

impl<T> Clone for Signed<T> {
    fn clone(&self) -> Self {
        Self {
            parts: Arc::clone(&self.parts),
            marker: PhantomData,
        }
    }
}

impl<T> PartialEq for Signed<T> {
    fn eq(&self, other: &Self) -> bool {
        self.parts == other.parts
    }
}

impl<T> Eq for Signed<T> {}

impl<T> std::hash::Hash for Signed<T> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.parts.hash(state);
    }
}

impl<T> fmt::Debug for Signed<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Signed")
            .field("payload_len", &self.parts.payload.len())
            .field("signature", &self.parts.signature)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use airc_crypto::SuiteId;

    #[test]
    fn clones_share_the_original_wire_parts() {
        let payload = vec![1, 2, 3];
        let signature = Signature::new(SuiteId(1), vec![4, 5]);
        let wire = encode(&(&payload, &signature)).unwrap();
        let signed = Signed::<()>::from_parts(payload, signature);
        assert_eq!(encode(&signed).unwrap(), wire);
        let decoded: Signed<()> = decode_strict(&wire).unwrap();
        assert_eq!(decoded, signed);
        let copy = decoded.clone();
        assert!(std::ptr::eq(copy.payload(), decoded.payload()));
        assert!(std::ptr::eq(copy.signature(), decoded.signature()));
    }
}
