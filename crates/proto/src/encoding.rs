use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::{Error, Result};

/// Encodes `value` in the canonical wire encoding (postcard), into a
/// buffer of exactly its size: counting reads byte strings by length
/// only, and growing by doubling would copy a large value several times
/// and leave up to half its buffer unused (ADR 0089).
pub fn encode<T: Serialize>(value: &T) -> Result<Vec<u8>> {
    encode_frame(&[], value)
}

/// Appends the canonical encoding of `value` to `prefix`.
pub(crate) fn encode_after<T: Serialize>(prefix: Vec<u8>, value: &T) -> Result<Vec<u8>> {
    postcard::serialize_with_flavor(value, Append(prefix)).map_err(|e| Error::Encode(e.to_string()))
}

/// Allocate one contiguous frame. Postcard counts byte strings by length
/// without reading their contents, including signed payloads and signatures.
pub(crate) fn encode_frame<T: Serialize>(prefix: &[u8], value: &T) -> Result<Vec<u8>> {
    let size = postcard::experimental::serialized_size(value)
        .map_err(|error| Error::Encode(error.to_string()))?;
    let mut bytes = Vec::with_capacity(prefix.len() + size);
    bytes.extend_from_slice(prefix);
    encode_after(bytes, value)
}

/// Decodes `bytes` and rejects any input that is not exactly the canonical
/// encoding of the decoded value.
///
/// Trailing bytes and overlong integers are rejected, so one value has one
/// byte string and therefore one content hash. The value is re-encoded
/// against the input, without a copy, and the check stops at the first
/// differing byte.
pub fn decode_strict<T: Serialize + DeserializeOwned>(bytes: &[u8]) -> Result<T> {
    // Wrap recipients are keys outside an envelope of version 22, also
    // after a decode that failed inside one.
    crate::keys::decode_named_recipients(false);
    let (value, rest) =
        postcard::take_from_bytes::<T>(bytes).map_err(|e| Error::Decode(e.to_string()))?;
    if !rest.is_empty() || postcard::serialize_with_flavor(&value, Matches(bytes)) != Ok(true) {
        return Err(Error::NonCanonical);
    }
    Ok(value)
}

/// [`decode_strict`] for a value that borrows from `bytes`.
pub(crate) fn decode_strict_borrowed<'a, T: Serialize + serde::Deserialize<'a>>(
    bytes: &'a [u8],
) -> Result<T> {
    crate::keys::decode_named_recipients(false);
    let (value, rest) =
        postcard::take_from_bytes::<T>(bytes).map_err(|e| Error::Decode(e.to_string()))?;
    if !rest.is_empty() || postcard::serialize_with_flavor(&value, Matches(bytes)) != Ok(true) {
        return Err(Error::NonCanonical);
    }
    Ok(value)
}

/// Decodes `bytes` and rejects trailing bytes, without checking that the
/// input is the canonical encoding. For containers that are never hashed
/// or signed, such as a datagram: each signed value inside keeps its
/// strict check, which gives it one ID (ADR 0089).
pub(crate) fn decode_whole<T: DeserializeOwned>(bytes: &[u8]) -> Result<T> {
    // As in [`decode_strict`]: a key update's recipients are keys outside
    // an envelope of version 22, also after a decode that failed in one.
    crate::keys::decode_named_recipients(false);
    let (value, rest) =
        postcard::take_from_bytes::<T>(bytes).map_err(|e| Error::Decode(e.to_string()))?;
    if !rest.is_empty() {
        return Err(Error::Decode("trailing bytes".to_owned()));
    }
    Ok(value)
}

/// Postcard output appended to a vector, written a slice at a time.
struct Append(Vec<u8>);

impl postcard::ser_flavors::Flavor for Append {
    type Output = Vec<u8>;

    fn try_push(&mut self, byte: u8) -> postcard::Result<()> {
        self.0.push(byte);
        Ok(())
    }

    fn try_extend(&mut self, bytes: &[u8]) -> postcard::Result<()> {
        self.0.extend_from_slice(bytes);
        Ok(())
    }

    fn finalize(self) -> postcard::Result<Vec<u8>> {
        Ok(self.0)
    }
}

/// Postcard output compared with the bytes still expected: true at the end
/// when the output was exactly those bytes.
struct Matches<'a>(&'a [u8]);

impl postcard::ser_flavors::Flavor for Matches<'_> {
    type Output = bool;

    fn try_push(&mut self, byte: u8) -> postcard::Result<()> {
        self.try_extend(&[byte])
    }

    fn try_extend(&mut self, bytes: &[u8]) -> postcard::Result<()> {
        match self.0.strip_prefix(bytes) {
            Some(rest) => {
                self.0 = rest;
                Ok(())
            }
            None => Err(postcard::Error::SerializeBufferFull),
        }
    }

    fn finalize(self) -> postcard::Result<bool> {
        Ok(self.0.is_empty())
    }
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

/// The `suite` hash of `payload` under `domain`: of the length-prefixed
/// domain followed by the payload, the bytes [`framed`] builds, without
/// copying them.
pub(crate) fn domain_hash(
    registry: &airc_crypto::Registry,
    suite: airc_crypto::SuiteId,
    domain: &str,
    payload: &[u8],
) -> Result<airc_crypto::Digest> {
    let len = u8::try_from(domain.len()).expect("domain strings are shorter than 256 bytes");
    Ok(registry
        .get(suite)?
        .hash(&[&[len], domain.as_bytes(), payload]))
}

/// Checks that a digest has the fixed output length of its suite.
pub(crate) fn validate_digest(
    digest: &airc_crypto::Digest,
    registry: &airc_crypto::Registry,
    invalid: &'static str,
) -> Result<()> {
    let len = registry.get(digest.suite)?.hash(&[]).bytes.len();
    if digest.bytes.len() != len {
        return Err(Error::Invalid(invalid));
    }
    Ok(())
}

/// Checks a name that must not be empty and fits [`limits::MAX_NAME_BYTES`]:
/// `empty` is the error for an empty one.
pub(crate) fn check_name(what: &'static str, empty: &'static str, name: &str) -> Result<()> {
    if name.is_empty() {
        return Err(Error::Invalid(empty));
    }
    check_max(what, crate::limits::MAX_NAME_BYTES, name.len())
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
        let size = self.checked_size(value)?;
        encode_after(Vec::with_capacity(size), &(self.version, value))
    }

    /// Checks that `value` encodes within the size bound.
    pub(crate) fn check_size<T: Serialize>(&self, value: &T) -> Result<()> {
        self.checked_size(value).map(|_| ())
    }

    fn checked_size<T: Serialize>(&self, value: &T) -> Result<usize> {
        let size = postcard::experimental::serialized_size(&(self.version, value))
            .map_err(|error| Error::Encode(error.to_string()))?;
        check_max(self.what, self.max, size)?;
        Ok(size)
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
    /// exactly what `bytes` encodes. The value is re-encoded against
    /// `bytes`, without a copy.
    pub(crate) fn finish<T: Serialize>(&self, value: &T, rest: &[u8], bytes: &[u8]) -> Result<()> {
        if !rest.is_empty()
            || postcard::serialize_with_flavor(&(self.version, value), Matches(bytes)) != Ok(true)
        {
            return Err(Error::NonCanonical);
        }
        Ok(())
    }

    /// Decodes a whole value: [`Detached::payload`] and [`decode_strict`].
    pub(crate) fn decode<T: Serialize + DeserializeOwned>(&self, bytes: &[u8]) -> Result<T> {
        decode_strict(self.payload(bytes)?)
    }
}

/// Declares [`Detached`] constants, one per row: `NAME: "what", version,
/// max;`. The version error is "unsupported {what} version".
macro_rules! detached {
    ($($(#[$attr:meta])* $vis:vis $name:ident: $what:literal, $version:expr, $max:expr;)+) => {
        $($(#[$attr])* $vis const $name: $crate::encoding::Detached = $crate::encoding::Detached {
            what: $what,
            version: $version,
            max: $max,
            unsupported: concat!("unsupported ", $what, " version"),
        };)+
    };
}
pub(crate) use detached;

/// An unversioned format: the canonical encoding of a value, bounded in
/// size. Decoding refuses an oversized input before decoding it.
pub(crate) struct Bounded {
    /// What the format holds, as an oversized input names it.
    pub what: &'static str,
    /// The largest encoding.
    pub max: usize,
}

impl Bounded {
    /// Encodes `value`, refusing an encoding over the bound.
    pub(crate) fn encode<T: Serialize>(&self, value: &T) -> Result<Vec<u8>> {
        let bytes = encode(value)?;
        check_max(self.what, self.max, bytes.len())?;
        Ok(bytes)
    }

    /// Decodes a whole value within the bound with [`decode_strict`].
    pub(crate) fn decode<T: Serialize + DeserializeOwned>(&self, bytes: &[u8]) -> Result<T> {
        check_max(self.what, self.max, bytes.len())?;
        decode_strict(bytes)
    }
}

/// A control frame family of the peer transport: a fixed prefix that the
/// sync format cannot start with, a version byte, and the canonical
/// encoding of one frame, bounded in size.
pub(crate) struct Family {
    /// The bytes every frame of the family starts with.
    pub prefix: &'static [u8],
    /// The version byte this build writes and reads.
    pub version: u8,
    /// The largest frame, prefix included.
    pub max: usize,
    /// What a frame is, as an oversized one names it.
    pub what: &'static str,
    /// The error for a frame of another family or version.
    pub unsupported: &'static str,
}

impl Family {
    /// True for the family, including versions this build cannot open.
    pub(crate) fn recognizes(&self, bytes: &[u8]) -> bool {
        bytes.starts_with(self.prefix)
    }

    /// Encodes one frame behind the prefix and version.
    pub(crate) fn encode<T: Serialize>(&self, frame: &T) -> Result<Vec<u8>> {
        let bytes = encode_frame(self.prefix, &(self.version, frame))?;
        check_max(self.what, self.max, bytes.len())?;
        Ok(bytes)
    }

    /// Decodes one complete frame of the supported version.
    pub(crate) fn decode<T: Serialize + DeserializeOwned>(&self, bytes: &[u8]) -> Result<T> {
        check_max(self.what, self.max, bytes.len())?;
        match bytes
            .strip_prefix(self.prefix)
            .and_then(<[u8]>::split_first)
        {
            Some((&version, body)) if version == self.version => decode_strict(body),
            _ => Err(Error::Invalid(self.unsupported)),
        }
    }
}

/// Declares [`Family`] constants, one per row: `NAME: prefix, version,
/// max, "what";`. The error for another family or version is
/// "unsupported {what}".
macro_rules! family {
    ($($(#[$attr:meta])* $vis:vis $name:ident: $prefix:expr, $version:expr, $max:expr, $what:literal;)+) => {
        $($(#[$attr])* $vis const $name: $crate::encoding::Family = $crate::encoding::Family {
            prefix: $prefix,
            version: $version,
            max: $max,
            what: $what,
            unsupported: concat!("unsupported ", $what),
        };)+
    };
}
pub(crate) use family;

/// Encodes `value`, followed by `true` when `flag` is set: the payload of
/// a statement whose version 2 appends one flag to the version 1
/// encoding. Without the flag the bytes are version 1's.
pub(crate) fn encode_flagged<T: Serialize>(value: &T, flag: bool) -> Result<Vec<u8>> {
    let bytes = encode(value)?;
    if flag {
        encode_after(bytes, &true)
    } else {
        Ok(bytes)
    }
}

/// Decodes what [`encode_flagged`] wrote: the value strictly, and whether
/// the flag follows it. A trailing `false` is not canonical: that value
/// is version 1.
pub(crate) fn decode_flagged<T: Serialize + DeserializeOwned>(bytes: &[u8]) -> Result<(T, bool)> {
    crate::keys::decode_named_recipients(false);
    let (_, rest) = take::<T>(bytes)?;
    let value = decode_strict(&bytes[..bytes.len() - rest.len()])?;
    if rest.is_empty() {
        return Ok((value, false));
    }
    if decode_strict::<bool>(rest)? {
        Ok((value, true))
    } else {
        Err(Error::NonCanonical)
    }
}

/// Decodes one value from the front of `bytes`, returning what follows.
pub(crate) fn take<'a, T: Deserialize<'a>>(bytes: &'a [u8]) -> Result<(T, &'a [u8])> {
    postcard::take_from_bytes(bytes).map_err(|error| Error::Decode(error.to_string()))
}

/// Decodes `count` values from the front of `bytes`. Postcard encodes a
/// sequence as its length followed by its entries: read the length with
/// [`take`] and bound it before calling this.
pub(crate) fn take_seq<'a, T: Deserialize<'a>>(
    mut bytes: &'a [u8],
    count: usize,
) -> Result<(Vec<T>, &'a [u8])> {
    let mut entries = Vec::with_capacity(count);
    for _ in 0..count {
        let (entry, rest) = take(bytes)?;
        entries.push(entry);
        bytes = rest;
    }
    Ok((entries, bytes))
}

#[cfg(test)]
mod tests {
    use serde::{Deserialize, Serialize};

    use super::*;

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Derived {
        bytes: Vec<u8>,
        maybe: Option<Vec<u8>>,
        digest: Vec<u8>,
    }

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct ByteStrings {
        #[serde(with = "airc_crypto::bytes")]
        bytes: Vec<u8>,
        #[serde(with = "airc_crypto::bytes::option")]
        maybe: Option<Vec<u8>>,
        digest: airc_crypto::DigestBytes,
    }

    #[test]
    fn byte_strings_keep_the_derived_encoding() {
        for len in [0, 1, 32, 127, 128, 300, 20_000] {
            let bytes: Vec<u8> = (0..len).map(|i| (i * 7) as u8).collect();
            let digest: Vec<u8> = bytes.iter().copied().take(64).collect();
            for maybe in [None, Some(bytes.clone())] {
                let derived = Derived {
                    bytes: bytes.clone(),
                    maybe: maybe.clone(),
                    digest: digest.clone(),
                };
                let strings = ByteStrings {
                    bytes: bytes.clone(),
                    maybe,
                    digest: airc_crypto::DigestBytes::new(&digest).unwrap(),
                };
                let encoded = encode(&derived).unwrap();
                assert_eq!(encode(&strings).unwrap(), encoded);
                assert_eq!(decode_strict::<ByteStrings>(&encoded).unwrap(), strings);
                assert_eq!(decode_strict::<Derived>(&encoded).unwrap(), derived);
            }
        }
        let long = Derived {
            bytes: Vec::new(),
            maybe: None,
            digest: vec![0; 65],
        };
        assert!(decode_strict::<ByteStrings>(&encode(&long).unwrap()).is_err());
    }

    #[test]
    fn strict_decoding_rejects_other_encodings_of_a_value() {
        let canonical = encode(&(300u32, vec![1u8, 2])).unwrap();
        assert_eq!(
            decode_strict::<(u32, Vec<u8>)>(&canonical).unwrap(),
            (300, vec![1, 2])
        );
        let mut trailing = canonical;
        trailing.push(0);
        assert!(decode_strict::<(u32, Vec<u8>)>(&trailing).is_err());
        // 0 as a two-byte varint.
        assert!(matches!(
            decode_strict::<u32>(&[0x80, 0x00]),
            Err(Error::NonCanonical)
        ));
        assert_eq!(
            encode_after(vec![9], &5u8).unwrap(),
            vec![9, 5],
            "the encoding follows the prefix"
        );
    }
}
