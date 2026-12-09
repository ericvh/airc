//! `subs.json`: the sub-identities this daemon holds, with their secret
//! keys encrypted.
//!
//! The key that encrypts them is the suite hash of the main identity's
//! signing key under a domain of its own. Whoever can read the main
//! identity's keys can read these, and nobody else: the file is as
//! protected as `keys.json` is, by a passphrase, the credential store, or
//! the file mode alone.

use std::fs;
use std::io;

use airc_crypto::{Entropy, KemSecretKey, OsEntropy, Registry, SecretKey, SuiteId, SymmetricKey};
use serde::{Deserialize, Serialize};
use zeroize::{ZeroizeOnDrop, Zeroizing};

use super::{Error, Paths, io_at, replace, upgrade::version_of_json};
use crate::text::{hex, unhex};

/// Version of `subs.json`.
const VERSION: u32 = 1;

/// Domain of the key derivation, and associated data of each record.
const CONTEXT: &[u8] = b"airc sub-identity keys v1";

#[derive(Serialize, Deserialize)]
struct File {
    version: u32,
    subs: Vec<SubRecord>,
}

/// One sub-identity as stored.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SubRecord {
    /// Identity token.
    pub identity: String,
    /// Token of the channel it was admitted to.
    pub channel: String,
    /// Delegation token: its chain, ending in the latest sub-delegation.
    pub chain: String,
    /// Retry key of its admission, hexadecimal.
    pub idem: String,
    /// End of the latest sub-delegation, Unix milliseconds.
    pub expires_ms: u64,
    nonce: String,
    ciphertext: String,
}

/// Secret keys of a sub-identity, hexadecimal.
#[derive(Serialize, Deserialize, ZeroizeOnDrop)]
struct Secrets {
    identity: String,
    kem: String,
}

/// The stored sub-identities and the key that opens them.
pub struct SubStore {
    suite: SuiteId,
    key: SymmetricKey,
    removals_pending: bool,
    /// The records, in the order admitted.
    pub records: Vec<SubRecord>,
}

impl SubStore {
    /// Reads `subs.json` for the daemon whose identity key is `main`. Empty
    /// if the file does not exist.
    pub fn open(paths: &Paths, main: &SecretKey) -> Result<Self, Error> {
        let registry = Registry::default();
        let suite = registry.get(main.suite)?;
        let digest = suite.hash(&[CONTEXT, main.expose()]);
        let path = paths.subs();
        let key = digest
            .bytes
            .get(..32)
            .ok_or_else(|| Error::Malformed(path.clone()))?;
        let key = SymmetricKey::new(main.suite, key.to_vec());
        let records = Self::read(paths)?;
        Ok(Self {
            suite: main.suite,
            key,
            removals_pending: false,
            records,
        })
    }

    /// Validates the file format without using the identity's secret keys.
    pub fn validate(paths: &Paths) -> Result<(), Error> {
        Self::read(paths).map(drop)
    }

    fn read(paths: &Paths) -> Result<Vec<SubRecord>, Error> {
        let path = paths.subs();
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(io_at(&path)(e)),
        };
        match version_of_json(&path, &bytes, VERSION)? {
            VERSION => serde_json::from_slice::<File>(&bytes)
                .map(|file| file.subs)
                .map_err(|_| Error::Malformed(path)),
            _ => Err(Error::Malformed(path)),
        }
    }

    fn write(&mut self, paths: &Paths) -> Result<(), Error> {
        let file = File {
            version: VERSION,
            subs: self.records.clone(),
        };
        let json = serde_json::to_vec_pretty(&file).expect("sub-identities serialize");
        replace(&paths.subs(), &json)?;
        self.removals_pending = false;
        Ok(())
    }

    fn aad(identity: &str) -> Vec<u8> {
        [CONTEXT, identity.as_bytes()].concat()
    }

    /// The secret keys of a record. `None` if it does not open under this
    /// daemon's identity, as after that identity was replaced.
    pub fn keys(&self, record: &SubRecord) -> Option<(SecretKey, KemSecretKey)> {
        let registry = Registry::default();
        let suite = registry.get(self.suite).ok()?;
        let plain = Zeroizing::new(
            suite
                .open(
                    &self.key,
                    &unhex(&record.nonce)?,
                    &Self::aad(&record.identity),
                    &unhex(&record.ciphertext)?,
                )
                .ok()?,
        );
        let secrets: Secrets = serde_json::from_slice(&plain).ok()?;
        Some((
            SecretKey::new(self.suite, unhex(&secrets.identity)?),
            KemSecretKey::new(self.suite, unhex(&secrets.kem)?),
        ))
    }

    /// Adds a sub-identity and replaces the file.
    #[allow(clippy::too_many_arguments)]
    pub fn put(
        &mut self,
        paths: &Paths,
        identity: String,
        channel: String,
        chain: String,
        idem: String,
        expires_ms: u64,
        secret: &SecretKey,
        kem: &KemSecretKey,
    ) -> Result<(), Error> {
        let registry = Registry::default();
        let suite = registry.get(self.suite)?;
        let mut nonce = vec![0u8; suite.aead_nonce_len()];
        OsEntropy.fill(&mut nonce)?;
        let secrets = Secrets {
            identity: hex(secret.expose()),
            kem: hex(kem.expose()),
        };
        let plain = Zeroizing::new(serde_json::to_vec(&secrets).expect("secrets serialize"));
        let ciphertext = suite.seal(&self.key, &nonce, &Self::aad(&identity), &plain)?;
        self.records.retain(|record| record.identity != identity);
        self.records.push(SubRecord {
            identity,
            channel,
            chain,
            idem,
            expires_ms,
            nonce: hex(&nonce),
            ciphertext: hex(&ciphertext),
        });
        self.write(paths)
    }

    /// Records a renewal and replaces the file.
    pub fn renew(
        &mut self,
        paths: &Paths,
        identity: &str,
        chain: String,
        expires_ms: u64,
    ) -> Result<(), Error> {
        for record in &mut self.records {
            if record.identity == identity {
                record.chain.clone_from(&chain);
                record.expires_ms = expires_ms;
            }
        }
        self.write(paths)
    }

    /// Drops the records whose identity `gone` names and replaces the file
    /// if any was dropped.
    pub fn remove(&mut self, paths: &Paths, gone: impl Fn(&str) -> bool) -> Result<(), Error> {
        let before = self.records.len();
        self.records.retain(|record| !gone(&record.identity));
        self.removals_pending |= self.records.len() != before;
        self.retry_removals(paths)
    }

    pub(crate) fn retry_removals(&mut self, paths: &Paths) -> Result<(), Error> {
        if self.removals_pending {
            self.write(paths)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{Keys, scratch};

    #[test]
    fn removing_helper_keys_retries_after_a_failed_atomic_replace() {
        let (_directory, paths) = scratch("remove-helper-keys");
        let keys = Keys::create(&paths, None).unwrap();
        let mut store = SubStore::open(&paths, &keys.identity).unwrap();
        store
            .put(
                &paths,
                "helper".into(),
                "channel".into(),
                "chain".into(),
                "idem".into(),
                1000,
                &keys.identity,
                &keys.kem,
            )
            .unwrap();

        let file = paths.subs();
        let previous = paths.dir.join("previous-subs.json");
        fs::rename(&file, &previous).unwrap();
        fs::create_dir(&file).unwrap();
        assert!(
            store
                .remove(&paths, |identity| identity == "helper")
                .is_err()
        );
        assert!(store.records.is_empty());

        fs::remove_dir(&file).unwrap();
        fs::rename(previous, &file).unwrap();
        assert_eq!(
            SubStore::open(&paths, &keys.identity)
                .unwrap()
                .records
                .len(),
            1
        );
        store.retry_removals(&paths).unwrap();
        assert!(
            SubStore::open(&paths, &keys.identity)
                .unwrap()
                .records
                .is_empty()
        );
    }
}
