//! The mailbox's secret keys in its state directory: the endpoint key and
//! the peer authentication key. Each file is one format version byte and
//! the key, in clear, mode 0600.

use std::fs;
use std::io;
use std::path::Path;

use airc_crypto::suites::Hybrid;
use airc_crypto::{Entropy, OsEntropy, PublicKey, SecretKey, Suite};
use zeroize::Zeroizing;

use crate::Error;

/// Format version of `endpoint.key`.
const ENDPOINT_KEY_VERSION: u8 = 1;
/// Format version of `peer-auth.key`.
const PEER_AUTH_KEY_VERSION: u8 = 1;

/// The endpoint key file of a mailbox state directory.
pub(crate) const ENDPOINT_KEY: &str = "endpoint.key";
/// The peer authentication key file of a mailbox state directory.
pub(crate) const PEER_AUTH_KEY: &str = "peer-auth.key";

/// The bytes of a key file: its version, then `key`.
fn file(version: u8, key: &[u8]) -> Zeroizing<Vec<u8>> {
    let mut bytes = Zeroizing::new(Vec::with_capacity(key.len() + 1));
    bytes.push(version);
    bytes.extend_from_slice(key);
    bytes
}

/// The key held in `path` after its version byte, or `None` if there is no
/// file. A file of another version is refused with `invalid`.
fn read(path: &Path, version: u8, invalid: Error) -> Result<Option<Zeroizing<Vec<u8>>>, Error> {
    match fs::read(path).map(Zeroizing::new) {
        Ok(bytes) => match bytes.split_first() {
            Some((found, key)) if *found == version => Ok(Some(Zeroizing::new(key.to_vec()))),
            _ => Err(invalid),
        },
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// Reads the endpoint key at `path`, or writes a fresh one if `create`.
pub(crate) fn endpoint_key(path: &Path, create: bool) -> Result<Option<[u8; 32]>, Error> {
    if let Some(key) = read(path, ENDPOINT_KEY_VERSION, Error::EndpointKey)? {
        return <[u8; 32]>::try_from(key.as_slice())
            .map(Some)
            .map_err(|_| Error::EndpointKey);
    }
    if !create {
        return Ok(None);
    }
    let mut key = Zeroizing::new([0; 32]);
    OsEntropy.fill(&mut *key)?;
    airc_state::replace(path, &file(ENDPOINT_KEY_VERSION, &*key))?;
    Ok(Some(*key))
}

/// Reads the peer authentication key at `path`, a signing key of suite
/// `0x0003`, with its verification key; or writes a fresh one if `create`.
/// A directory of an earlier build has none: the first start of this build
/// creates it, and the endpoint stays the same.
pub(crate) fn peer_auth_key(
    path: &Path,
    create: bool,
) -> Result<Option<(SecretKey, PublicKey)>, Error> {
    if let Some(mut bytes) = read(path, PEER_AUTH_KEY_VERSION, Error::PeerAuthKey)? {
        // The key moves into the `SecretKey`, which clears it when dropped.
        let secret = SecretKey::new(Hybrid::ID, std::mem::take(&mut *bytes));
        let public = Hybrid.sig_public(&secret).map_err(|_| Error::PeerAuthKey)?;
        return Ok(Some((secret, public)));
    }
    if !create {
        return Ok(None);
    }
    let (secret, public) = Hybrid.sig_keygen(&mut OsEntropy)?;
    airc_state::replace(path, &file(PEER_AUTH_KEY_VERSION, secret.expose()))?;
    Ok(Some((secret, public)))
}
