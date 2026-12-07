//! The local profile and its per-channel publication state.

use std::fs;
use std::io;

use airc_crypto::{Entropy, OsEntropy};
use serde::{Deserialize, Serialize};

use super::{Error, Paths, io_at, replace};
use crate::text::{hex, unhex};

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
