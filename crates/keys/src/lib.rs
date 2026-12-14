//! The key file of an identity (`keys.json`): its encoding, and the
//! lifecycle of the identity, KEM, endpoint, and peer authentication secret
//! keys. The keys are stored in clear, sealed under a passphrase with
//! Argon2id and the suite AEAD, or held in the system credential store.

use std::fs;
use std::path::PathBuf;

use airc_crypto::suites::{Classic, Hybrid};
use airc_crypto::{
    Entropy, KemPublicKey, KemSecretKey, OsEntropy, PublicKey, Registry, SecretKey, Suite, SuiteId,
};
use secrecy::{ExposeSecret, SecretString};
use zeroize::Zeroizing;

use airc_state::{Error, Paths, create_state_dir, io_at};

/// Lowercase hexadecimal, the form of keys in the file. The key file does
/// not depend on `airc-api`, whose `text::hex` this matches.
#[allow(
    clippy::disallowed_methods,
    reason = "airc-keys does not link airc-api"
)]
pub(crate) fn hex(bytes: &[u8]) -> String {
    ::hex::encode(bytes)
}

#[allow(
    clippy::disallowed_methods,
    reason = "airc-keys does not link airc-api"
)]
pub(crate) fn unhex(text: &str) -> Option<Vec<u8>> {
    ::hex::decode(text).ok()
}

mod credentials;
mod file;
use credentials::{
    CredentialRef, CredentialStore, SystemCredentials, passphrase_entries, passphrase_entry,
};
use file::{
    KDF_COST, KEY_FILE_VERSION, KeyDocument, KeyFile, SealedSecrets, Secrets, key_file_aad,
    passphrase_key, remove_clear_backups, write_key_file,
};

// Publish the reference and report whether the directory entry is durable.
type PublishCredential = fn(&Paths, &KeyFile, Option<(u32, &[u8])>) -> Result<bool, Error>;

fn publish_credential(
    paths: &Paths,
    file: &KeyFile,
    original: Option<(u32, &[u8])>,
) -> Result<bool, Error> {
    write_key_file(&paths.keys(), file, original)?;
    // Both replacement paths in airc-state already sync the parent on Unix.
    Ok(cfg!(unix))
}

/// A failure of the system credential store.
fn credential_store(error: keyring::Error) -> Error {
    Error::CredentialStore(Box::new(error))
}

/// The public keys in a state directory, readable without a passphrase.
#[derive(Clone, Debug)]
pub struct PublicKeys {
    /// Identity key.
    pub identity: PublicKey,
    /// KEM key.
    pub kem: KemPublicKey,
    /// Whether the secret keys are encrypted under a passphrase.
    pub protected: bool,
    /// Whether the secrets reside in the platform credential store.
    pub in_credential_store: bool,
    /// Peer authentication key of suite `0x0003`; none in a file of
    /// version 2 or earlier, which the next start of the daemon upgrades.
    pub peer_auth: Option<PublicKey>,
}

/// The secret keys of one daemon.
pub struct Keys {
    /// Identity signing key.
    pub identity: SecretKey,
    /// KEM key that channel keys are wrapped to.
    pub kem: KemSecretKey,
    /// iroh endpoint key.
    pub endpoint: [u8; 32],
    /// Peer authentication key: a signing key of suite `0x0003`.
    pub peer_auth: SecretKey,
}

/// A fresh peer authentication key.
fn new_peer_auth() -> Result<SecretKey, Error> {
    Ok(Hybrid.sig_keygen(&mut OsEntropy)?.0)
}

impl Keys {
    /// Creates the directory with mode 0700 and writes fresh keys of suite
    /// `0x0001` with mode 0600, encrypted if a passphrase is given. Fails
    /// if keys exist.
    pub fn create(paths: &Paths, passphrase: Option<&SecretString>) -> Result<Self, Error> {
        Self::create_with_suite(paths, Classic::ID, passphrase)
    }

    /// Creates a fresh identity using the selected suite.
    pub fn create_with_suite(
        paths: &Paths,
        suite: SuiteId,
        passphrase: Option<&SecretString>,
    ) -> Result<Self, Error> {
        create_state_dir(&paths.dir).map_err(io_at(&paths.dir))?;
        let _lock = key_update_lock(paths)?;
        let keys = Self::new_identity(paths, suite)?;
        keys.write(paths, passphrase, Some(false), KDF_COST, None)?;
        Ok(keys)
    }

    /// Creates an identity with its private keys in the system credential store.
    pub fn create_in_credential_store(paths: &Paths, suite: SuiteId) -> Result<Self, Error> {
        create_state_dir(&paths.dir).map_err(io_at(&paths.dir))?;
        let _lock = key_update_lock(paths)?;
        let keys = Self::new_identity(paths, suite)?;
        keys.write_credentials(paths, &SystemCredentials, None, publish_credential)?;
        Ok(keys)
    }

    fn new_identity(paths: &Paths, suite: SuiteId) -> Result<Self, Error> {
        let path = paths.keys();
        if path.exists() {
            return Err(Error::Initialized(paths.dir.clone()));
        }
        let registry = Registry::default();
        let suite = registry.get(suite)?;
        let (identity, _) = suite.sig_keygen(&mut OsEntropy)?;
        let (kem, _) = suite.kem_keygen(&mut OsEntropy)?;
        let mut endpoint = [0u8; 32];
        OsEntropy.fill(&mut endpoint)?;
        Ok(Self {
            identity,
            kem,
            endpoint,
            peer_auth: new_peer_auth()?,
        })
    }

    fn file_parts(&self) -> Result<(KeyFile, Secrets), Error> {
        let registry = Registry::default();
        let suite = registry.get(self.identity.suite)?;
        let file = KeyFile {
            version: KEY_FILE_VERSION,
            suite: suite.id().0,
            identity: hex(&suite.sig_public(&self.identity)?.bytes),
            kem: hex(&suite.kem_public(&self.kem)?.bytes),
            peer_auth: Some(hex(&Hybrid.sig_public(&self.peer_auth)?.bytes)),
            secrets: None,
            sealed: None,
            credential: None,
            passphrase_in_store: None,
        };
        let secrets = Secrets {
            identity: hex(self.identity.expose()),
            kem: hex(self.kem.expose()),
            endpoint: hex(&self.endpoint),
            peer_auth: Some(hex(self.peer_auth.expose())),
        };
        Ok((file, secrets))
    }

    /// Writes the key file, replacing an existing one atomically.
    fn write(
        &self,
        paths: &Paths,
        passphrase: Option<&SecretString>,
        passphrase_in_store: Option<bool>,
        cost: (u32, u32, u32),
        original: Option<(u32, &[u8])>,
    ) -> Result<(), Error> {
        let registry = Registry::default();
        let suite = registry.get(self.identity.suite)?;
        let (mut file, secrets) = self.file_parts()?;
        let path = paths.keys();
        match passphrase {
            None => file.secrets = Some(secrets),
            Some(passphrase) => {
                file.passphrase_in_store = passphrase_in_store;
                let mut salt = [0u8; 16];
                OsEntropy.fill(&mut salt)?;
                let mut nonce = vec![0u8; suite.aead_nonce_len()];
                OsEntropy.fill(&mut nonce)?;
                let mut sealed = SealedSecrets {
                    salt: hex(&salt),
                    memory_kib: cost.0,
                    iterations: cost.1,
                    parallelism: cost.2,
                    nonce: hex(&nonce),
                    ciphertext: String::new(),
                };
                let key = passphrase_key(suite.id(), passphrase, &sealed, &path)?;
                let plain =
                    Zeroizing::new(serde_json::to_vec(&secrets).expect("secrets serialize"));
                sealed.ciphertext = hex(&suite.seal(&key, &nonce, &key_file_aad(&file), &plain)?);
                file.sealed = Some(sealed);
            }
        }
        write_key_file(&path, &file, original)
    }

    /// Reads the public keys. Needs no passphrase.
    pub fn public(paths: &Paths) -> Result<PublicKeys, Error> {
        let file = Self::read_file(paths)?;
        let malformed = || Error::Malformed(paths.keys());
        let suite = SuiteId(file.suite);
        let peer_auth = file
            .peer_auth
            .as_deref()
            .map(|key| unhex(key).map(|bytes| PublicKey::new(Hybrid::ID, bytes)))
            .map(|key| key.ok_or_else(malformed))
            .transpose()?;
        Ok(PublicKeys {
            identity: PublicKey::new(suite, unhex(&file.identity).ok_or_else(malformed)?),
            kem: KemPublicKey::new(suite, unhex(&file.kem).ok_or_else(malformed)?),
            protected: file.sealed.is_some(),
            in_credential_store: file.credential.is_some(),
            peer_auth,
        })
    }

    /// Reads the secret keys. Protected keys need their passphrase.
    ///
    /// A file of an earlier version is upgraded first: a fresh peer
    /// authentication key is generated and the file is written in the
    /// current version under the same protection, keeping the original as
    /// `keys.json.vN`.
    pub fn load(paths: &Paths, passphrase: Option<&SecretString>) -> Result<Self, Error> {
        Self::load_with(paths, passphrase, &SystemCredentials, publish_credential)
    }

    fn load_with(
        paths: &Paths,
        passphrase: Option<&SecretString>,
        credentials: &impl CredentialStore,
        publish: PublishCredential,
    ) -> Result<Self, Error> {
        let document = Self::read_document(paths)?;
        if document.original.is_none() {
            return Self::load_from_file(paths, &document.file, passphrase, credentials);
        }
        // Read again under the lock: another process may have upgraded.
        let _lock = key_update_lock(paths)?;
        let document = Self::read_document(paths)?;
        let keys = Self::load_from_file(paths, &document.file, passphrase, credentials)?;
        if document.original.is_some() {
            keys.rewrite(paths, &document, passphrase, credentials, publish)?;
        }
        Ok(keys)
    }

    /// Writes these keys in place of `document` under the same protection:
    /// in clear, sealed under `passphrase` at the file's cost, or in the
    /// credential store.
    fn rewrite(
        &self,
        paths: &Paths,
        document: &KeyDocument,
        passphrase: Option<&SecretString>,
        credentials: &impl CredentialStore,
        publish: PublishCredential,
    ) -> Result<(), Error> {
        let file = &document.file;
        let original = document.legacy_bytes();
        match (&file.sealed, &file.credential) {
            (Some(sealed), _) => {
                let passphrase = passphrase.ok_or_else(|| Error::Locked(paths.dir.clone()))?;
                let cost = (sealed.memory_kib, sealed.iterations, sealed.parallelism);
                self.write(
                    paths,
                    Some(passphrase),
                    file.passphrase_in_store,
                    cost,
                    original,
                )
            }
            (None, Some(reference)) => {
                if self.write_credentials(paths, credentials, original, publish)? {
                    credentials.delete(reference);
                }
                Ok(())
            }
            (None, None) => self.write(paths, None, None, KDF_COST, original),
        }
    }

    /// Replaces the peer authentication key with a fresh one and writes the
    /// key file under the same protection. Returns the new keys.
    pub fn rotate_peer_auth(
        paths: &Paths,
        passphrase: Option<&SecretString>,
    ) -> Result<Self, Error> {
        Self::rotate_peer_auth_with(paths, passphrase, &SystemCredentials, publish_credential)
    }

    fn rotate_peer_auth_with(
        paths: &Paths,
        passphrase: Option<&SecretString>,
        credentials: &impl CredentialStore,
        publish: PublishCredential,
    ) -> Result<Self, Error> {
        let _lock = key_update_lock(paths)?;
        let document = Self::read_document(paths)?;
        let mut keys = Self::load_from_file(paths, &document.file, passphrase, credentials)?;
        keys.peer_auth = new_peer_auth()?;
        keys.rewrite(paths, &document, passphrase, credentials, publish)?;
        Ok(keys)
    }

    fn load_from_file(
        paths: &Paths,
        file: &KeyFile,
        passphrase: Option<&SecretString>,
        credentials: &impl CredentialStore,
    ) -> Result<Self, Error> {
        let path = paths.keys();
        let malformed = || Error::Malformed(path.clone());
        let decoded;
        let secrets = match (&file.secrets, &file.sealed, &file.credential) {
            (Some(secrets), _, _) => secrets,
            (None, Some(sealed), _) => {
                let passphrase = passphrase.ok_or_else(|| Error::Locked(paths.dir.clone()))?;
                let registry = Registry::default();
                let suite = registry.get(SuiteId(file.suite))?;
                let key = passphrase_key(suite.id(), passphrase, sealed, &path)?;
                let nonce = unhex(&sealed.nonce).ok_or_else(malformed)?;
                let ciphertext = unhex(&sealed.ciphertext).ok_or_else(malformed)?;
                let plain = Zeroizing::new(
                    suite
                        .open(&key, &nonce, &key_file_aad(file), &ciphertext)
                        .map_err(|_| Error::Passphrase)?,
                );
                decoded = serde_json::from_slice::<Secrets>(&plain).map_err(|_| malformed())?;
                &decoded
            }
            (None, None, Some(reference)) => {
                let plain = Zeroizing::new(credentials.get(reference).map_err(credential_store)?);
                decoded = serde_json::from_slice::<Secrets>(&plain).map_err(|_| malformed())?;
                &decoded
            }
            (None, None, None) => return Err(malformed()),
        };
        let suite = SuiteId(file.suite);
        // A file of version 2 or earlier has no peer authentication key;
        // its upgrade writes the one generated here.
        let peer_auth = match (&secrets.peer_auth, file.version) {
            (Some(key), KEY_FILE_VERSION) => {
                SecretKey::new(Hybrid::ID, unhex(key).ok_or_else(malformed)?)
            }
            (None, version) if version < KEY_FILE_VERSION => new_peer_auth()?,
            _ => return Err(malformed()),
        };
        let keys = Self {
            identity: SecretKey::new(suite, unhex(&secrets.identity).ok_or_else(malformed)?),
            kem: KemSecretKey::new(suite, unhex(&secrets.kem).ok_or_else(malformed)?),
            endpoint: unhex(&secrets.endpoint)
                .and_then(|b| b.try_into().ok())
                .ok_or_else(malformed)?,
            peer_auth,
        };
        let derived = Hybrid
            .sig_public(&keys.peer_auth)
            .map_err(|_| malformed())?;
        if file
            .peer_auth
            .as_ref()
            .is_some_and(|public| hex(&derived.bytes) != *public)
        {
            return Err(malformed());
        }
        if file.credential.is_some() {
            let registry = Registry::default();
            let suite = registry.get(suite)?;
            let identity = suite.sig_public(&keys.identity)?;
            let kem = suite.kem_public(&keys.kem)?;
            if hex(&identity.bytes) != file.identity || hex(&kem.bytes) != file.kem {
                return Err(malformed());
            }
        }
        Ok(keys)
    }

    /// Rewrites the key file under another passphrase, or under none. Under
    /// a passphrase, upgrade backups that hold the secret keys in clear are
    /// removed; the paths removed are returned.
    pub fn protect(
        paths: &Paths,
        current: Option<&SecretString>,
        new: Option<&SecretString>,
    ) -> Result<Vec<PathBuf>, Error> {
        let _lock = key_update_lock(paths)?;
        let document = Self::read_document(paths)?;
        let file = &document.file;
        Self::load_from_file(paths, file, current, &SystemCredentials)?.write(
            paths,
            new,
            Some(false),
            KDF_COST,
            document.legacy_bytes(),
        )?;
        if sync_key_directory(paths)? {
            retire_credentials(file);
        }
        if new.is_none() {
            return Ok(Vec::new());
        }
        remove_clear_backups(paths)
    }

    /// Reads a stored key-file passphrase when the file allows that source.
    pub fn stored_passphrase(paths: &Paths) -> Result<Option<SecretString>, Error> {
        let file = Self::read_file(paths)?;
        if file.sealed.is_none() || file.passphrase_in_store == Some(false) {
            return Ok(None);
        }
        Ok(passphrase_entries(&file)
            .find_map(|entry| entry.get_password().ok().map(SecretString::from)))
    }

    /// Protects the key file with a credential-store passphrase. An already
    /// encrypted file keeps its current passphrase through the transition.
    /// Upgrade backups that hold the secret keys in clear are removed; the
    /// paths removed are returned.
    pub fn protect_with_stored_passphrase(
        paths: &Paths,
        current: Option<&SecretString>,
    ) -> Result<Vec<PathBuf>, Error> {
        let _lock = key_update_lock(paths)?;
        let document = Self::read_document(paths)?;
        let file = &document.file;
        let keys = Self::load_from_file(paths, file, current, &SystemCredentials)?;
        let generated;
        let passphrase = if file.sealed.is_some() {
            current.ok_or_else(|| Error::Locked(paths.dir.clone()))?
        } else {
            let mut bytes = Zeroizing::new([0u8; 32]);
            OsEntropy.fill(&mut *bytes)?;
            generated = SecretString::from(hex(&bytes[..]));
            &generated
        };
        passphrase_entry(file)
            .map_err(credential_store)?
            .set_password(passphrase.expose_secret())
            .map_err(credential_store)?;
        keys.write(
            paths,
            Some(passphrase),
            Some(true),
            KDF_COST,
            document.legacy_bytes(),
        )?;
        if sync_key_directory(paths)?
            && let Some(reference) = &file.credential
        {
            SystemCredentials.delete(reference);
        }
        remove_clear_backups(paths)
    }

    /// Moves the existing secrets into the platform credential store.
    /// Upgrade backups that hold the secret keys in clear are removed; the
    /// paths removed are returned.
    pub fn move_to_credential_store(
        paths: &Paths,
        passphrase: Option<&SecretString>,
    ) -> Result<Vec<PathBuf>, Error> {
        Self::move_to_credentials(paths, passphrase, &SystemCredentials)
    }

    fn move_to_credentials(
        paths: &Paths,
        passphrase: Option<&SecretString>,
        credentials: &impl CredentialStore,
    ) -> Result<Vec<PathBuf>, Error> {
        let _lock = key_update_lock(paths)?;
        let document = Self::read_document(paths)?;
        let file = &document.file;
        let keys = Self::load_from_file(paths, file, passphrase, credentials)?;
        if file.credential.is_some() {
            return remove_clear_backups(paths);
        }
        let durable = keys.write_credentials(
            paths,
            credentials,
            document.legacy_bytes(),
            publish_credential,
        )?;
        if durable && file.sealed.is_some() && file.passphrase_in_store != Some(false) {
            for entry in passphrase_entries(file) {
                let _ = entry.delete_credential();
            }
        }
        remove_clear_backups(paths)
    }

    fn write_credentials(
        &self,
        paths: &Paths,
        credentials: &impl CredentialStore,
        original: Option<(u32, &[u8])>,
        publish: PublishCredential,
    ) -> Result<bool, Error> {
        let (mut file, secrets) = self.file_parts()?;
        let reference = CredentialRef::generate()?;
        let plain = Zeroizing::new(serde_json::to_vec(&secrets).expect("keys serialize"));
        credentials
            .put(&reference, &plain)
            .map_err(credential_store)?;
        file.credential = Some(reference.clone());
        publish(paths, &file, original).inspect_err(|_| {
            // A directory flush can fail after the rename. Under the writer
            // lock, discard only an entry the visible file cannot need.
            let unused = match Self::read_file(paths) {
                Ok(visible) => visible.credential.as_ref() != Some(&reference),
                Err(Error::Uninitialized(_)) => true,
                Err(_) => false,
            };
            if unused {
                credentials.delete(&reference);
            }
        })
    }
}

fn retire_credentials(file: &KeyFile) {
    if let Some(reference) = &file.credential {
        SystemCredentials.delete(reference);
    }
    if file.sealed.is_some() && file.passphrase_in_store != Some(false) {
        for entry in passphrase_entries(file) {
            let _ = entry.delete_credential();
        }
    }
}

#[cfg(unix)]
pub(crate) fn sync_key_directory(paths: &Paths) -> Result<bool, Error> {
    fs::File::open(&paths.dir)
        .and_then(|directory| directory.sync_all())
        .map_err(io_at(&paths.dir))?;
    Ok(true)
}

#[cfg(not(unix))]
pub(crate) fn sync_key_directory(_paths: &Paths) -> Result<bool, Error> {
    // The old credential remains useful if the destination rename rolls back.
    Ok(false)
}

fn key_update_lock(paths: &Paths) -> Result<fs::File, Error> {
    airc_state::upgrade::lock(&paths.dir.join("keys.lock"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file::V2;

    fn scratch(name: &str) -> (tempfile::TempDir, Paths) {
        let temp = tempfile::Builder::new()
            .prefix(&format!("airc-keys-{name}-"))
            .tempdir()
            .unwrap();
        let paths = Paths::at(temp.path().join("state"));
        (temp, paths)
    }

    const LEGACY_KEYS: &[u8] = br#"{
  "suite": 1,
  "identity": "1111111111111111111111111111111111111111111111111111111111111111",
  "kem": "2222222222222222222222222222222222222222222222222222222222222222",
  "endpoint": "3333333333333333333333333333333333333333333333333333333333333333"
}"#;

    fn write_legacy_keys(paths: &Paths) {
        create_state_dir(&paths.dir).unwrap();
        fs::write(paths.keys(), LEGACY_KEYS).unwrap();
    }

    #[test]
    fn concurrent_upgrades_keep_one_original_and_one_current_file() {
        let (_temp, paths) = scratch("legacy-keys");
        write_legacy_keys(&paths);
        let backup = paths.dir.join("keys.json.v1");
        let public = Keys::public(&paths).unwrap();
        // Both starts may see the older file. Only the first writer needs
        // to change it; a later lock holder reads the current file again.
        let ready = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            for _ in 0..2 {
                scope.spawn(|| {
                    ready.wait();
                    Keys::upgrade(&paths).unwrap();
                });
            }
        });

        let current = fs::read(paths.keys()).unwrap();
        let file: KeyFile = serde_json::from_slice(&current).unwrap();
        assert_eq!(file.version, KEY_FILE_VERSION);
        assert_eq!(file.identity, hex(&public.identity.bytes));
        assert_eq!(file.kem, hex(&public.kem.bytes));
        assert!(fs::read(&backup).unwrap() == LEGACY_KEYS);
    }

    /// Credentials by entry name.
    #[derive(Default)]
    struct Entries {
        data: std::cell::RefCell<std::collections::BTreeMap<String, Zeroizing<Vec<u8>>>>,
        refuse: bool,
    }

    impl CredentialStore for Entries {
        fn get(&self, reference: &CredentialRef) -> keyring::Result<Vec<u8>> {
            self.data
                .borrow()
                .get(reference.id())
                .map(|bytes| bytes.to_vec())
                .ok_or(keyring::Error::NoEntry)
        }

        fn put(&self, reference: &CredentialRef, bytes: &[u8]) -> keyring::Result<()> {
            if self.refuse {
                return Err(keyring::Error::NoDefaultStore);
            }
            self.data
                .borrow_mut()
                .insert(reference.id().to_owned(), Zeroizing::new(bytes.to_vec()));
            Ok(())
        }

        fn delete(&self, reference: &CredentialRef) {
            self.data.borrow_mut().remove(reference.id());
        }
    }

    /// Writes `keys` as version 2 wrote them, without the peer
    /// authentication key, under the protection given.
    fn write_v2(
        paths: &Paths,
        keys: &Keys,
        passphrase: Option<&SecretString>,
        credentials: Option<&Entries>,
    ) -> Vec<u8> {
        let (mut file, mut secrets) = keys.file_parts().unwrap();
        file.version = V2;
        file.peer_auth = None;
        secrets.peer_auth = None;
        let plain = Zeroizing::new(serde_json::to_vec(&secrets).unwrap());
        match (passphrase, credentials) {
            (Some(passphrase), _) => {
                let mut sealed = SealedSecrets {
                    salt: hex(&[1; 16]),
                    memory_kib: 64,
                    iterations: 1,
                    parallelism: 1,
                    nonce: hex(&[2; 12]),
                    ciphertext: String::new(),
                };
                let registry = Registry::default();
                let suite = registry.get(keys.identity.suite).unwrap();
                let key = passphrase_key(suite.id(), passphrase, &sealed, &paths.keys()).unwrap();
                sealed.ciphertext = hex(&suite
                    .seal(&key, &[2; 12], &key_file_aad(&file), &plain)
                    .unwrap());
                file.sealed = Some(sealed);
                file.passphrase_in_store = Some(false);
            }
            (None, Some(credentials)) => {
                let reference = CredentialRef::generate().unwrap();
                credentials.put(&reference, &plain).unwrap();
                file.credential = Some(reference);
            }
            (None, None) => file.secrets = Some(secrets),
        }
        let bytes = serde_json::to_vec_pretty(&file).unwrap();
        create_state_dir(&paths.dir).unwrap();
        fs::write(paths.keys(), &bytes).unwrap();
        bytes
    }

    mod behaviour;
}
