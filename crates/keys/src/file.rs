//! The format of `keys.json`: its versions, the encoding of its secrets,
//! reading it, and writing and upgrading it with backups.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use airc_crypto::suites::Classic;
use airc_crypto::{KemSecretKey, Registry, SecretKey, SuiteId, SymmetricKey};
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use zeroize::{ZeroizeOnDrop, Zeroizing};

use airc_state::{Error, Paths, check_version, io_at, replace};

use crate::credentials::CredentialRef;
use crate::{Keys, hex, sync_key_directory, unhex};

/// Version of `keys.json`. Version 3 adds the peer authentication key.
pub(crate) const KEY_FILE_VERSION: u32 = 3;
/// The version before the peer authentication key.
pub(crate) const V2: u32 = 2;
const LEGACY_VERSION: u32 = 1;

/// Associated data of the encrypted secrets of version 3.
const KEY_FILE_CONTEXT: &[u8] = b"airc keys v3";
/// Associated data of the encrypted secrets of version 2.
const V2_CONTEXT: &[u8] = b"airc keys v2";

#[derive(Serialize, Deserialize)]
pub(crate) struct KeyFile {
    pub(crate) version: u32,
    pub(crate) suite: u16,
    /// Identity public key, hexadecimal.
    pub(crate) identity: String,
    /// KEM public key, hexadecimal.
    pub(crate) kem: String,
    /// Peer authentication public key of suite `0x0003`, hexadecimal.
    /// Absent before version 3.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) peer_auth: Option<String>,
    /// The secrets, when they are not protected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) secrets: Option<Secrets>,
    /// The secrets, encrypted under a passphrase.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) sealed: Option<SealedSecrets>,
    /// Reference to the platform credential holding the secret keys.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) credential: Option<CredentialRef>,
    /// Whether this encrypted file consults the legacy passphrase store.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) passphrase_in_store: Option<bool>,
}

#[derive(Deserialize)]
struct KeyHeader {
    version: Option<u32>,
}

/// The historical writer used no version field and stored secret keys at
/// the top level. Borrow its hexadecimal strings from the zeroized input.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LegacyKeyFile<'a> {
    suite: u16,
    identity: &'a str,
    kem: &'a str,
    endpoint: &'a str,
}

impl LegacyKeyFile<'_> {
    fn into_current(self, path: &Path) -> Result<KeyFile, Error> {
        let malformed = || Error::Malformed(path.to_owned());
        // The unversioned writer only generated Classic identities.
        if self.suite != Classic::ID.0 {
            return Err(malformed());
        }
        let decode = |value: &str| {
            let mut key = Zeroizing::new([0; 32]);
            ::hex::decode_to_slice(value, &mut key[..]).map_err(|_| malformed())?;
            Ok::<_, Error>(key)
        };
        let registry = Registry::default();
        let suite = registry.get(Classic::ID)?;
        let signing = SecretKey::new(Classic::ID, decode(self.identity)?.to_vec());
        let kem = KemSecretKey::new(Classic::ID, decode(self.kem)?.to_vec());
        // The endpoint has no public field in the new file, but must still
        // be valid before we back up or replace anything.
        decode(self.endpoint)?;
        Ok(KeyFile {
            version: V2,
            suite: self.suite,
            identity: hex(&suite.sig_public(&signing)?.bytes),
            kem: hex(&suite.kem_public(&kem)?.bytes),
            peer_auth: None,
            secrets: Some(Secrets {
                identity: self.identity.to_owned(),
                kem: self.kem.to_owned(),
                endpoint: self.endpoint.to_owned(),
                peer_auth: None,
            }),
            sealed: None,
            credential: None,
            passphrase_in_store: None,
        })
    }
}

pub(crate) struct KeyDocument {
    pub(crate) file: KeyFile,
    /// The version and exact bytes of a file of an earlier version, kept
    /// for the backup its upgrade writes.
    pub(crate) original: Option<(u32, Zeroizing<Vec<u8>>)>,
}

impl KeyDocument {
    pub(crate) fn legacy_bytes(&self) -> Option<(u32, &[u8])> {
        self.original
            .as_ref()
            .map(|(version, bytes)| (*version, bytes.as_slice()))
    }
}

/// Secret keys, hexadecimal.
#[derive(Serialize, Deserialize, ZeroizeOnDrop)]
pub(crate) struct Secrets {
    pub(crate) identity: String,
    pub(crate) kem: String,
    pub(crate) endpoint: String,
    /// Peer authentication key of suite `0x0003`. Absent before version 3.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) peer_auth: Option<String>,
}

/// [`Secrets`] as JSON, encrypted with the suite AEAD under a key derived
/// from the passphrase with Argon2id.
#[derive(Serialize, Deserialize)]
pub(crate) struct SealedSecrets {
    pub(crate) salt: String,
    pub(crate) memory_kib: u32,
    pub(crate) iterations: u32,
    pub(crate) parallelism: u32,
    pub(crate) nonce: String,
    pub(crate) ciphertext: String,
}

/// Argon2id cost for new key files: 64 MiB, three passes, one lane.
pub(crate) const KDF_COST: (u32, u32, u32) = (64 * 1024, 3, 1);

/// Largest Argon2id cost accepted from a key file: 1 GiB, 16 passes, 16
/// lanes.
const MAX_KDF_COST: (u32, u32, u32) = (1024 * 1024, 16, 16);

pub(crate) fn passphrase_key(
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
pub(crate) fn key_file_aad(file: &KeyFile) -> Vec<u8> {
    match &file.peer_auth {
        Some(peer_auth) if file.version >= KEY_FILE_VERSION => [
            KEY_FILE_CONTEXT,
            file.identity.as_bytes(),
            file.kem.as_bytes(),
            peer_auth.as_bytes(),
        ]
        .concat(),
        _ => [V2_CONTEXT, file.identity.as_bytes(), file.kem.as_bytes()].concat(),
    }
}

impl Keys {
    pub(crate) fn read_document(paths: &Paths) -> Result<KeyDocument, Error> {
        let path = paths.keys();
        let bytes = Zeroizing::new(fs::read(&path).map_err(|e| match e.kind() {
            io::ErrorKind::NotFound => Error::Uninitialized(paths.dir.clone()),
            _ => io_at(&path)(e),
        })?);
        let header: KeyHeader =
            serde_json::from_slice(&bytes).map_err(|_| Error::Malformed(path.clone()))?;
        match header.version {
            None => {
                let legacy: LegacyKeyFile<'_> =
                    serde_json::from_slice(&bytes).map_err(|_| Error::Malformed(path.clone()))?;
                return Ok(KeyDocument {
                    file: legacy.into_current(&path)?,
                    original: Some((LEGACY_VERSION, bytes)),
                });
            }
            Some(found) => check_version(&path, found, V2..=KEY_FILE_VERSION)?,
        }
        let file: KeyFile =
            serde_json::from_slice(&bytes).map_err(|_| Error::Malformed(path.clone()))?;
        let choices = [
            file.secrets.is_some(),
            file.sealed.is_some(),
            file.credential.is_some(),
        ];
        if choices.into_iter().filter(|present| *present).count() != 1
            || file
                .credential
                .as_ref()
                .is_some_and(|value| !value.is_valid())
            || (file.version == KEY_FILE_VERSION) != file.peer_auth.is_some()
        {
            return Err(Error::Malformed(path));
        }
        let original = (file.version < KEY_FILE_VERSION).then_some((file.version, bytes));
        Ok(KeyDocument { file, original })
    }

    pub(crate) fn read_file(paths: &Paths) -> Result<KeyFile, Error> {
        Self::read_document(paths).map(|document| document.file)
    }

    /// Upgrades a key file of an earlier version whose secrets are in
    /// clear, and keeps the original beside it. Reading public keys makes
    /// no changes to disk; [`Keys::load`] upgrades a file whose secrets
    /// are sealed or in the credential store.
    pub fn upgrade(paths: &Paths) -> Result<(), Error> {
        let document = Self::read_document(paths)?;
        if document.original.is_none() || document.file.secrets.is_none() {
            return Ok(());
        }
        Self::load(paths, None).map(drop)
    }
}

pub(crate) fn write_key_file(
    path: &Path,
    file: &KeyFile,
    original: Option<(u32, &[u8])>,
) -> Result<(), Error> {
    let json = Zeroizing::new(serde_json::to_vec_pretty(file).expect("keys serialize"));
    match original {
        Some((version, bytes)) => {
            airc_state::upgrade::replace_upgraded(path, version, bytes, &json)
        }
        None => replace(path, &json),
    }
}

/// Removes the upgrade backups of the key file, `keys.json.v1` and
/// `keys.json.v2`, that hold secret keys in clear, once the key file no
/// longer does. Returns the paths removed.
pub(crate) fn remove_clear_backups(paths: &Paths) -> Result<Vec<PathBuf>, Error> {
    let mut removed = Vec::new();
    for version in [LEGACY_VERSION, V2] {
        let mut backup = paths.keys().into_os_string();
        backup.push(format!(".v{version}"));
        let backup = PathBuf::from(backup);
        let bytes = match fs::read(&backup) {
            Ok(bytes) => Zeroizing::new(bytes),
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(io_at(&backup)(error)),
        };
        if holds_clear_secrets(&bytes) {
            fs::remove_file(&backup).map_err(io_at(&backup))?;
            removed.push(backup);
        }
    }
    if !removed.is_empty() {
        sync_key_directory(paths)?;
    }
    Ok(removed)
}

/// Whether the bytes of a key file of version 2 or earlier hold secret keys
/// in clear: an unversioned file always does, a version 2 file when it has
/// `secrets`. Bytes that are not such a file are kept.
fn holds_clear_secrets(bytes: &[u8]) -> bool {
    #[derive(Deserialize)]
    struct Probe {
        version: Option<u32>,
        #[serde(default)]
        secrets: Option<serde::de::IgnoredAny>,
        #[serde(default)]
        identity: Option<serde::de::IgnoredAny>,
    }
    match serde_json::from_slice::<Probe>(bytes) {
        Ok(Probe {
            version: None,
            identity,
            ..
        }) => identity.is_some(),
        Ok(Probe {
            version: Some(V2),
            secrets,
            ..
        }) => secrets.is_some(),
        _ => false,
    }
}
