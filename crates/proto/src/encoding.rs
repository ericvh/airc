use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::{Error, Result};

/// Encodes `value` in the canonical wire encoding (postcard).
pub fn encode<T: Serialize>(value: &T) -> Result<Vec<u8>> {
    postcard::to_allocvec(value).map_err(|e| Error::Encode(e.to_string()))
}

/// Decodes `bytes` and rejects any input that is not exactly the canonical
/// encoding of the decoded value.
///
/// Trailing bytes and overlong integers are rejected, so one value has one
/// byte string and therefore one content hash.
pub fn decode_strict<T: Serialize + DeserializeOwned>(bytes: &[u8]) -> Result<T> {
    let (value, rest) =
        postcard::take_from_bytes::<T>(bytes).map_err(|e| Error::Decode(e.to_string()))?;
    if !rest.is_empty() || encode(&value)? != bytes {
        return Err(Error::NonCanonical);
    }
    Ok(value)
}

/// Prefixes `payload` with a length-delimited domain string.
pub(crate) fn framed(domain: &str, payload: &[u8]) -> Vec<u8> {
    let len = u8::try_from(domain.len()).expect("domain strings are shorter than 256 bytes");
    let mut out = Vec::with_capacity(1 + domain.len() + payload.len());
    out.push(len);
    out.extend_from_slice(domain.as_bytes());
    out.extend_from_slice(payload);
    out
}

/// Returns an error if `found` exceeds `max`.
pub(crate) fn check_max(what: &'static str, max: usize, found: usize) -> Result<()> {
    if found > max {
        Err(Error::TooLarge { what, max, found })
    } else {
        Ok(())
    }
}

/// A detached, versioned format: one version byte followed by the canonical
/// encoding of a value, bounded in size. Decoding refuses another version,
/// an oversized input, and any bytes that are not the value's canonical
/// encoding.
pub(crate) struct Detached {
    /// What the format holds, as an oversized input names it.
    pub what: &'static str,
    /// The version byte this build writes and reads.
    pub version: u8,
    /// The largest encoding, version byte included.
    pub max: usize,
    /// The error for a missing or other version byte.
    pub unsupported: &'static str,
}

impl Detached {
    /// Encodes `value` behind the version byte, within the size bound.
    pub(crate) fn encode<T: Serialize>(&self, value: &T) -> Result<Vec<u8>> {
        self.check_size(value)?;
        encode(&(self.version, value))
    }

    /// Checks that `value` encodes within the size bound.
    pub(crate) fn check_size<T: Serialize>(&self, value: &T) -> Result<()> {
        let size = postcard::experimental::serialized_size(&(self.version, value))
            .map_err(|error| Error::Encode(error.to_string()))?;
        check_max(self.what, self.max, size)
    }

    /// The encoding after the version byte, once the size bound and the
    /// version hold. Decode it with [`take`], then call [`Detached::finish`].
    pub(crate) fn payload<'a>(&self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        check_max(self.what, self.max, bytes.len())?;
        match bytes.split_first() {
            Some((&version, payload)) if version == self.version => Ok(payload),
            _ => Err(Error::Invalid(self.unsupported)),
        }
    }

    /// Checks that `value`, decoded from `bytes` with `rest` left over, is
    /// exactly what `bytes` encodes.
    pub(crate) fn finish<T: Serialize>(&self, value: &T, rest: &[u8], bytes: &[u8]) -> Result<()> {
        if !rest.is_empty() || encode(&(self.version, value))? != bytes {
            return Err(Error::NonCanonical);
        }
        Ok(())
    }

    /// Decodes a whole value: [`Detached::payload`] and [`decode_strict`].
    pub(crate) fn decode<T: Serialize + DeserializeOwned>(&self, bytes: &[u8]) -> Result<T> {
        decode_strict(self.payload(bytes)?)
    }
}

/// Decodes one value from the front of `bytes`, returning what follows.
pub(crate) fn take<T: DeserializeOwned>(bytes: &[u8]) -> Result<(T, &[u8])> {
    postcard::take_from_bytes(bytes).map_err(|error| Error::Decode(error.to_string()))
}

/// Decodes `count` values from the front of `bytes`. Postcard encodes a
/// sequence as its length followed by its entries: read the length with
/// [`take`] and bound it before calling this.
pub(crate) fn take_seq<T: DeserializeOwned>(
    mut bytes: &[u8],
    count: usize,
) -> Result<(Vec<T>, &[u8])> {
    let mut entries = Vec::with_capacity(count);
    for _ in 0..count {
        let (entry, rest) = take(bytes)?;
        entries.push(entry);
        bytes = rest;
    }
    Ok((entries, bytes))
}
