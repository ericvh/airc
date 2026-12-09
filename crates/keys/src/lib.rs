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
        keys.write_credentials(paths, &SystemCredentials, None)?;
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
        Self::load_with(paths, passphrase, &SystemCredentials)
    }

    fn load_with(
        paths: &Paths,
        passphrase: Option<&SecretString>,
        credentials: &impl CredentialStore,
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
            keys.rewrite(paths, &document, passphrase, credentials)?;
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
                if self.write_credentials(paths, credentials, original)? {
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
        Self::rotate_peer_auth_with(paths, passphrase, &SystemCredentials)
    }

    fn rotate_peer_auth_with(
        paths: &Paths,
        passphrase: Option<&SecretString>,
        credentials: &impl CredentialStore,
    ) -> Result<Self, Error> {
        let _lock = key_update_lock(paths)?;
        let document = Self::read_document(paths)?;
        let mut keys = Self::load_from_file(paths, &document.file, passphrase, credentials)?;
        keys.peer_auth = new_peer_auth()?;
        keys.rewrite(paths, &document, passphrase, credentials)?;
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
        let durable = keys.write_credentials(paths, credentials, document.legacy_bytes())?;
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
    ) -> Result<bool, Error> {
        let (mut file, secrets) = self.file_parts()?;
        let reference = CredentialRef::generate()?;
        let plain = Zeroizing::new(serde_json::to_vec(&secrets).expect("keys serialize"));
        credentials
            .put(&reference, &plain)
            .map_err(credential_store)?;
        file.credential = Some(reference.clone());
        if let Err(error) = write_key_file(&paths.keys(), &file, original) {
            credentials.delete(&reference);
            return Err(error);
        }
        sync_key_directory(paths)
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
    fn historical_keys_open_without_writes_and_upgrade_with_one_backup() {
        let (_temp, paths) = scratch("legacy-keys");
        write_legacy_keys(&paths);
        let backup = paths.dir.join("keys.json.v1");
        let public = Keys::public(&paths).unwrap();
        let registry = Registry::default();
        let suite = registry.get(Classic::ID).unwrap();
        let legacy_identity = SecretKey::new(Classic::ID, vec![0x11; 32]);
        let legacy_kem = KemSecretKey::new(Classic::ID, vec![0x22; 32]);
        assert_eq!(public.identity, suite.sig_public(&legacy_identity).unwrap());
        assert_eq!(public.kem, suite.kem_public(&legacy_kem).unwrap());
        assert!(!public.protected && !public.in_credential_store);
        assert_eq!(public.peer_auth, None);
        assert_eq!(fs::read(paths.keys()).unwrap(), LEGACY_KEYS);
        assert!(!paths.dir.join("keys.lock").exists());
        assert!(!backup.exists());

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
        let stored = Keys::load(&paths, None).unwrap();
        assert_eq!(stored.identity.expose(), &[0x11; 32]);
        assert_eq!(stored.kem.expose(), &[0x22; 32]);
        assert_eq!(stored.endpoint, [0x33; 32]);
        assert_eq!(
            Keys::public(&paths).unwrap().peer_auth,
            Some(Hybrid.sig_public(&stored.peer_auth).unwrap())
        );
        assert_eq!(fs::read(&backup).unwrap(), LEGACY_KEYS);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;

            assert_eq!(
                fs::metadata(&backup).unwrap().permissions().mode() & 0o777,
                0o600
            );
            assert_eq!(
                fs::metadata(paths.keys()).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        Keys::upgrade(&paths).unwrap();
        assert_eq!(fs::read(paths.keys()).unwrap(), current);
        assert_eq!(fs::read(&backup).unwrap(), LEGACY_KEYS);
    }

    #[test]
    fn bad_versions_and_corrupt_legacy_keys_are_left_in_place() {
        let (_temp, paths) = scratch("bad-legacy-keys");
        write_legacy_keys(&paths);
        let backup = paths.dir.join("keys.json.v1");
        for source in [
            br#"{"version": null, "suite": 1}"#.as_slice(),
            br#"{"version": 1, "suite": 1}"#,
            br#"{"suite": 1, "identity": "00", "kem": "00", "endpoint": "00"}"#,
        ] {
            fs::write(paths.keys(), source).unwrap();
            assert!(matches!(Keys::upgrade(&paths), Err(Error::Malformed(_))));
            assert_eq!(fs::read(paths.keys()).unwrap(), source);
            assert!(!backup.exists());
        }
        let future = br#"{"version": 4, "unknown": {"secret": "future format"}}"#;
        fs::write(paths.keys(), future).unwrap();
        assert!(matches!(
            Keys::upgrade(&paths),
            Err(Error::NewerVersion {
                found: 4,
                supported: KEY_FILE_VERSION,
                ..
            })
        ));
        assert_eq!(fs::read(paths.keys()).unwrap(), future);
        assert!(!backup.exists());
    }

    /// Credentials by entry name.
    #[derive(Default)]
    struct Entries(std::cell::RefCell<std::collections::BTreeMap<String, Zeroizing<Vec<u8>>>>);

    impl CredentialStore for Entries {
        fn get(&self, reference: &CredentialRef) -> keyring::Result<Vec<u8>> {
            self.0
                .borrow()
                .get(reference.id())
                .map(|bytes| bytes.to_vec())
                .ok_or(keyring::Error::NoEntry)
        }

        fn put(&self, reference: &CredentialRef, bytes: &[u8]) -> keyring::Result<()> {
            self.0
                .borrow_mut()
                .insert(reference.id().to_owned(), Zeroizing::new(bytes.to_vec()));
            Ok(())
        }

        fn delete(&self, reference: &CredentialRef) {
            self.0.borrow_mut().remove(reference.id());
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
                let key = passphrase_key(Classic::ID, passphrase, &sealed, &paths.keys()).unwrap();
                sealed.ciphertext = hex(&Classic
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

    fn assert_upgraded(paths: &Paths, before: &Keys, after: &Keys, original: &[u8]) {
        assert_eq!(after.identity.expose(), before.identity.expose());
        assert_eq!(after.kem.expose(), before.kem.expose());
        assert_eq!(after.endpoint, before.endpoint);
        let file = Keys::read_file(paths).unwrap();
        assert_eq!(file.version, KEY_FILE_VERSION);
        assert_eq!(
            Keys::public(paths).unwrap().peer_auth,
            Some(Hybrid.sig_public(&after.peer_auth).unwrap())
        );
        assert_eq!(fs::read(paths.dir.join("keys.json.v2")).unwrap(), original);
    }

    #[test]
    fn version_2_keys_in_clear_gain_a_peer_authentication_key_on_upgrade() {
        let (_temp, paths) = scratch("v2-clear");
        let keys = Keys::new_identity(&paths, Classic::ID).unwrap();
        let original = write_v2(&paths, &keys, None, None);
        assert_eq!(Keys::public(&paths).unwrap().peer_auth, None);
        assert_eq!(fs::read(paths.keys()).unwrap(), original);

        Keys::upgrade(&paths).unwrap();
        let upgraded = Keys::load(&paths, None).unwrap();
        assert_upgraded(&paths, &keys, &upgraded, &original);
        assert!(Keys::read_file(&paths).unwrap().secrets.is_some());
        // The key is kept from then on.
        let current = fs::read(paths.keys()).unwrap();
        let again = Keys::load(&paths, None).unwrap();
        assert_eq!(again.peer_auth.expose(), upgraded.peer_auth.expose());
        assert_eq!(fs::read(paths.keys()).unwrap(), current);
    }

    #[test]
    fn version_2_sealed_keys_upgrade_when_opened_with_their_passphrase() {
        let (_temp, paths) = scratch("v2-sealed");
        let keys = Keys::new_identity(&paths, Classic::ID).unwrap();
        let passphrase = SecretString::from("v2 passphrase");
        let original = write_v2(&paths, &keys, Some(&passphrase), None);

        // Without the passphrase nothing can be sealed, so nothing changes.
        Keys::upgrade(&paths).unwrap();
        assert!(matches!(Keys::load(&paths, None), Err(Error::Locked(_))));
        assert!(matches!(
            Keys::load(&paths, Some(&"wrong".into())),
            Err(Error::Passphrase)
        ));
        assert_eq!(fs::read(paths.keys()).unwrap(), original);

        let upgraded = Keys::load(&paths, Some(&passphrase)).unwrap();
        assert_upgraded(&paths, &keys, &upgraded, &original);
        let file = Keys::read_file(&paths).unwrap();
        assert!(file.secrets.is_none() && file.sealed.is_some());
        assert_eq!(file.passphrase_in_store, Some(false));
        assert!(
            !fs::read_to_string(paths.keys())
                .unwrap()
                .contains(&hex(upgraded.peer_auth.expose()))
        );
        let reopened = Keys::load(&paths, Some(&passphrase)).unwrap();
        assert_eq!(reopened.peer_auth.expose(), upgraded.peer_auth.expose());
    }

    #[test]
    fn version_2_keys_in_the_credential_store_upgrade_into_a_new_entry() {
        let (_temp, paths) = scratch("v2-credentials");
        let keys = Keys::new_identity(&paths, Classic::ID).unwrap();
        let store = Entries::default();
        let original = write_v2(&paths, &keys, None, Some(&store));
        let upgraded = Keys::load_with(&paths, None, &store).unwrap();
        assert_upgraded(&paths, &keys, &upgraded, &original);
        let file = Keys::read_file(&paths).unwrap();
        assert!(file.secrets.is_none() && file.sealed.is_none());
        // The former entry is gone; the new one holds the key.
        assert_eq!(store.0.borrow().len(), 1);
        let reopened = Keys::load_with(&paths, None, &store).unwrap();
        assert_eq!(reopened.peer_auth.expose(), upgraded.peer_auth.expose());
    }

    #[test]
    fn protection_removes_upgrade_backups_that_hold_secrets_in_clear() {
        // A version 2 file in clear, upgraded, then sealed.
        let (_temp, paths) = scratch("clear-backup-v2");
        let keys = Keys::new_identity(&paths, Classic::ID).unwrap();
        write_v2(&paths, &keys, None, None);
        Keys::upgrade(&paths).unwrap();
        let backup = paths.dir.join("keys.json.v2");
        assert!(backup.exists());
        // Unprotecting keeps the backup: the keys stay in clear.
        assert!(Keys::protect(&paths, None, None).unwrap().is_empty());
        assert!(backup.exists());
        let passphrase = SecretString::from("seal the backup too");
        assert_eq!(
            Keys::protect(&paths, None, Some(&passphrase)).unwrap(),
            std::slice::from_ref(&backup)
        );
        assert!(!backup.exists());
        Keys::load(&paths, Some(&passphrase)).unwrap();

        // An unversioned file sealed directly: its upgrade backup is
        // written and removed by the same call.
        let (_temp, paths) = scratch("clear-backup-v1");
        write_legacy_keys(&paths);
        let backup = paths.dir.join("keys.json.v1");
        assert_eq!(
            Keys::protect(&paths, None, Some(&passphrase)).unwrap(),
            std::slice::from_ref(&backup)
        );
        assert!(!backup.exists());

        // Moving clear keys to the credential store.
        let (_temp, paths) = scratch("clear-backup-store");
        write_legacy_keys(&paths);
        Keys::upgrade(&paths).unwrap();
        let backup = paths.dir.join("keys.json.v1");
        assert!(backup.exists());
        let store = Entries::default();
        assert_eq!(
            Keys::move_to_credentials(&paths, None, &store).unwrap(),
            std::slice::from_ref(&backup)
        );
        assert!(!backup.exists());

        // A sealed backup is kept.
        let (_temp, paths) = scratch("sealed-backup");
        let keys = Keys::new_identity(&paths, Classic::ID).unwrap();
        let old = SecretString::from("old passphrase");
        write_v2(&paths, &keys, Some(&old), None);
        Keys::load(&paths, Some(&old)).unwrap();
        let backup = paths.dir.join("keys.json.v2");
        assert!(backup.exists());
        assert!(
            Keys::protect(&paths, Some(&old), Some(&passphrase))
                .unwrap()
                .is_empty()
        );
        assert!(backup.exists());
    }

    #[test]
    fn rotation_replaces_only_the_peer_authentication_key() {
        let (_temp, paths) = scratch("rotate-peer-auth");
        let passphrase = SecretString::from("rotation passphrase");
        let created = Keys::create(&paths, None).unwrap();
        created
            .write(&paths, Some(&passphrase), Some(false), (64, 1, 1), None)
            .unwrap();
        let rotated = Keys::rotate_peer_auth(&paths, Some(&passphrase)).unwrap();
        assert_ne!(rotated.peer_auth.expose(), created.peer_auth.expose());
        assert_eq!(rotated.identity.expose(), created.identity.expose());
        assert_eq!(rotated.endpoint, created.endpoint);
        let reopened = Keys::load(&paths, Some(&passphrase)).unwrap();
        assert_eq!(reopened.peer_auth.expose(), rotated.peer_auth.expose());
        assert!(Keys::read_file(&paths).unwrap().sealed.is_some());
        assert!(matches!(
            Keys::rotate_peer_auth(&paths, None),
            Err(Error::Locked(_))
        ));

        let store = Entries::default();
        Keys::move_to_credentials(&paths, Some(&passphrase), &store).unwrap();
        let moved = Keys::rotate_peer_auth_with(&paths, None, &store).unwrap();
        assert_ne!(moved.peer_auth.expose(), rotated.peer_auth.expose());
        assert_eq!(store.0.borrow().len(), 1);
        assert_eq!(
            Keys::load_with(&paths, None, &store)
                .unwrap()
                .peer_auth
                .expose(),
            moved.peer_auth.expose()
        );
    }

    #[test]
    fn protecting_legacy_keys_seals_the_current_file_and_removes_the_clear_original() {
        let (_temp, paths) = scratch("protect-legacy-keys");
        write_legacy_keys(&paths);
        let passphrase = SecretString::from("migration test passphrase");
        Keys::protect(&paths, None, Some(&passphrase)).unwrap();
        assert!(!paths.dir.join("keys.json.v1").exists());
        let file = Keys::read_file(&paths).unwrap();
        assert!(file.secrets.is_none() && file.sealed.is_some());
        assert!(matches!(Keys::load(&paths, None), Err(Error::Locked(_))));
        let opened = Keys::load(&paths, Some(&passphrase)).unwrap();
        assert_eq!(opened.identity.expose(), &[0x11; 32]);
        assert_eq!(opened.kem.expose(), &[0x22; 32]);
        assert_eq!(opened.endpoint, [0x33; 32]);
    }

    #[test]
    fn protected_keys_open_only_with_their_passphrase() {
        let (_paths_temp, paths) = scratch("keys");
        let created = Keys::create(&paths, None).unwrap();
        assert!(matches!(
            Keys::create(&paths, None),
            Err(Error::Initialized(_))
        ));
        let public = Keys::public(&paths).unwrap();
        assert!(!public.protected);

        // A cheap cost keeps the test fast; the file records it.
        created
            .write(
                &paths,
                Some(&"correct horse".into()),
                Some(false),
                (64, 1, 1),
                None,
            )
            .unwrap();
        let text = fs::read_to_string(paths.keys()).unwrap();
        assert!(!text.contains(&hex(created.identity.expose())));
        let protected = Keys::public(&paths).unwrap();
        assert!(protected.protected);
        assert_eq!(
            (protected.identity, protected.kem),
            (public.identity, public.kem)
        );
        assert!(matches!(Keys::load(&paths, None), Err(Error::Locked(_))));
        assert!(matches!(
            Keys::load(&paths, Some(&"wrong".into())),
            Err(Error::Passphrase)
        ));
        let opened = Keys::load(&paths, Some(&"correct horse".into())).unwrap();
        assert_eq!(opened.identity.expose(), created.identity.expose());
        assert_eq!(opened.kem.expose(), created.kem.expose());
        assert_eq!(opened.endpoint, created.endpoint);

        // A file that asks for an absurd derivation cost is refused before
        // any memory is taken.
        let hostile = text.replace("\"memory_kib\": 64", "\"memory_kib\": 4294967295");
        assert_ne!(hostile, text);
        fs::write(paths.keys(), hostile).unwrap();
        assert!(matches!(
            Keys::load(&paths, Some(&"correct horse".into())),
            Err(Error::Malformed(_))
        ));
        fs::write(paths.keys(), &text).unwrap();

        // The public keys beside the ciphertext cannot be swapped.
        let (_other_temp, other) = scratch("keys-other");
        Keys::create(&other, None).unwrap();
        let foreign = Keys::public(&other).unwrap();
        let swapped = text.replace(
            &hex(&protected_identity_bytes(&paths)),
            &hex(&foreign.identity.bytes),
        );
        fs::write(paths.keys(), swapped).unwrap();
        assert!(matches!(
            Keys::load(&paths, Some(&"correct horse".into())),
            Err(Error::Passphrase)
        ));
        let _ = fs::remove_dir_all(&paths.dir);
        let _ = fs::remove_dir_all(&other.dir);
    }

    fn protected_identity_bytes(paths: &Paths) -> Vec<u8> {
        Keys::public(paths).unwrap().identity.bytes.to_vec()
    }

    #[test]
    fn post_quantum_keys_can_be_protected_and_reopened() {
        let (_paths_temp, paths) = scratch("pq-keys");
        let keys =
            Keys::create_with_suite(&paths, airc_crypto::suites::PostQuantum::ID, None).unwrap();
        let passphrase = SecretString::from("example passphrase");
        keys.write(&paths, Some(&passphrase), Some(false), (32, 1, 1), None)
            .unwrap();
        let reopened = Keys::load(&paths, Some(&passphrase)).unwrap();
        let public = Keys::public(&paths).unwrap();
        let registry = Registry::default();
        let suite = registry.get(public.identity.suite).unwrap();
        assert_eq!(
            suite.sig_public(&reopened.identity).unwrap(),
            public.identity
        );
        assert_eq!(suite.kem_public(&reopened.kem).unwrap(), public.kem);
        fs::remove_dir_all(&paths.dir).unwrap();
    }

    #[test]
    fn moving_secrets_changes_storage_only_after_credential_write() {
        use std::cell::RefCell;

        struct MemoryStore {
            data: RefCell<Option<Zeroizing<Vec<u8>>>>,
            refuse_writes: bool,
        }

        impl CredentialStore for MemoryStore {
            fn get(&self, _reference: &CredentialRef) -> keyring::Result<Vec<u8>> {
                self.data
                    .borrow()
                    .as_ref()
                    .map(|bytes| bytes.to_vec())
                    .ok_or(keyring::Error::NoEntry)
            }

            fn put(&self, _reference: &CredentialRef, bytes: &[u8]) -> keyring::Result<()> {
                if self.refuse_writes {
                    return Err(keyring::Error::NoDefaultStore);
                }
                self.data.replace(Some(Zeroizing::new(bytes.to_vec())));
                Ok(())
            }

            fn delete(&self, _reference: &CredentialRef) {
                self.data.replace(None);
            }
        }

        let (_paths_temp, paths) = scratch("credential-keys");
        Keys::create(&paths, None).unwrap();
        let expected = Keys::public(&paths).unwrap();
        let mut store = MemoryStore {
            data: RefCell::new(None),
            refuse_writes: true,
        };
        assert!(matches!(
            Keys::move_to_credentials(&paths, None, &store),
            Err(Error::CredentialStore(_))
        ));
        assert!(Keys::read_file(&paths).unwrap().secrets.is_some());

        store.refuse_writes = false;
        Keys::move_to_credentials(&paths, None, &store).unwrap();
        Keys::move_to_credentials(&paths, None, &store).unwrap();
        let file = Keys::read_file(&paths).unwrap();
        assert!(file.secrets.is_none() && file.sealed.is_none());
        assert!(Keys::public(&paths).unwrap().in_credential_store);
        let restored = Keys::load_from_file(&paths, &file, None, &store).unwrap();
        let registry = Registry::default();
        let suite = registry.get(Classic::ID).unwrap();
        assert_eq!(
            suite.sig_public(&restored.identity).unwrap(),
            expected.identity
        );
        assert_eq!(suite.kem_public(&restored.kem).unwrap(), expected.kem);
        store.delete(file.credential.as_ref().unwrap());
        assert!(matches!(
            Keys::load_from_file(&paths, &file, None, &store),
            Err(Error::CredentialStore(_))
        ));

        let (_legacy_temp, legacy) = scratch("legacy-credential-keys");
        write_legacy_keys(&legacy);
        let backup = legacy.dir.join("keys.json.v1");
        store.refuse_writes = true;
        assert!(matches!(
            Keys::move_to_credentials(&legacy, None, &store),
            Err(Error::CredentialStore(_))
        ));
        assert_eq!(fs::read(legacy.keys()).unwrap(), LEGACY_KEYS);
        assert!(!backup.exists());

        store.refuse_writes = false;
        fs::write(&backup, b"a different backup").unwrap();
        assert!(matches!(
            Keys::move_to_credentials(&legacy, None, &store),
            Err(Error::Io { .. })
        ));
        assert!(store.data.borrow().is_none());
        assert_eq!(fs::read(legacy.keys()).unwrap(), LEGACY_KEYS);
        assert_eq!(fs::read(&backup).unwrap(), b"a different backup");
        fs::remove_file(&backup).unwrap();

        // The upgrade backup holds the keys in clear and is removed once
        // they are in the store.
        assert_eq!(
            Keys::move_to_credentials(&legacy, None, &store).unwrap(),
            std::slice::from_ref(&backup)
        );
        assert!(!backup.exists());
        let file = Keys::read_file(&legacy).unwrap();
        let restored = Keys::load_from_file(&legacy, &file, None, &store).unwrap();
        assert_eq!(restored.identity.expose(), &[0x11; 32]);
        assert_eq!(restored.kem.expose(), &[0x22; 32]);
        assert_eq!(restored.endpoint, [0x33; 32]);
        assert!(file.secrets.is_none() && file.credential.is_some());
        fs::remove_dir_all(&paths.dir).unwrap();
    }
}
