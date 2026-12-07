//! The state directory.
//!
//! | File | Content |
//! |---|---|
//! | `keys.json` | Public keys, and the identity, KEM, and endpoint secret keys, optionally encrypted under a passphrase. Mode 0600 |
//! | `delegation` | The identity's delegation chain, if it has an owner |
//! | `journal` | Every stored envelope and fork proof, in the order accepted |
//! | `state.json` | Peers, tracked channels, read cursors |
//! | `subs.json` | Sub-identities held, their secret keys encrypted. Mode 0600 |
//! | `daemon.sock` | The local API, while the daemon runs |

use std::collections::BTreeSet;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use airc_crypto::suites::Classic;
use airc_crypto::{
    Entropy, KemPublicKey, KemSecretKey, OsEntropy, PublicKey, Registry, SecretKey, SuiteId,
    SymmetricKey,
};
use airc_node::{Node, Stored};
use airc_proto::{decode_strict, encode};
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use zeroize::{ZeroizeOnDrop, Zeroizing};

use crate::text::{hex, unhex};

mod subs;
pub use subs::{SubRecord, SubStore};

mod credentials;
use credentials::{
    CredentialRef, CredentialStore, SystemCredentials, passphrase_entries, passphrase_entry,
};

/// Creates a state directory. Unix directories are created with mode 0700.
pub fn create_state_dir(path: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(path)
}

/// State directory failure.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// A file could not be read or written.
    #[error("{path}: {source}")]
    Io {
        /// The file.
        path: PathBuf,
        /// The failure.
        source: io::Error,
    },
    /// `keys.json` exists already.
    #[error("{0} already holds keys")]
    Initialized(PathBuf),
    /// `keys.json` is missing.
    #[error("{0} holds no keys; run 'airc init'")]
    Uninitialized(PathBuf),
    /// A file does not have the expected content.
    #[error("{0} is malformed")]
    Malformed(PathBuf),
    /// The journal database could not be opened, read, or written.
    #[error(transparent)]
    Store(#[from] airc_store::Error),
    /// The keys are encrypted and no passphrase was given.
    #[error("the keys in {0} are protected by a passphrase")]
    Locked(PathBuf),
    /// The passphrase does not open the keys.
    #[error("wrong passphrase")]
    Passphrase,
    /// The system credential store could not access the identity's secrets.
    #[error("credential store could not access the identity keys")]
    CredentialStore(#[from] keyring::Error),
    /// The delegation chain is invalid for this identity.
    #[error("delegation: {0}")]
    Delegation(String),
    /// Key generation failed.
    #[error(transparent)]
    Crypto(#[from] airc_crypto::Error),
    /// The state directory at the earlier default location cannot move
    /// while its daemon runs.
    #[error(
        "the state directory {from} must move to {to}; stop its daemon with 'airc --state-dir {from} daemon stop'"
    )]
    RelocationBlocked {
        /// The earlier default location.
        from: PathBuf,
        /// The default location.
        to: PathBuf,
    },
    /// A settings file does not hold the settings of this version.
    #[error("{path}: {reason}")]
    Settings {
        /// The file.
        path: PathBuf,
        /// What is wrong with it.
        reason: String,
    },
}

fn io_at(path: &Path) -> impl FnOnce(io::Error) -> Error + '_ {
    move |source| Error::Io {
        path: path.to_owned(),
        source,
    }
}

/// Replaces the file at `path` with `bytes`: written to a temporary file
/// beside it that only the user can read, flushed to the device, and
/// renamed over it. A reader sees the old content or the new.
pub fn replace(path: &Path, bytes: &[u8]) -> Result<(), Error> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let mut file = tempfile::NamedTempFile::new_in(dir).map_err(io_at(dir))?;
    file.write_all(bytes).map_err(io_at(file.path()))?;
    file.as_file().sync_all().map_err(io_at(file.path()))?;
    file.persist(path)
        .map(drop)
        .map_err(|e| io_at(path)(e.error))
}

/// Locations of an identity's files.
#[derive(Clone, Debug)]
pub struct Paths {
    /// The state directory.
    pub dir: PathBuf,
    /// The directory of the settings files.
    settings: PathBuf,
}

impl Paths {
    /// A state directory that also holds its settings.
    pub fn at(dir: impl Into<PathBuf>) -> Self {
        let dir = dir.into();
        Self {
            settings: dir.clone(),
            dir,
        }
    }

    /// The directory given, or `$AIRC_STATE_DIR`, with the settings inside
    /// it. Otherwise the platform's directories:
    ///
    /// | | State | Settings |
    /// |---|---|---|
    /// | macOS | `~/Library/Application Support/airc` | the same |
    /// | Windows | `%APPDATA%\airc` | the same |
    /// | elsewhere | `$XDG_STATE_HOME/airc` | `$XDG_CONFIG_HOME/airc` |
    ///
    /// A state directory at the default location of earlier versions is
    /// moved to the platform's directory first.
    pub fn resolve(explicit: Option<PathBuf>) -> Result<Self, Error> {
        use etcetera::BaseStrategy;
        const NAME: &str = "airc";
        let env = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty());
        if let Some(dir) = explicit.or_else(|| env("AIRC_STATE_DIR").map(PathBuf::from)) {
            return Ok(Self::at(dir));
        }
        let Ok(native) = etcetera::base_strategy::choose_native_strategy() else {
            // No home directory is known.
            return Ok(Self::at("airc-state"));
        };
        let dir = native
            .state_dir()
            .unwrap_or_else(|| native.data_dir())
            .join(NAME);
        // Earlier versions followed XDG on every Unix.
        if let Ok(earlier) = etcetera::choose_base_strategy() {
            let earlier = earlier
                .state_dir()
                .unwrap_or_else(|| earlier.data_dir())
                .join(NAME);
            relocate(&earlier, &dir)?;
        }
        let settings = if cfg!(target_os = "macos") {
            // Application Support holds settings an application manages
            // itself; Preferences belongs to the defaults system.
            dir.clone()
        } else {
            native.config_dir().join(NAME)
        };
        Ok(Self { dir, settings })
    }

    /// `daemon.yaml`: the daemon's settings.
    pub fn settings(&self) -> PathBuf {
        self.settings.join("daemon.yaml")
    }

    /// `gui.yaml`: the desktop client's settings.
    pub fn gui_settings(&self) -> PathBuf {
        self.settings.join("gui.yaml")
    }

    /// `keys.json`.
    pub fn keys(&self) -> PathBuf {
        self.dir.join("keys.json")
    }

    /// `subs.json`.
    pub fn subs(&self) -> PathBuf {
        self.dir.join("subs.json")
    }

    /// `delegation`: the identity's delegation chain as a token.
    pub fn delegation(&self) -> PathBuf {
        self.dir.join("delegation")
    }

    /// `journal.db`.
    pub fn journal(&self) -> PathBuf {
        self.dir.join("journal.db")
    }

    /// `state.json`.
    pub fn saved(&self) -> PathBuf {
        self.dir.join("state.json")
    }

    /// `daemon.sock`.
    pub fn socket(&self) -> PathBuf {
        self.dir.join("daemon.sock")
    }

    /// `profile.json`.
    pub fn profile(&self) -> PathBuf {
        self.dir.join("profile.json")
    }
}

/// Moves the state directory `from` to `to` when `from` holds keys and
/// `to` holds nothing. A daemon serving `from` blocks the move: it would
/// keep its socket and journal at paths that no client looks up.
fn relocate(from: &Path, to: &Path) -> Result<(), Error> {
    let from_paths = Paths::at(from);
    if from == to || !from_paths.keys().is_file() {
        return Ok(());
    }
    let vacant = match fs::read_dir(to) {
        Ok(mut entries) => entries.next().is_none(),
        Err(e) => e.kind() == io::ErrorKind::NotFound,
    };
    if !vacant {
        return Ok(());
    }
    if crate::local::connect_blocking(&from_paths).is_ok() {
        return Err(Error::RelocationBlocked {
            from: from.to_owned(),
            to: to.to_owned(),
        });
    }
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent).map_err(io_at(parent))?;
    }
    // An empty directory at the destination would make the rename fail on
    // Windows.
    let _ = fs::remove_dir(to);
    match fs::rename(from, to) {
        Ok(()) => Ok(()),
        // Another process moved it first.
        Err(_) if !from.exists() && Paths::at(to).keys().is_file() => Ok(()),
        Err(source) => Err(Error::Io {
            path: from.to_owned(),
            source,
        }),
    }
}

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

/// What the daemon remembers besides keys and envelopes.
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct Saved {
    /// Address tokens of peers added by address.
    #[serde(default)]
    pub peers: Vec<String>,
    /// Channel tokens of tracked group channels.
    #[serde(default)]
    pub channels: Vec<String>,
    /// Read cursor per channel token.
    #[serde(default)]
    pub cursors: std::collections::BTreeMap<String, u64>,
    /// Cursors for each group's sub-channel streams, by announcement token.
    #[serde(default)]
    pub sub_cursors: std::collections::BTreeMap<String, std::collections::BTreeMap<String, u64>>,
    /// Individually seen mentions by channel and notice token, with their main-stream positions.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub mention_reads: std::collections::BTreeMap<String, std::collections::BTreeMap<String, u64>>,
    /// Invitations this daemon issued and still honours.
    #[serde(default)]
    pub invites: Vec<IssuedInvite>,
    /// Invitations this daemon used and has not been admitted under yet.
    #[serde(default)]
    pub joins: Vec<String>,
    /// Read positions of the sub-identities held, by identity token.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub subs: std::collections::BTreeMap<String, Reads>,
    /// Threads an identity chose to watch (`true`) or not to (`false`), by
    /// identity token, channel token, and token of the first message.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub thread_watches: std::collections::BTreeMap<String, ThreadWatches>,
    /// Messages an identity saved for later, by identity token, channel
    /// token, and message token.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub later: std::collections::BTreeMap<String, Later>,
}

/// The messages one identity saved for later, by channel token and message
/// token.
pub type Later =
    std::collections::BTreeMap<String, std::collections::BTreeMap<String, SavedMessage>>;

/// A message saved for later.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct SavedMessage {
    /// When it was saved, Unix milliseconds by the local clock.
    pub saved_ms: u64,
    /// When it reminds the identity, Unix milliseconds by the local clock.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remind_ms: Option<u64>,
}

/// Choices of one identity, by channel token and token of the thread's
/// first message.
pub type ThreadWatches =
    std::collections::BTreeMap<String, std::collections::BTreeMap<String, bool>>;

/// Read positions of one sub-identity.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct Reads {
    /// Read cursor per channel token.
    #[serde(default)]
    pub cursors: std::collections::BTreeMap<String, u64>,
    /// Cursors of sub-channel streams, by channel and announcement token.
    #[serde(default)]
    pub sub_cursors: std::collections::BTreeMap<String, std::collections::BTreeMap<String, u64>>,
    /// Individually seen mentions by channel and notice token.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub mention_reads: std::collections::BTreeMap<String, std::collections::BTreeMap<String, u64>>,
}

/// An invitation this daemon issued. The file holding it has mode 0600.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct IssuedInvite {
    /// The secret, hexadecimal.
    pub secret: String,
    /// Channel token.
    pub channel: String,
    /// Whether an admitted identity may post.
    pub writer: bool,
    /// Whether an admitted identity reads earlier content.
    pub full_history: bool,
    /// When the invitation stops being honoured, Unix milliseconds.
    pub expires_ms: u64,
    /// Admissions left.
    pub uses: u32,
}

/// Cursors, sub-channel cursors, and seen mentions of one identity.
type ReadsMut<'a> = (
    &'a mut std::collections::BTreeMap<String, u64>,
    &'a mut std::collections::BTreeMap<String, std::collections::BTreeMap<String, u64>>,
    &'a mut std::collections::BTreeMap<String, std::collections::BTreeMap<String, u64>>,
);

impl Saved {
    /// The read positions of the daemon's own identity, or of the
    /// sub-identity whose token is given.
    pub fn reads_mut(&mut self, sub: Option<&str>) -> ReadsMut<'_> {
        match sub {
            None => (
                &mut self.cursors,
                &mut self.sub_cursors,
                &mut self.mention_reads,
            ),
            Some(token) => {
                let reads = self.subs.entry(token.to_owned()).or_default();
                (
                    &mut reads.cursors,
                    &mut reads.sub_cursors,
                    &mut reads.mention_reads,
                )
            }
        }
    }

    /// Reads `state.json`. Empty if the file does not exist.
    pub fn load(paths: &Paths) -> Result<Self, Error> {
        let path = paths.saved();
        match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| Error::Malformed(path)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(io_at(&path)(e)),
        }
    }

    /// Replaces `state.json` atomically.
    pub fn store(&self, paths: &Paths) -> Result<(), Error> {
        let path = paths.saved();
        let json = serde_json::to_vec_pretty(self).expect("state serializes");
        // The file holds invitation secrets.
        replace(&path, &json)
    }
}

/// Version of `profile.json`.
const PROFILE_VERSION: u32 = 1;

/// The profile and how far each channel has received it: `profile.json`.
///
/// A revision counts the changes of the card or the status; 0 means never
/// set. A channel needs the card or the status while the revision it
/// received is lower than the current one.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Profile {
    version: u32,
    /// Random, hexadecimal: distinguishes this profile's retry keys from
    /// those of a profile that an earlier file held.
    nonce: String,
    /// The card, once set.
    pub card: Option<crate::api::ProfileCard>,
    /// Revision of `card`.
    pub card_revision: u64,
    /// The status. `None` once cleared.
    pub status: Option<crate::api::StatusText>,
    /// Revision of `status`.
    pub status_revision: u64,
    /// Revisions each channel holds, by channel token.
    pub published: std::collections::BTreeMap<String, Published>,
}

/// Revisions of the profile one channel holds.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct Published {
    /// Card revision.
    pub card: u64,
    /// Status revision.
    pub status: u64,
}

impl Profile {
    fn new() -> Result<Self, Error> {
        let mut nonce = [0u8; 7];
        OsEntropy.fill(&mut nonce)?;
        Ok(Self {
            version: PROFILE_VERSION,
            nonce: hex(&nonce),
            card: None,
            card_revision: 0,
            status: None,
            status_revision: 0,
            published: Default::default(),
        })
    }

    /// The nonce of this profile's retry keys.
    pub fn nonce(&self) -> [u8; 7] {
        unhex(&self.nonce)
            .and_then(|bytes| bytes.try_into().ok())
            .unwrap_or_default()
    }

    /// Reads `profile.json`. Empty if the file does not exist; a file of
    /// another version is refused.
    pub fn load(paths: &Paths) -> Result<Self, Error> {
        let path = paths.profile();
        match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice::<Self>(&bytes)
                .ok()
                .filter(|profile| {
                    profile.version == PROFILE_VERSION
                        && unhex(&profile.nonce).is_some_and(|nonce| nonce.len() == 7)
                })
                .ok_or(Error::Malformed(path)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Self::new(),
            Err(e) => Err(io_at(&path)(e)),
        }
    }

    /// Replaces `profile.json` atomically.
    pub fn store(&self, paths: &Paths) -> Result<(), Error> {
        let json = serde_json::to_vec_pretty(self).expect("profile serializes");
        replace(&paths.profile(), &json)
    }
}

/// State needed to restore a node from the journal.
pub struct JournalContents {
    /// Latest replica checkpoint, if any.
    pub checkpoint: Option<airc_node::Checkpoint>,
    /// Records written after the checkpoint.
    pub records: Vec<Stored>,
}

/// What [`Journal::rehearse`] found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rehearsal {
    /// Format version of the journal; `None` without a journal.
    pub found: Option<u32>,
    /// Format version this build writes.
    pub reads: u32,
    /// Name of the copy the next [`Journal::open`] keeps of the journal as
    /// it is, when it will upgrade it.
    pub backup: Option<String>,
}

const CHECKPOINT_INTERVAL: usize = 256;

/// Envelopes, fork proofs, and local renewal policies in the order stored.
///
/// The records are kept in the SQLite database `journal.db`
/// ([`airc_store::Log`]), each the canonical encoding of a [`Stored`]. An
/// append is one transaction, flushed to the device before it returns, so
/// an interrupted one leaves no part of itself. A checkpoint stores the
/// node's replica state and the entry rows that changed since the previous
/// one.
pub struct Journal {
    path: PathBuf,
    log: airc_store::Log,
    tail_len: usize,
    /// A checkpoint was written and its free pages are not yet reclaimed.
    compact_due: bool,
}

impl Journal {
    /// Opens the journal and returns its records. A database of an earlier
    /// format version, from [`airc_store::OLDEST`] on, is first brought to
    /// the current one; the store keeps a copy of it as it was. A database
    /// of any other version, a damaged one, and one holding a record that
    /// does not decode are refused.
    pub fn open(paths: &Paths) -> Result<(Self, JournalContents), Error> {
        Self::refuse_earlier_file(paths)?;
        Self::open_at(paths.journal())
    }

    /// The journal file of versions before the database. Starting without
    /// its entries would write new ones at log positions already used.
    fn refuse_earlier_file(paths: &Paths) -> Result<(), Error> {
        let earlier = paths.dir.join("journal");
        if earlier.exists() {
            return Err(Error::Malformed(earlier));
        }
        Ok(())
    }

    /// Checks that [`Journal::open`] would succeed, without changing the
    /// journal and while a daemon may have it open. A journal of an earlier
    /// format version is copied, the copy is upgraded and read, and the
    /// copy is removed.
    pub fn rehearse(paths: &Paths) -> Result<Rehearsal, Error> {
        Self::refuse_earlier_file(paths)?;
        let path = paths.journal();
        let found = airc_store::inspect(&path)?;
        if found.is_some_and(|found| found < airc_store::VERSION) {
            let trial = paths.dir.join("journal.db.check");
            let leftovers = |trial: &Path| {
                let mut names = vec![trial.to_owned()];
                for suffix in ["-wal", "-shm"]
                    .map(str::to_owned)
                    .into_iter()
                    .chain(found.map(airc_store::backup_suffix))
                {
                    let mut name = trial.as_os_str().to_owned();
                    name.push(suffix);
                    names.push(PathBuf::from(name));
                }
                for name in names {
                    let _ = fs::remove_file(name);
                }
            };
            leftovers(&trial);
            let opened = airc_store::copy(&path, &trial)
                .map_err(Error::from)
                .and_then(|()| Self::open_at(trial.clone()).map(drop));
            leftovers(&trial);
            opened?;
        }
        Ok(Rehearsal {
            found,
            reads: airc_store::VERSION,
            backup: found
                .filter(|found| *found < airc_store::VERSION)
                .map(|found| format!("journal.db{}", airc_store::backup_suffix(found))),
        })
    }

    fn open_at(path: PathBuf) -> Result<(Self, JournalContents), Error> {
        // What this crate stores changed with these versions of the store.
        let mut upgrade = |from: u32, mut held: airc_store::Contents| match from {
            // 17: one checkpoint value with every entry inside the replica
            // state. 18: the state, and a row for each entry.
            17 => {
                if let Some(value) = held.checkpoint.take() {
                    let checkpoint = airc_node::Checkpoint::upgrade(&value)
                        .map_err(|error| format!("the replica checkpoint: {error}"))?;
                    held.checkpoint = Some(checkpoint.state);
                    held.rows = checkpoint.rows.into_iter().collect();
                }
                Ok(held)
            }
            _ => Err("this build holds no upgrade from that version".to_owned()),
        };
        let (log, held) = airc_store::Log::open_upgrading(&path, &mut upgrade)?;
        let records = held
            .records
            .iter()
            .map(|record| decode_strict(record).map_err(|_| Error::Malformed(path.clone())))
            .collect::<Result<Vec<Stored>, Error>>()?;
        let tail_len = records.len();
        Ok((
            Self {
                path,
                log,
                tail_len,
                compact_due: false,
            },
            JournalContents {
                checkpoint: held.checkpoint.map(|state| airc_node::Checkpoint {
                    state,
                    rows: held.rows.into_iter().collect(),
                    removed: BTreeSet::new(),
                }),
                records,
            },
        ))
    }

    /// Appends records and flushes them to the device.
    pub fn append(&mut self, records: &[Stored]) -> Result<(), Error> {
        if records.is_empty() {
            return Ok(());
        }
        let encoded = records
            .iter()
            .map(|record| encode(record).map_err(|_| Error::Malformed(self.path.clone())))
            .collect::<Result<Vec<Vec<u8>>, Error>>()?;
        self.log.append(encoded.iter().map(Vec::as_slice))?;
        self.tail_len = self.tail_len.saturating_add(records.len());
        Ok(())
    }

    /// Periodically replaces the tail with the node's current replica state.
    pub fn checkpoint_if_due(&mut self, node: &mut Node) -> Result<(), Error> {
        if self.tail_len >= CHECKPOINT_INTERVAL {
            self.checkpoint(node)?;
        }
        Ok(())
    }

    /// Writes a checkpoint that subsumes all records in the tail: the
    /// node's replica state and the entries that changed since the last one.
    pub fn checkpoint(&mut self, node: &mut Node) -> Result<(), Error> {
        let changes = node
            .checkpoint_changes()
            .map_err(|_| Error::Malformed(self.path.clone()))?;
        let removed = changes
            .removed
            .iter()
            .map(|key| airc_store::Change::Delete(key));
        let rows = changes
            .rows
            .iter()
            .map(|(key, value)| airc_store::Change::Put(key, value));
        self.log.checkpoint(&changes.state, removed.chain(rows))?;
        node.checkpoint_written();
        self.tail_len = 0;
        self.compact_due = true;
        Ok(())
    }

    /// Reclaims the pages a checkpoint freed and truncates the write-ahead
    /// log, if a checkpoint was written since the last successful call.
    /// A failure leaves the space in the file; the next call tries again.
    pub fn compact(&mut self) -> Result<(), Error> {
        if self.compact_due {
            self.log.compact()?;
            self.compact_due = false;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> Paths {
        let dir = std::env::temp_dir().join(format!("airc-state-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        Paths::at(dir)
    }

    #[test]
    fn a_state_directory_moves_only_to_a_vacant_place() {
        let base = tempfile::tempdir().unwrap();
        let from = base.path().join("old/airc");
        let to = base.path().join("new/Application Support/airc");
        let create = |dir: &Path| {
            Keys::create(&Paths::at(dir), None).unwrap();
            Keys::public(&Paths::at(dir)).unwrap().identity
        };
        let identity = |dir: &Path| Keys::public(&Paths::at(dir)).unwrap().identity;

        // Nothing to move.
        relocate(&from, &to).unwrap();
        fs::create_dir_all(&from).unwrap();
        relocate(&from, &to).unwrap();
        assert!(from.exists() && !to.exists());

        // To a place that does not exist, with every file.
        let moved = create(&from);
        fs::write(from.join("state.json"), "{}").unwrap();
        relocate(&from, &to).unwrap();
        assert!(!from.exists());
        assert_eq!(identity(&to), moved);
        assert_eq!(fs::read_to_string(to.join("state.json")).unwrap(), "{}");
        relocate(&from, &to).unwrap();

        // To an empty directory.
        fs::rename(&to, &from).unwrap();
        fs::create_dir_all(&to).unwrap();
        relocate(&from, &to).unwrap();
        assert_eq!(identity(&to), moved);

        // Not over anything: both stay.
        let other = create(&from);
        relocate(&from, &to).unwrap();
        assert_eq!((identity(&from), identity(&to)), (other, moved));
        relocate(&to, &to).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_state_directory_stays_while_its_daemon_runs() {
        let base = tempfile::tempdir().unwrap();
        let (from, to) = (base.path().join("old"), base.path().join("new"));
        Keys::create(&Paths::at(&from), None).unwrap();
        let listener = std::os::unix::net::UnixListener::bind(Paths::at(&from).socket()).unwrap();
        let error = relocate(&from, &to).unwrap_err();
        assert!(
            matches!(&error, Error::RelocationBlocked { from: a, to: b } if (a, b) == (&from, &to)),
            "{error}"
        );
        assert!(from.exists() && !to.exists());
        drop(listener);
        relocate(&from, &to).unwrap();
        assert!(!from.exists() && Paths::at(&to).keys().is_file());
    }

    #[test]
    fn protected_keys_open_only_with_their_passphrase() {
        let paths = scratch("keys");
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
        let other = scratch("keys-other");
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
        let paths = scratch("pq-keys");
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

        let paths = scratch("credential-keys");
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

    /// A signed envelope; the journal does not look inside.
    fn envelope(seed: u8) -> airc_proto::Signed<airc_proto::Envelope> {
        use airc_crypto::SeededEntropy;
        use airc_proto::{AclOp, Body, Envelope, Genesis, MsgId};
        let registry = Registry::default();
        let suite = registry.get(Classic::ID).unwrap();
        let (secret, public) = suite.sig_keygen(&mut SeededEntropy::new(&[seed])).unwrap();
        let (_, kem) = suite.kem_keygen(&mut SeededEntropy::new(&[seed])).unwrap();
        let genesis = Genesis {
            suite: Classic::ID,
            creator: public.clone(),
            creator_kem: kem,
            creator_chain: Vec::new(),
            name: "x".to_owned(),
            nonce: [seed; 16],
            observers: Vec::new(),
            max_hops: 8,
            sub_lifetime_ms: airc_proto::limits::DEFAULT_SUB_LIFETIME_MS,
            max_subs: airc_proto::limits::DEFAULT_MAX_SUBS,
        };
        let channel = genesis.channel_id(&registry).unwrap();
        Envelope {
            auth: vec![MsgId(channel.digest().clone())],
            ..Envelope::new(channel, public, 0, None, Body::Acl(AclOp::Leave))
        }
        .seal(&secret, &registry)
        .unwrap()
    }

    /// A node holding the identity derived from `seed`.
    fn seeded_node(seed: &[u8]) -> (Node, airc_crypto::PublicKey) {
        use airc_crypto::SeededEntropy;
        let registry = Registry::default();
        let suite = registry.get(Classic::ID).unwrap();
        let (secret, _) = suite.sig_keygen(&mut SeededEntropy::new(seed)).unwrap();
        let (kem, _) = suite.kem_keygen(&mut SeededEntropy::new(seed)).unwrap();
        let mut node = Node::new(
            registry,
            airc_net::PeerId(seed.to_vec()),
            airc_proto::TransportKind::InMemory,
            Box::new(SeededEntropy::new(b"node")),
        );
        let me = node.add_identity(secret, kem, &[], 1).unwrap();
        (node, me)
    }

    #[test]
    fn journal_checkpoints_restore_the_node_that_wrote_them() {
        use airc_proto::{Content, IdemKey};
        let paths = scratch("journal-checkpoints");
        fs::create_dir_all(&paths.dir).unwrap();
        let (mut node, me) = seeded_node(b"journal checkpoints");
        let (mut journal, _) = Journal::open(&paths).unwrap();
        let idem = |n: u64| {
            let mut key = [0u8; 16];
            key[..8].copy_from_slice(&n.to_le_bytes());
            IdemKey(key)
        };
        let channel = node
            .create_channel(&me, "journal", &[], idem(0), 1)
            .unwrap();
        let mut sent = 0u64;
        for _round in 0..3 {
            for _ in 0..CHECKPOINT_INTERVAL + 50 {
                sent += 1;
                let text = format!("message {sent}");
                node.send(
                    &me,
                    &channel,
                    Content::text(text),
                    None,
                    idem(sent),
                    1 + sent,
                )
                .unwrap();
                journal.append(&node.take_stored()).unwrap();
                journal.checkpoint_if_due(&mut node).unwrap();
                journal.compact().unwrap();
            }
            node.ack(&me, &channel, sent / 2);
            drop(journal);

            let (reopened, contents) = Journal::open(&paths).unwrap();
            journal = reopened;
            assert!(contents.checkpoint.is_some());
            assert!(!contents.records.is_empty(), "the tail is replayed");
            let (mut restored, _) = seeded_node(b"journal checkpoints");
            restored
                .restore_checkpoint(&contents.checkpoint.unwrap())
                .unwrap();
            for record in contents.records {
                restored.restore(record);
            }
            restored.restored();
            restored.ack(&me, &channel, sent / 2);
            assert!(
                restored.checkpoint().unwrap() == node.checkpoint().unwrap(),
                "the restored node encodes another checkpoint"
            );
            let read =
                |node: &mut Node| format!("{:?}", node.read(&me, &channel, 0, usize::MAX).unwrap());
            assert_eq!(read(&mut restored), read(&mut node));
        }
        let size = |name: &str| fs::metadata(paths.dir.join(name)).map_or(0, |m| m.len());
        let held: usize = node.checkpoint().unwrap().rows.values().map(Vec::len).sum();
        assert!(
            size("journal.db") < 3 * held as u64,
            "{} bytes on disk for {held} bytes of entries",
            size("journal.db")
        );
        assert!(size("journal.db-wal") <= 1 << 20);
        let _ = fs::remove_dir_all(&paths.dir);
    }

    #[test]
    fn journal_keeps_what_is_appended_and_refuses_what_it_cannot_read() {
        let paths = scratch("journal");
        fs::create_dir_all(&paths.dir).unwrap();
        let (mut journal, records) = Journal::open(&paths).unwrap();
        assert!(records.records.is_empty());
        let stored = [
            Stored::Envelope(envelope(1)),
            Stored::Fork(envelope(1), envelope(2)),
            {
                let held = airc_proto::Envelope::open(&envelope(1), &Registry::default()).unwrap();
                Stored::Renewal {
                    identity: held.envelope.author,
                    channel: held.envelope.channel,
                    request: held.id,
                    enabled: true,
                }
            },
        ];
        journal.append(&stored).unwrap();
        journal.append(&[]).unwrap();
        drop(journal);
        let (mut journal, held) = Journal::open(&paths).unwrap();
        assert_eq!(held.records, stored);

        // A record that does not decode is refused, not skipped.
        journal.log.append([[0xff, 0xff, 0xff].as_slice()]).unwrap();
        drop(journal);
        assert!(matches!(Journal::open(&paths), Err(Error::Malformed(_))));

        // A journal of the earlier file format is no database.
        fs::write(paths.journal(), b"airc-journal 2\n".repeat(64)).unwrap();
        assert!(matches!(Journal::open(&paths), Err(Error::Store(_))));
        fs::remove_file(paths.journal()).unwrap();
        fs::write(paths.dir.join("journal"), b"airc-journal 2\n").unwrap();
        assert!(matches!(Journal::open(&paths), Err(Error::Malformed(_))));
        let _ = fs::remove_dir_all(&paths.dir);
    }
}
