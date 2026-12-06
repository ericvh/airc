//! The state directory.
//!
//! | File | Content |
//! |---|---|
//! | `keys.json` | Public keys, and the identity, KEM, and endpoint secret keys, optionally encrypted under a passphrase. Mode 0600 |
//! | `delegation` | The identity's delegation chain, if it has an owner |
//! | `journal` | Every stored envelope and fork proof, in the order accepted |
//! | `state.json` | Peers, tracked channels, read cursors |
//! | `daemon.sock` | The local API, while the daemon runs |

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use airc_crypto::suites::Classic;
use airc_crypto::{
    Entropy, KemPublicKey, KemSecretKey, OsEntropy, PublicKey, Registry, SecretKey, SuiteId,
    SymmetricKey,
};
use airc_node::Stored;
use airc_proto::{decode_strict, encode};
use serde::{Deserialize, Serialize};

use crate::text::{hex, unhex};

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
    /// The keys are encrypted and no passphrase was given.
    #[error("the keys in {0} are protected by a passphrase")]
    Locked(PathBuf),
    /// The passphrase does not open the keys.
    #[error("wrong passphrase")]
    Passphrase,
    /// The delegation chain is invalid for this identity.
    #[error("delegation: {0}")]
    Delegation(String),
    /// Key generation failed.
    #[error(transparent)]
    Crypto(#[from] airc_crypto::Error),
}

fn io_at(path: &Path) -> impl FnOnce(io::Error) -> Error + '_ {
    move |source| Error::Io {
        path: path.to_owned(),
        source,
    }
}

/// Locations inside a state directory.
#[derive(Clone, Debug)]
pub struct Paths {
    /// The directory.
    pub dir: PathBuf,
}

impl Paths {
    /// The directory given, or `$AIRC_STATE_DIR`, or `$XDG_STATE_HOME/airc`,
    /// or `~/.local/state/airc`.
    pub fn resolve(explicit: Option<PathBuf>) -> Self {
        let env = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty());
        let dir = explicit
            .or_else(|| env("AIRC_STATE_DIR").map(PathBuf::from))
            .or_else(|| env("XDG_STATE_HOME").map(|d| PathBuf::from(d).join("airc")))
            .unwrap_or_else(|| {
                PathBuf::from(env("HOME").unwrap_or_default()).join(".local/state/airc")
            });
        Self { dir }
    }

    /// `keys.json`.
    pub fn keys(&self) -> PathBuf {
        self.dir.join("keys.json")
    }

    /// `delegation`: the identity's delegation chain as a token.
    pub fn delegation(&self) -> PathBuf {
        self.dir.join("delegation")
    }

    /// `journal`.
    pub fn journal(&self) -> PathBuf {
        self.dir.join("journal")
    }

    /// `state.json`.
    pub fn saved(&self) -> PathBuf {
        self.dir.join("state.json")
    }

    /// `daemon.sock`.
    pub fn socket(&self) -> PathBuf {
        self.dir.join("daemon.sock")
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
}

/// Secret keys, hexadecimal.
#[derive(Serialize, Deserialize)]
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
    passphrase: &str,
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
    let mut key = [0u8; 32];
    argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params)
        .hash_password_into(passphrase.as_bytes(), &salt, &mut key)
        .map_err(|_| malformed())?;
    Ok(SymmetricKey::new(Classic::ID, key.to_vec()))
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
    pub fn create(paths: &Paths, passphrase: Option<&str>) -> Result<Self, Error> {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&paths.dir)
            .map_err(io_at(&paths.dir))?;
        let path = paths.keys();
        if path.exists() {
            return Err(Error::Initialized(paths.dir.clone()));
        }
        let registry = Registry::default();
        let suite = registry.get(Classic::ID)?;
        let (identity, _) = suite.sig_keygen(&mut OsEntropy)?;
        let (kem, _) = suite.kem_keygen(&mut OsEntropy)?;
        let mut endpoint = [0u8; 32];
        OsEntropy.fill(&mut endpoint)?;
        let keys = Self {
            identity,
            kem,
            endpoint,
        };
        keys.write(paths, passphrase, KDF_COST)?;
        Ok(keys)
    }

    /// Writes the key file, replacing an existing one atomically.
    fn write(
        &self,
        paths: &Paths,
        passphrase: Option<&str>,
        cost: (u32, u32, u32),
    ) -> Result<(), Error> {
        let registry = Registry::default();
        let suite = registry.get(self.identity.suite)?;
        let secrets = Secrets {
            identity: hex(self.identity.expose()),
            kem: hex(self.kem.expose()),
            endpoint: hex(&self.endpoint),
        };
        let mut file = KeyFile {
            version: KEY_FILE_VERSION,
            suite: self.identity.suite.0,
            identity: hex(&suite.sig_public(&self.identity)?.bytes),
            kem: hex(&suite.kem_public(&self.kem)?.bytes),
            secrets: None,
            sealed: None,
        };
        let path = paths.keys();
        match passphrase {
            None => file.secrets = Some(secrets),
            Some(passphrase) => {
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
                let key = passphrase_key(passphrase, &sealed, &path)?;
                let plain = serde_json::to_vec(&secrets).expect("secrets serialize");
                sealed.ciphertext = hex(&suite.seal(&key, &nonce, &key_file_aad(&file), &plain)?);
                file.sealed = Some(sealed);
            }
        }
        let temporary = paths.dir.join("keys.json.tmp");
        let _ = fs::remove_file(&temporary);
        let mut out = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temporary)
            .map_err(io_at(&temporary))?;
        let json = serde_json::to_vec_pretty(&file).expect("keys serialize");
        out.write_all(&json).map_err(io_at(&temporary))?;
        out.sync_all().map_err(io_at(&temporary))?;
        fs::rename(&temporary, &path).map_err(io_at(&path))
    }

    fn read_file(paths: &Paths) -> Result<KeyFile, Error> {
        let path = paths.keys();
        let bytes = fs::read(&path).map_err(|e| match e.kind() {
            io::ErrorKind::NotFound => Error::Uninitialized(paths.dir.clone()),
            _ => io_at(&path)(e),
        })?;
        let file: KeyFile =
            serde_json::from_slice(&bytes).map_err(|_| Error::Malformed(path.clone()))?;
        if file.version != KEY_FILE_VERSION || file.secrets.is_some() == file.sealed.is_some() {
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
        })
    }

    /// Reads the secret keys. Protected keys need their passphrase.
    pub fn load(paths: &Paths, passphrase: Option<&str>) -> Result<Self, Error> {
        let file = Self::read_file(paths)?;
        let path = paths.keys();
        let malformed = || Error::Malformed(path.clone());
        let secrets = match (&file.secrets, &file.sealed) {
            (Some(_), _) => file.secrets.as_ref().expect("checked"),
            (None, Some(sealed)) => {
                let passphrase = passphrase.ok_or_else(|| Error::Locked(paths.dir.clone()))?;
                let registry = Registry::default();
                let suite = registry.get(SuiteId(file.suite))?;
                let key = passphrase_key(passphrase, sealed, &path)?;
                let nonce = unhex(&sealed.nonce).ok_or_else(malformed)?;
                let ciphertext = unhex(&sealed.ciphertext).ok_or_else(malformed)?;
                let plain = suite
                    .open(&key, &nonce, &key_file_aad(&file), &ciphertext)
                    .map_err(|_| Error::Passphrase)?;
                &serde_json::from_slice::<Secrets>(&plain).map_err(|_| malformed())?
            }
            (None, None) => return Err(malformed()),
        };
        let suite = SuiteId(file.suite);
        Ok(Self {
            identity: SecretKey::new(suite, unhex(&secrets.identity).ok_or_else(malformed)?),
            kem: KemSecretKey::new(suite, unhex(&secrets.kem).ok_or_else(malformed)?),
            endpoint: unhex(&secrets.endpoint)
                .and_then(|b| b.try_into().ok())
                .ok_or_else(malformed)?,
        })
    }

    /// Rewrites the key file under another passphrase, or under none.
    pub fn protect(paths: &Paths, current: Option<&str>, new: Option<&str>) -> Result<(), Error> {
        Self::load(paths, current)?.write(paths, new, KDF_COST)
    }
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
    /// Invitations this daemon issued and still honours.
    #[serde(default)]
    pub invites: Vec<IssuedInvite>,
    /// Invitations this daemon used and has not been admitted under yet.
    #[serde(default)]
    pub joins: Vec<String>,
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

impl Saved {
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
        let temporary = paths.dir.join("state.json.tmp");
        let json = serde_json::to_vec_pretty(self).expect("state serializes");
        // The file holds invitation secrets.
        let _ = fs::remove_file(&temporary);
        let mut out = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temporary)
            .map_err(io_at(&temporary))?;
        out.write_all(&json).map_err(io_at(&temporary))?;
        out.sync_all().map_err(io_at(&temporary))?;
        fs::rename(&temporary, &path).map_err(io_at(&path))
    }
}

/// First bytes of a journal: a name and the format version.
const JOURNAL_HEADER: &[u8] = b"airc-journal 2\n";

/// Largest record: a fork proof of two envelopes at the payload limit, with
/// room for signatures and framing.
const MAX_RECORD_BYTES: usize = 4 * airc_proto::limits::MAX_PAYLOAD_BYTES;

/// Bytes before a record's payload: length, length check, payload check.
const RECORD_HEADER_BYTES: usize = 12;

/// First four bytes of the BLAKE3 hash of `parts`.
fn check(parts: &[&[u8]]) -> [u8; 4] {
    let registry = Registry::default();
    let suite = registry.get(Classic::ID).expect("built-in suite");
    let digest = suite.hash(parts);
    digest.bytes[..4].try_into().expect("four bytes")
}

/// The append-only file of what the node stored: envelopes and fork proofs.
///
/// After [`JOURNAL_HEADER`], a record is a little-endian `u32` payload
/// length, a check of the length, a check of the payload, and the payload:
/// the canonical encoding of a [`Stored`]. The checks tell an interrupted
/// write, which leaves a valid length and too few bytes at the end of the
/// file, from corruption, which is refused.
pub struct Journal {
    path: PathBuf,
    file: File,
}

impl Journal {
    /// Opens the journal and returns its records. An incomplete record at
    /// the end, left by an interrupted write, is cut off. A file of another
    /// version and a file with a damaged record are refused.
    pub fn open(paths: &Paths) -> Result<(Self, Vec<Stored>), Error> {
        let path = paths.journal();
        let mut file = OpenOptions::new()
            .read(true)
            .append(true)
            .create(true)
            .mode(0o600)
            .open(&path)
            .map_err(io_at(&path))?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).map_err(io_at(&path))?;
        if bytes.len() < JOURNAL_HEADER.len() && JOURNAL_HEADER.starts_with(&bytes) {
            // New, or interrupted while the header was written.
            file.set_len(0).map_err(io_at(&path))?;
            file.write_all(JOURNAL_HEADER).map_err(io_at(&path))?;
            file.sync_data().map_err(io_at(&path))?;
            return Ok((Self { path, file }, Vec::new()));
        }
        if !bytes.starts_with(JOURNAL_HEADER) {
            return Err(Error::Malformed(path));
        }
        let mut records = Vec::new();
        let mut at = JOURNAL_HEADER.len();
        while let Some(header) = bytes.get(at..at + RECORD_HEADER_BYTES) {
            let malformed = || Error::Malformed(path.clone());
            let len = u32::from_le_bytes(header[..4].try_into().expect("four bytes")) as usize;
            if header[4..8] != check(&[b"length", &header[..4]]) || len > MAX_RECORD_BYTES {
                return Err(malformed());
            }
            let start = at + RECORD_HEADER_BYTES;
            let Some(record) = bytes.get(start..start + len) else {
                break;
            };
            if header[8..12] != check(&[b"record", record]) {
                return Err(malformed());
            }
            records.push(decode_strict(record).map_err(|_| malformed())?);
            at = start + len;
        }
        if at < bytes.len() {
            file.set_len(at as u64).map_err(io_at(&path))?;
        }
        Ok((Self { path, file }, records))
    }

    /// Appends records and flushes them to the device.
    pub fn append(&mut self, records: &[Stored]) -> Result<(), Error> {
        if records.is_empty() {
            return Ok(());
        }
        let mut out = Vec::new();
        for record in records {
            let bytes = encode(record).map_err(|_| Error::Malformed(self.path.clone()))?;
            let len = (bytes.len() as u32).to_le_bytes();
            out.extend(len);
            out.extend(check(&[b"length", &len]));
            out.extend(check(&[b"record", &bytes]));
            out.extend(bytes);
        }
        self.file.write_all(&out).map_err(io_at(&self.path))?;
        self.file.sync_data().map_err(io_at(&self.path))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> Paths {
        let dir = std::env::temp_dir().join(format!("airc-state-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        Paths { dir }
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
            .write(&paths, Some("correct horse"), (64, 1, 1))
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
            Keys::load(&paths, Some("wrong")),
            Err(Error::Passphrase)
        ));
        let opened = Keys::load(&paths, Some("correct horse")).unwrap();
        assert_eq!(opened.identity.expose(), created.identity.expose());
        assert_eq!(opened.kem.expose(), created.kem.expose());
        assert_eq!(opened.endpoint, created.endpoint);

        // A file that asks for an absurd derivation cost is refused before
        // any memory is taken.
        let hostile = text.replace("\"memory_kib\": 64", "\"memory_kib\": 4294967295");
        assert_ne!(hostile, text);
        fs::write(paths.keys(), hostile).unwrap();
        assert!(matches!(
            Keys::load(&paths, Some("correct horse")),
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
            Keys::load(&paths, Some("correct horse")),
            Err(Error::Passphrase)
        ));
        let _ = fs::remove_dir_all(&paths.dir);
        let _ = fs::remove_dir_all(&other.dir);
    }

    fn protected_identity_bytes(paths: &Paths) -> Vec<u8> {
        Keys::public(paths).unwrap().identity.bytes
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
        };
        let channel = genesis.channel_id(&registry).unwrap();
        Envelope {
            auth: vec![MsgId(channel.digest().clone())],
            ..Envelope::new(channel, public, 0, None, Body::Acl(AclOp::Leave))
        }
        .seal(&secret, &registry)
        .unwrap()
    }

    #[test]
    fn journal_keeps_complete_records_and_refuses_damage_and_other_versions() {
        let paths = scratch("journal");
        fs::create_dir_all(&paths.dir).unwrap();
        let (journal, records) = Journal::open(&paths).unwrap();
        assert!(records.is_empty());
        drop(journal);
        assert_eq!(fs::read(paths.journal()).unwrap(), JOURNAL_HEADER);

        let framed = |payload: &[u8]| {
            let len = (payload.len() as u32).to_le_bytes();
            let mut out = len.to_vec();
            out.extend(check(&[b"length", &len]));
            out.extend(check(&[b"record", payload]));
            out.extend(payload);
            out
        };
        let record = encode(&Stored::Fork(envelope(1), envelope(2))).unwrap();
        let mut good = JOURNAL_HEADER.to_vec();
        good.extend(framed(&record));
        good.extend(framed(&record));

        // An interrupted record at the end is cut off, wherever it stops.
        for cut in [1, 5, RECORD_HEADER_BYTES, RECORD_HEADER_BYTES + 3] {
            let mut bytes = good.clone();
            bytes.extend(&framed(&record)[..cut]);
            fs::write(paths.journal(), &bytes).unwrap();
            let (_, records) = Journal::open(&paths).unwrap();
            assert_eq!(records.len(), 2);
            assert_eq!(fs::read(paths.journal()).unwrap(), good);
        }

        // Damage is refused and nothing is cut off: a changed length, a
        // changed payload, and a record that does not decode.
        let first = JOURNAL_HEADER.len();
        for (at, flip) in [(first, 0x40), (first + 2, 0x01), (first + 20, 0x01)] {
            let mut bytes = good.clone();
            bytes[at] ^= flip;
            fs::write(paths.journal(), &bytes).unwrap();
            assert!(matches!(Journal::open(&paths), Err(Error::Malformed(_))));
            assert_eq!(fs::read(paths.journal()).unwrap(), bytes);
        }
        let mut bytes = JOURNAL_HEADER.to_vec();
        bytes.extend(framed(&[0xff, 0xff, 0xff]));
        fs::write(paths.journal(), &bytes).unwrap();
        assert!(matches!(Journal::open(&paths), Err(Error::Malformed(_))));

        // What is appended is read back.
        fs::write(paths.journal(), JOURNAL_HEADER).unwrap();
        let (mut journal, _) = Journal::open(&paths).unwrap();
        let stored = [
            Stored::Envelope(envelope(1)),
            Stored::Fork(envelope(1), envelope(2)),
        ];
        journal.append(&stored).unwrap();
        drop(journal);
        assert_eq!(Journal::open(&paths).unwrap().1, stored);

        fs::write(paths.journal(), b"airc-journal 9\nrest").unwrap();
        assert!(matches!(Journal::open(&paths), Err(Error::Malformed(_))));
        let _ = fs::remove_dir_all(&paths.dir);
    }
}
