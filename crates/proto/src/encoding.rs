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
