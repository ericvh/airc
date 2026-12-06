//! The state directory.
//!
//! | File | Content |
//! |---|---|
//! | `keys.json` | Identity, KEM, and endpoint secret keys. Mode 0600 |
//! | `journal` | Every stored envelope, in the order accepted |
//! | `state.json` | Peers, tracked channels, read cursors |
//! | `daemon.sock` | The local API, while the daemon runs |

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use airc_crypto::suites::Classic;
use airc_crypto::{Entropy, KemSecretKey, OsEntropy, Registry, SecretKey, SuiteId};
use airc_proto::{Envelope, Signed, decode_strict, encode};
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

#[derive(Serialize, Deserialize)]
struct KeyFile {
    suite: u16,
    identity: String,
    kem: String,
    endpoint: String,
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

impl Keys {
    /// Creates the directory with mode 0700 and writes fresh keys of suite
    /// `0x0001` with mode 0600. Fails if keys exist.
    pub fn create(paths: &Paths) -> Result<Self, Error> {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&paths.dir)
            .map_err(io_at(&paths.dir))?;
        let registry = Registry::default();
        let suite = registry.get(Classic::ID)?;
        let (identity, _) = suite.sig_keygen(&mut OsEntropy)?;
        let (kem, _) = suite.kem_keygen(&mut OsEntropy)?;
        let mut endpoint = [0u8; 32];
        OsEntropy.fill(&mut endpoint)?;
        let file = KeyFile {
            suite: Classic::ID.0,
            identity: hex(identity.expose()),
            kem: hex(kem.expose()),
            endpoint: hex(&endpoint),
        };
        let path = paths.keys();
        let mut out = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
            .map_err(|e| match e.kind() {
                io::ErrorKind::AlreadyExists => Error::Initialized(paths.dir.clone()),
                _ => io_at(&path)(e),
            })?;
        let json = serde_json::to_vec_pretty(&file).expect("keys serialize");
        out.write_all(&json).map_err(io_at(&path))?;
        out.sync_all().map_err(io_at(&path))?;
        Ok(Self {
            identity,
            kem,
            endpoint,
        })
    }

    /// Reads the keys.
    pub fn load(paths: &Paths) -> Result<Self, Error> {
        let path = paths.keys();
        let bytes = fs::read(&path).map_err(|e| match e.kind() {
            io::ErrorKind::NotFound => Error::Uninitialized(paths.dir.clone()),
            _ => io_at(&path)(e),
        })?;
        let malformed = || Error::Malformed(path.clone());
        let file: KeyFile = serde_json::from_slice(&bytes).map_err(|_| malformed())?;
        let suite = SuiteId(file.suite);
        Ok(Self {
            identity: SecretKey::new(suite, unhex(&file.identity).ok_or_else(malformed)?),
            kem: KemSecretKey::new(suite, unhex(&file.kem).ok_or_else(malformed)?),
            endpoint: unhex(&file.endpoint)
                .and_then(|b| b.try_into().ok())
                .ok_or_else(malformed)?,
        })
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
        fs::write(&temporary, json).map_err(io_at(&temporary))?;
        fs::rename(&temporary, &path).map_err(io_at(&path))
    }
}

/// The append-only file of stored envelopes. A record is a little-endian
/// `u32` length and the canonical encoding of a signed envelope.
pub struct Journal {
    path: PathBuf,
    file: File,
}

impl Journal {
    /// Opens the journal and returns its envelopes. An incomplete record at
    /// the end, left by an interrupted write, is cut off.
    pub fn open(paths: &Paths) -> Result<(Self, Vec<Signed<Envelope>>), Error> {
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
        let mut envelopes = Vec::new();
        let mut at = 0;
        while let Some(header) = bytes.get(at..at + 4) {
            let len = u32::from_le_bytes(header.try_into().expect("four bytes")) as usize;
            let Some(record) = bytes.get(at + 4..at + 4 + len) else {
                break;
            };
            envelopes.push(decode_strict(record).map_err(|_| Error::Malformed(path.clone()))?);
            at += 4 + len;
        }
        if at < bytes.len() {
            file.set_len(at as u64).map_err(io_at(&path))?;
        }
        Ok((Self { path, file }, envelopes))
    }

    /// Appends envelopes and flushes them to the device.
    pub fn append(&mut self, envelopes: &[Signed<Envelope>]) -> Result<(), Error> {
        if envelopes.is_empty() {
            return Ok(());
        }
        let mut out = Vec::new();
        for envelope in envelopes {
            let bytes = encode(envelope).map_err(|_| Error::Malformed(self.path.clone()))?;
            out.extend((bytes.len() as u32).to_le_bytes());
            out.extend(bytes);
        }
        self.file.write_all(&out).map_err(io_at(&self.path))?;
        self.file.sync_data().map_err(io_at(&self.path))
    }
}
