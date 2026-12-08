//! Serde field helpers for byte strings: `#[serde(with = "airc_crypto::bytes")]`.
//!
//! A binary format receives the bytes as one byte string. Postcard encodes a
//! byte string exactly as it encodes a sequence of `u8`, a varint length and
//! then the bytes, so the encoding is the derived one; only the work differs,
//! one copy instead of one serializer call per byte. A human-readable format
//! keeps the sequence of numbers it had.

use std::fmt;
use std::marker::PhantomData;

use serde::de::{Error as _, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Serializes `bytes` as a byte string.
pub fn serialize<S: Serializer>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
    if serializer.is_human_readable() {
        serializer.collect_seq(bytes)
    } else {
        serializer.serialize_bytes(bytes)
    }
}

/// Deserializes a byte string written by [`serialize`].
pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<u8>, D::Error> {
    deserialize_with(deserializer, "a byte string", |bytes| Some(bytes.to_vec()))
}

/// Deserializes a byte string and converts it with `make`, without an
/// intermediate vector in binary formats. `None` from `make` is an invalid
/// length.
pub(crate) fn deserialize_with<'de, D, T>(
    deserializer: D,
    expecting: &'static str,
    make: impl FnOnce(&[u8]) -> Option<T>,
) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
{
    if deserializer.is_human_readable() {
        let bytes = Vec::<u8>::deserialize(deserializer)?;
        let len = bytes.len();
        return make(&bytes).ok_or_else(|| D::Error::invalid_length(len, &expecting));
    }
    deserializer.deserialize_bytes(Converting {
        expecting,
        make,
        target: PhantomData,
    })
}

struct Converting<F, T> {
    expecting: &'static str,
    make: F,
    target: PhantomData<fn() -> T>,
}

impl<'de, F: FnOnce(&[u8]) -> Option<T>, T> Visitor<'de> for Converting<F, T> {
    type Value = T;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(self.expecting)
    }

    fn visit_bytes<E: serde::de::Error>(self, bytes: &[u8]) -> Result<T, E> {
        (self.make)(bytes).ok_or_else(|| E::invalid_length(bytes.len(), &self.expecting))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<T, A::Error> {
        let mut bytes = Vec::with_capacity(seq.size_hint().unwrap_or(0).min(4096));
        while let Some(byte) = seq.next_element()? {
            bytes.push(byte);
        }
        self.visit_bytes(&bytes)
    }
}

/// The same for an optional byte string:
/// `#[serde(with = "airc_crypto::bytes::option")]`.
pub mod option {
    use super::*;

    struct Ref<'a>(&'a [u8]);

    impl Serialize for Ref<'_> {
        fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            super::serialize(self.0, serializer)
        }
    }

    struct Owned(Vec<u8>);

    impl<'de> Deserialize<'de> for Owned {
        fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
            super::deserialize(deserializer).map(Owned)
        }
    }

    /// Serializes an optional byte string.
    pub fn serialize<S: Serializer>(
        bytes: &Option<Vec<u8>>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        bytes.as_deref().map(Ref).serialize(serializer)
    }

    /// Deserializes an optional byte string.
    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<Vec<u8>>, D::Error> {
        Ok(Option::<Owned>::deserialize(deserializer)?.map(|owned| owned.0))
    }
}
