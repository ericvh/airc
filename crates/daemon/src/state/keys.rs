//! Key file encoding and the lifecycle of a daemon's secret keys.

use std::fs;
use std::io;
use std::path::Path;

use airc_crypto::suites::Classic;
use airc_crypto::{
    Entropy, KemPublicKey, KemSecretKey, OsEntropy, PublicKey, Registry, SecretKey, SuiteId,
    SymmetricKey,
};
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use zeroize::{ZeroizeOnDrop, Zeroizing};

use super::{Error, Paths, create_state_dir, io_at, replace};
use crate::text::{hex, unhex};

mod credentials;
use credentials::{
    CredentialRef, CredentialStore, SystemCredentials, passphrase_entries, passphrase_entry,
};

/// Version of `keys.json`.
const KEY_FILE_VERSION: u32 = 2;

/// Associated data of the encrypted secrets.
const KEY_FILE_CONTEXT: &[u8] = b"airc keys v2";

#[derive(Serialize, Deserialize)]
struct KeyFile {
    version: u32,
    suite: u16,
    /// Identity public key, hexadecimal.
    identity: String,
    /// KEM public key, hexadecimal.
    kem: String,
    /// The secrets, when they are not protected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    secrets: Option<Secrets>,
    /// The secrets, encrypted under a passphrase.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sealed: Option<SealedSecrets>,
    /// Reference to the platform credential holding the secret keys.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    credential: Option<CredentialRef>,
    /// Whether this encrypted file consults the legacy passphrase store.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    passphrase_in_store: Option<bool>,
}

/// Secret keys, hexadecimal.
#[derive(Serialize, Deserialize, ZeroizeOnDrop)]
struct Secrets {
    identity: String,
    kem: String,
    endpoint: String,
}

/// [`Secrets`] as JSON, encrypted with the suite AEAD under a key derived
/// from the passphrase with Argon2id.
#[derive(Serialize, Deserialize)]
struct SealedSecrets {
    salt: String,
    memory_kib: u32,
    iterations: u32,
    parallelism: u32,
    nonce: String,
    ciphertext: String,
}

/// Argon2id cost for new key files: 64 MiB, three passes, one lane.
const KDF_COST: (u32, u32, u32) = (64 * 1024, 3, 1);

/// Largest Argon2id cost accepted from a key file: 1 GiB, 16 passes, 16
/// lanes.
const MAX_KDF_COST: (u32, u32, u32) = (1024 * 1024, 16, 16);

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
}

/// The secret keys of one daemon.
pub struct Keys {
    /// Identity signing key.
    pub identity: SecretKey,
    /// KEM key that channel keys are wrapped to.
    pub kem: KemSecretKey,
    /// iroh endpoint key.
    pub endpoint: [u8; 32],
}

fn passphrase_key(
    suite: SuiteId,
    passphrase: &SecretString,
    sealed: &SealedSecrets,
    path: &Path,
) -> Result<SymmetricKey, Error> {
    let malformed = || Error::Malformed(path.to_owned());
    // The file states the cost. A file from elsewhere must not be able to
    // ask for all the memory there is.
    if sealed.memory_kib > MAX_KDF_COST.0
        || sealed.iterations > MAX_KDF_COST.1
        || sealed.parallelism > MAX_KDF_COST.2
    {
        return Err(malformed());
    }
    let salt = unhex(&sealed.salt).ok_or_else(malformed)?;
    let params = argon2::Params::new(
        sealed.memory_kib,
        sealed.iterations,
        sealed.parallelism,
        Some(32),
    )
    .map_err(|_| malformed())?;
    let mut key = Zeroizing::new([0u8; 32]);
    argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params)
        .hash_password_into(passphrase.expose_secret().as_bytes(), &salt, &mut *key)
        .map_err(|_| malformed())?;
    Ok(SymmetricKey::new(suite, key.to_vec()))
}

/// Binds the encrypted secrets to the public keys beside them.
fn key_file_aad(file: &KeyFile) -> Vec<u8> {
    [
        KEY_FILE_CONTEXT,
        file.identity.as_bytes(),
        file.kem.as_bytes(),
    ]
    .concat()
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
        keys.write(paths, passphrase, false, KDF_COST)?;
        Ok(keys)
    }

    /// Creates an identity with its private keys in the system credential store.
    pub fn create_in_credential_store(paths: &Paths, suite: SuiteId) -> Result<Self, Error> {
        create_state_dir(&paths.dir).map_err(io_at(&paths.dir))?;
        let _lock = key_update_lock(paths)?;
        let keys = Self::new_identity(paths, suite)?;
        keys.write_credentials(paths, &SystemCredentials)?;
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
            secrets: None,
            sealed: None,
            credential: None,
            passphrase_in_store: None,
        };
        let secrets = Secrets {
            identity: hex(self.identity.expose()),
            kem: hex(self.kem.expose()),
            endpoint: hex(&self.endpoint),
        };
        Ok((file, secrets))
    }

    /// Writes the key file, replacing an existing one atomically.
    fn write(
        &self,
        paths: &Paths,
        passphrase: Option<&SecretString>,
        passphrase_in_store: bool,
        cost: (u32, u32, u32),
    ) -> Result<(), Error> {
        let registry = Registry::default();
        let suite = registry.get(self.identity.suite)?;
        let (mut file, secrets) = self.file_parts()?;
        let path = paths.keys();
        match passphrase {
            None => file.secrets = Some(secrets),
            Some(passphrase) => {
                file.passphrase_in_store = Some(passphrase_in_store);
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
        let json = Zeroizing::new(serde_json::to_vec_pretty(&file).expect("keys serialize"));
        replace(&path, &json)
    }

    fn read_file(paths: &Paths) -> Result<KeyFile, Error> {
        let path = paths.keys();
        let bytes = Zeroizing::new(fs::read(&path).map_err(|e| match e.kind() {
            io::ErrorKind::NotFound => Error::Uninitialized(paths.dir.clone()),
            _ => io_at(&path)(e),
        })?);
        let file: KeyFile =
            serde_json::from_slice(&bytes).map_err(|_| Error::Malformed(path.clone()))?;
        let choices = [
            file.secrets.is_some(),
            file.sealed.is_some(),
            file.credential.is_some(),
        ];
        if file.version != KEY_FILE_VERSION
            || choices.into_iter().filter(|present| *present).count() != 1
            || file
                .credential
                .as_ref()
                .is_some_and(|value| !value.is_valid())
        {
            return Err(Error::Malformed(path));
        }
        Ok(file)
    }

    /// Reads the public keys. Needs no passphrase.
    pub fn public(paths: &Paths) -> Result<PublicKeys, Error> {
        let file = Self::read_file(paths)?;
        let malformed = || Error::Malformed(paths.keys());
        let suite = SuiteId(file.suite);
        Ok(PublicKeys {
            identity: PublicKey::new(suite, unhex(&file.identity).ok_or_else(malformed)?),
            kem: KemPublicKey::new(suite, unhex(&file.kem).ok_or_else(malformed)?),
            protected: file.sealed.is_some(),
            in_credential_store: file.credential.is_some(),
        })
    }

    /// Reads the secret keys. Protected keys need their passphrase.
    pub fn load(paths: &Paths, passphrase: Option<&SecretString>) -> Result<Self, Error> {
        let file = Self::read_file(paths)?;
        Self::load_from_file(paths, &file, passphrase, &SystemCredentials)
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
                let plain = Zeroizing::new(credentials.get(reference)?);
                decoded = serde_json::from_slice::<Secrets>(&plain).map_err(|_| malformed())?;
                &decoded
            }
            (None, None, None) => return Err(malformed()),
        };
        let suite = SuiteId(file.suite);
        let keys = Self {
            identity: SecretKey::new(suite, unhex(&secrets.identity).ok_or_else(malformed)?),
            kem: KemSecretKey::new(suite, unhex(&secrets.kem).ok_or_else(malformed)?),
            endpoint: unhex(&secrets.endpoint)
                .and_then(|b| b.try_into().ok())
                .ok_or_else(malformed)?,
        };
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

    /// Rewrites the key file under another passphrase, or under none.
    pub fn protect(
        paths: &Paths,
        current: Option<&SecretString>,
        new: Option<&SecretString>,
    ) -> Result<(), Error> {
        let _lock = key_update_lock(paths)?;
        let file = Self::read_file(paths)?;
        Self::load_from_file(paths, &file, current, &SystemCredentials)?
            .write(paths, new, false, KDF_COST)?;
        if sync_key_directory(paths)? {
            retire_credentials(&file);
        }
        Ok(())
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
    pub fn protect_with_stored_passphrase(
        paths: &Paths,
        current: Option<&SecretString>,
    ) -> Result<(), Error> {
        let _lock = key_update_lock(paths)?;
        let file = Self::read_file(paths)?;
        let keys = Self::load_from_file(paths, &file, current, &SystemCredentials)?;
        let generated;
        let passphrase = if file.sealed.is_some() {
            current.ok_or_else(|| Error::Locked(paths.dir.clone()))?
        } else {
            let mut bytes = Zeroizing::new([0u8; 32]);
            OsEntropy.fill(&mut *bytes)?;
            generated = SecretString::from(hex(&bytes[..]));
            &generated
        };
        passphrase_entry(&file)?.set_password(passphrase.expose_secret())?;
        keys.write(paths, Some(passphrase), true, KDF_COST)?;
        if sync_key_directory(paths)?
            && let Some(reference) = &file.credential
        {
            SystemCredentials.delete(reference);
        }
        Ok(())
    }

    /// Moves the existing secrets into the platform credential store.
    pub fn move_to_credential_store(
        paths: &Paths,
        passphrase: Option<&SecretString>,
    ) -> Result<(), Error> {
        Self::move_to_credentials(paths, passphrase, &SystemCredentials)
    }

    fn move_to_credentials(
        paths: &Paths,
        passphrase: Option<&SecretString>,
        credentials: &impl CredentialStore,
    ) -> Result<(), Error> {
        let _lock = key_update_lock(paths)?;
        let file = Self::read_file(paths)?;
        let keys = Self::load_from_file(paths, &file, passphrase, credentials)?;
        if file.credential.is_some() {
            return Ok(());
        }
        let durable = keys.write_credentials(paths, credentials)?;
        if durable && file.sealed.is_some() && file.passphrase_in_store != Some(false) {
            for entry in passphrase_entries(&file) {
                let _ = entry.delete_credential();
            }
        }
        Ok(())
    }

    fn write_credentials(
        &self,
        paths: &Paths,
        credentials: &impl CredentialStore,
    ) -> Result<bool, Error> {
        let (mut file, secrets) = self.file_parts()?;
        let reference = CredentialRef::generate()?;
        let plain = Zeroizing::new(serde_json::to_vec(&secrets).expect("keys serialize"));
        credentials.put(&reference, &plain)?;
        file.credential = Some(reference.clone());
        let json = serde_json::to_vec_pretty(&file).expect("keys serialize");
        if let Err(error) = replace(&paths.keys(), &json) {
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
fn sync_key_directory(paths: &Paths) -> Result<bool, Error> {
    fs::File::open(&paths.dir)
        .and_then(|directory| directory.sync_all())
        .map_err(io_at(&paths.dir))?;
    Ok(true)
}

#[cfg(not(unix))]
fn sync_key_directory(_paths: &Paths) -> Result<bool, Error> {
    // The old credential remains useful if the destination rename rolls back.
    Ok(false)
}

fn key_update_lock(paths: &Paths) -> Result<fs::File, Error> {
    let path = paths.dir.join("keys.lock");
    let mut options = fs::OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let file = options.open(&path).map_err(io_at(&path))?;
    file.lock().map_err(io_at(&path))?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::super::scratch;
    use super::*;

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
            .write(&paths, Some(&"correct horse".into()), false, (64, 1, 1))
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
        Keys::public(paths).unwrap().identity.bytes
    }

    #[test]
    fn post_quantum_keys_can_be_protected_and_reopened() {
        let (_paths_temp, paths) = scratch("pq-keys");
        let keys =
            Keys::create_with_suite(&paths, airc_crypto::suites::PostQuantum::ID, None).unwrap();
        let passphrase = SecretString::from("example passphrase");
        keys.write(&paths, Some(&passphrase), false, (32, 1, 1))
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
        fs::remove_dir_all(&paths.dir).unwrap();
    }
}
