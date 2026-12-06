use core::fmt;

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
        $(#[$meta])*
        #[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        pub struct $name {
            /// Suite this value belongs to.
            pub suite: SuiteId,
            /// Suite-defined encoding.
            pub bytes: Vec<u8>,
        }

        impl $name {
            /// Tags `bytes` with `suite`. Performs no validation.
            pub fn new(suite: SuiteId, bytes: Vec<u8>) -> Self {
                Self { suite, bytes }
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
        }

        impl $name {
            /// Tags `bytes` with `suite`. Performs no validation.
            pub fn new(suite: SuiteId, bytes: Vec<u8>) -> Self {
                Self { suite, bytes: Zeroizing::new(bytes) }
            }

            /// Secret bytes, for use by suite implementations and key storage.
            pub fn expose(&self) -> &[u8] {
                &self.bytes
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
    PublicKey
);
public_bytes!(
    /// Signature over a domain-separated message.
    Signature
);
public_bytes!(
    /// Hash output.
    Digest
);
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
