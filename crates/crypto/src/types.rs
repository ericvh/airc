use core::fmt;
use std::any::Any;
use std::sync::{Arc, OnceLock};

use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

/// Identifier of a cipher suite.
///
/// `0x0000` is reserved. `0xFF00..=0xFFFF` is reserved for private and test
/// suites.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct SuiteId(pub u16);

impl fmt::Display for SuiteId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:#06x}", self.0)
    }
}

impl fmt::Debug for SuiteId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SuiteId({self})")
    }
}

fn write_hex(f: &mut fmt::Formatter<'_>, bytes: &[u8]) -> fmt::Result {
    for b in bytes {
        write!(f, "{b:02x}")?;
    }
    Ok(())
}

macro_rules! public_bytes {
    ($(#[$meta:meta])* $name:ident) => {
        public_bytes!($(#[$meta])* $name, Vec<u8>, "crate::bytes");
    };
    ($(#[$meta:meta])* $name:ident, $held:ty, $with:literal) => {
        $(#[$meta])*
        #[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        pub struct $name {
            /// Suite this value belongs to.
            pub suite: SuiteId,
            /// Suite-defined encoding.
            #[serde(with = $with)]
            pub bytes: $held,
        }

        impl $name {
            /// Tags `bytes` with `suite`. Performs no validation.
            pub fn new(suite: SuiteId, bytes: Vec<u8>) -> Self {
                Self { suite, bytes: bytes.into() }
            }
        }

        /// Formats as `<suite>:<hex>`.
        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{:04x}:", self.suite.0)?;
                write_hex(f, &self.bytes)
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, concat!(stringify!($name), "({})"), self)
            }
        }
    };
}

macro_rules! secret_bytes {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        ///
        /// The bytes are zeroized on drop and never printed.
        #[derive(Clone)]
        pub struct $name {
            /// Suite this value belongs to.
            pub suite: SuiteId,
            bytes: Zeroizing<Vec<u8>>,
            prepared: Prepared,
        }

        impl $name {
            /// Tags `bytes` with `suite`. Performs no validation.
            pub fn new(suite: SuiteId, bytes: Vec<u8>) -> Self {
                Self { suite, bytes: Zeroizing::new(bytes), prepared: Prepared::default() }
            }

            /// Secret bytes, for use by suite implementations and key storage.
            pub fn expose(&self) -> &[u8] {
                &self.bytes
            }

            /// The suite's working form of the key, such as an expanded
            /// signing key with its public key, derived from the bytes on
            /// first use and kept with them. The working form must zeroize
            /// its secret parts on drop. A clone derives its own.
            ///
            /// Fails with [`Error::InvalidKey`](crate::Error::InvalidKey)
            /// when `derive` fails, or when a working form of another type
            /// is already kept.
            pub fn prepared<T: Any + Send + Sync>(
                &self,
                derive: impl FnOnce(&[u8]) -> crate::Result<T>,
            ) -> crate::Result<&T> {
                self.prepared.get(|| derive(&self.bytes))
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, concat!(stringify!($name), "({}:<redacted>)"), self.suite)
            }
        }
    };
}

/// A secret's working form, derived once. Not carried by clones.
#[derive(Default)]
struct Prepared(OnceLock<Box<dyn Any + Send + Sync>>);

impl Clone for Prepared {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl Prepared {
    fn get<T: Any + Send + Sync>(
        &self,
        derive: impl FnOnce() -> crate::Result<T>,
    ) -> crate::Result<&T> {
        let held = match self.0.get() {
            Some(held) => held,
            None => {
                let value: Box<dyn Any + Send + Sync> = Box::new(derive()?);
                // A concurrent first use may have stored one already.
                let _ = self.0.set(value);
                self.0.get().expect("set above")
            }
        };
        held.downcast_ref().ok_or(crate::Error::InvalidKey)
    }
}

public_bytes!(
    /// Signature verification key. Identifies an owner, agent, or device.
    ///
    /// The bytes are shared between clones: a key is cloned into many
    /// indexes, and a post-quantum key is about 2 KB.
    PublicKey,
    Arc<[u8]>,
    "shared_bytes"
);

/// A shared byte string, encoded as [`crate::bytes`] encodes a vector.
mod shared_bytes {
    use std::sync::Arc;

    use serde::{Deserializer, Serializer};

    pub(super) fn serialize<S: Serializer>(
        bytes: &Arc<[u8]>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        crate::bytes::serialize(bytes, serializer)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Arc<[u8]>, D::Error> {
        crate::bytes::deserialize_with(deserializer, "a byte string", |bytes| {
            Some(Arc::from(bytes))
        })
    }
}
public_bytes!(
    /// Signature over a domain-separated message.
    Signature
);
/// Hash output.
///
/// The bytes are held inline: a digest is compared, hashed, and copied far
/// more often than it is made, and every message ID is one.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Digest {
    /// Suite this value belongs to.
    pub suite: SuiteId,
    /// Suite-defined encoding.
    pub bytes: DigestBytes,
}

impl Digest {
    /// Tags `bytes` with `suite`. Performs no validation.
    ///
    /// # Panics
    ///
    /// If `bytes` is longer than [`DigestBytes::MAX`]: no suite makes such
    /// a digest.
    pub fn new(suite: SuiteId, bytes: Vec<u8>) -> Self {
        Self::from_slice(suite, &bytes)
    }

    /// [`Digest::new`] without an owned vector.
    ///
    /// # Panics
    ///
    /// As [`Digest::new`].
    pub fn from_slice(suite: SuiteId, bytes: &[u8]) -> Self {
        Self {
            suite,
            bytes: DigestBytes::new(bytes).expect("a suite digest fits DigestBytes::MAX"),
        }
    }
}

/// Formats as `<suite>:<hex>`.
impl fmt::Display for Digest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04x}:", self.suite.0)?;
        write_hex(f, &self.bytes)
    }
}

impl fmt::Debug for Digest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Digest({self})")
    }
}

/// The bytes of a [`Digest`]. Digests of up to 32 bytes, which every
/// registered suite makes, are held inline; longer ones, up to
/// [`DigestBytes::MAX`], on the heap. They encode, compare, and hash
/// exactly as a `Vec<u8>` of the same bytes does.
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
        self.as_slice().hash(state);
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
public_bytes!(
    /// KEM encapsulation key.
    KemPublicKey
);
public_bytes!(
    /// KEM encapsulation, sent to the holder of the decapsulation key.
    KemCiphertext
);

secret_bytes!(
    /// Signing key.
    SecretKey
);
secret_bytes!(
    /// KEM decapsulation key.
    KemSecretKey
);
secret_bytes!(
    /// AEAD key or KEM shared secret.
    SymmetricKey
);
