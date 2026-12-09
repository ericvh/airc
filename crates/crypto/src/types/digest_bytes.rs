//! Inline storage of digest bytes.

use core::fmt;

use serde::{Deserialize, Serialize};

use super::write_hex;

/// The bytes of a [`Digest`](super::Digest). Digests of up to 32 bytes,
/// which every registered suite makes, are held inline; longer ones, up to
/// [`DigestBytes::MAX`], on the heap. They encode and compare exactly as
/// a `Vec<u8>` of the same bytes does. They hash as one write of the
/// bytes, without the length a `Vec<u8>` writes first.
#[derive(Clone)]
pub struct DigestBytes(Held);

#[derive(Clone)]
enum Held {
    Inline { len: u8, bytes: [u8; 32] },
    Boxed(Box<[u8]>),
}

impl DigestBytes {
    /// The longest digest held.
    pub const MAX: usize = 64;

    /// The bytes, or `None` when they are longer than [`DigestBytes::MAX`].
    pub fn new(bytes: &[u8]) -> Option<Self> {
        if bytes.len() > Self::MAX {
            return None;
        }
        let mut inline = [0; 32];
        Some(Self(match inline.get_mut(..bytes.len()) {
            Some(prefix) => {
                prefix.copy_from_slice(bytes);
                Held::Inline {
                    len: u8::try_from(bytes.len()).ok()?,
                    bytes: inline,
                }
            }
            None => Held::Boxed(bytes.into()),
        }))
    }

    /// The bytes as a slice.
    #[inline]
    pub fn as_slice(&self) -> &[u8] {
        match &self.0 {
            // The bound is an invariant; stating it spares a panic branch.
            Held::Inline { len, bytes } => &bytes[..usize::from(*len).min(32)],
            Held::Boxed(bytes) => bytes,
        }
    }

    /// Both digests as two big-endian words each, when both are inline
    /// and 32 bytes long: comparing the words compares the bytes in order.
    #[inline]
    fn words(&self, other: &Self) -> Option<([u128; 2], [u128; 2])> {
        match (&self.0, &other.0) {
            (Held::Inline { len: 32, bytes: a }, Held::Inline { len: 32, bytes: b }) => {
                let split = |bytes: &[u8; 32]| {
                    let (high, low) = bytes.split_at(16);
                    [
                        u128::from_be_bytes(high.try_into().expect("16 bytes")),
                        u128::from_be_bytes(low.try_into().expect("16 bytes")),
                    ]
                };
                Some((split(a), split(b)))
            }
            _ => None,
        }
    }
}

impl core::ops::Deref for DigestBytes {
    type Target = [u8];

    #[inline]
    fn deref(&self) -> &[u8] {
        self.as_slice()
    }
}

impl AsRef<[u8]> for DigestBytes {
    fn as_ref(&self) -> &[u8] {
        self.as_slice()
    }
}

impl PartialEq for DigestBytes {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        match self.words(other) {
            Some((a, b)) => a == b,
            None => self.as_slice() == other.as_slice(),
        }
    }
}

impl Eq for DigestBytes {}

impl PartialEq<[u8]> for DigestBytes {
    fn eq(&self, other: &[u8]) -> bool {
        self.as_slice() == other
    }
}

impl PartialEq<DigestBytes> for &[u8] {
    fn eq(&self, other: &DigestBytes) -> bool {
        *self == other.as_slice()
    }
}

impl PartialEq<Vec<u8>> for DigestBytes {
    fn eq(&self, other: &Vec<u8>) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl PartialOrd for DigestBytes {
    #[inline]
    fn partial_cmp(&self, other: &Self) -> Option<core::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for DigestBytes {
    #[inline]
    fn cmp(&self, other: &Self) -> core::cmp::Ordering {
        match self.words(other) {
            Some((a, b)) => a.cmp(&b),
            None => self.as_slice().cmp(other.as_slice()),
        }
    }
}

impl core::hash::Hash for DigestBytes {
    fn hash<H: core::hash::Hasher>(&self, state: &mut H) {
        // A digest is a map key in most replica indexes. A suite makes
        // digests of one length, so the length adds nothing to a key that
        // also hashes its suite.
        state.write(self.as_slice());
    }
}

impl Serialize for DigestBytes {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        crate::bytes::serialize(self.as_slice(), serializer)
    }
}

impl<'de> Deserialize<'de> for DigestBytes {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        crate::bytes::deserialize_with(deserializer, "a digest of at most 64 bytes", Self::new)
    }
}

impl fmt::Debug for DigestBytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_hex(f, self.as_slice())
    }
}
