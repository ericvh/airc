use core::fmt;
use std::any::Any;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

mod digest_bytes;
mod prepared;

pub use digest_bytes::DigestBytes;
use prepared::Prepared;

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

/// Writes `bytes` as lowercase hexadecimal, 64 bytes per write to `f`
/// instead of one formatting call per byte.
pub(crate) fn write_hex(f: &mut fmt::Formatter<'_>, bytes: &[u8]) -> fmt::Result {
    let mut buffer = [0u8; 128];
    for chunk in bytes.chunks(64) {
        let text = &mut buffer[..chunk.len() * 2];
        hex::encode_to_slice(chunk, text).map_err(|_| fmt::Error)?;
        f.write_str(std::str::from_utf8(text).map_err(|_| fmt::Error)?)?;
    }
    Ok(())
}

/// Whether two holders of bytes share one allocation.
trait SharedBytes {
    fn same(&self, other: &Self) -> bool;
}

impl SharedBytes for Arc<[u8]> {
    fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(self, other)
    }
}

impl SharedBytes for Vec<u8> {
    fn same(&self, _: &Self) -> bool {
        false
    }
}

macro_rules! public_bytes {
    ($(#[$meta:meta])* $name:ident) => {
        public_bytes!($(#[$meta])* $name, Vec<u8>, "crate::bytes");
    };
    ($(#[$meta:meta])* $name:ident, $held:ty, $with:literal) => {
        $(#[$meta])*
        #[derive(Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub struct $name {
            /// Suite this value belongs to.
            pub suite: SuiteId,
            /// Suite-defined encoding.
            #[serde(with = $with)]
            pub bytes: $held,
        }

        /// By suite, then by bytes. Two keys that share their bytes are
        /// equal without comparing them: an index keyed by a 2 KB key
        /// would otherwise compare all of it on every hit.
        impl Ord for $name {
            fn cmp(&self, other: &Self) -> std::cmp::Ordering {
                self.suite.cmp(&other.suite).then_with(|| {
                    if SharedBytes::same(&self.bytes, &other.bytes) {
                        std::cmp::Ordering::Equal
                    } else {
                        self.bytes[..].cmp(&other.bytes[..])
                    }
                })
            }
        }

        impl PartialOrd for $name {
            fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
                Some(self.cmp(other))
            }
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
