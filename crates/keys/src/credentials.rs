//! Platform storage for the actual private keys.

use airc_crypto::{Entropy, OsEntropy, Suite, suites::Classic};
use serde::{Deserialize, Serialize};

const SERVICE: &str = "airc.identity-keys";
const PASSPHRASE_SERVICE: &str = "airc";

use super::KeyFile;

pub(super) fn passphrase_entry(file: &KeyFile) -> keyring::Result<keyring::Entry> {
    let hash = Classic.hash(&[b"airc/passphrase-account/v1", file.identity.as_bytes()]);
    let account = format!("{:04x}-{}", file.suite, super::hex(&hash.bytes));
    keyring::Entry::new(PASSPHRASE_SERVICE, &account)
}

pub(super) fn passphrase_entries(file: &KeyFile) -> impl Iterator<Item = keyring::Entry> {
    let legacy = format!("{:04x}:{}", file.suite, file.identity);
    [
        passphrase_entry(file).ok(),
        (legacy.len() <= 512)
            .then(|| keyring::Entry::new(PASSPHRASE_SERVICE, &legacy).ok())
            .flatten(),
    ]
    .into_iter()
    .flatten()
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct CredentialRef {
    version: u8,
    id: String,
}

impl CredentialRef {
    pub(super) fn generate() -> Result<Self, airc_crypto::Error> {
        let mut random = [0u8; 16];
        OsEntropy.fill(&mut random)?;
        Ok(Self {
            version: 1,
            id: super::hex(&random),
        })
    }

    /// The entry's name in the store.
    #[cfg(test)]
    pub(super) fn id(&self) -> &str {
        &self.id
    }

    pub(super) fn is_valid(&self) -> bool {
        self.version == 1
            && self.id.len() == 32
            && self.id.bytes().all(|byte| byte.is_ascii_hexdigit())
    }
}

pub(super) trait CredentialStore {
    fn get(&self, reference: &CredentialRef) -> keyring::Result<Vec<u8>>;
    fn put(&self, reference: &CredentialRef, bytes: &[u8]) -> keyring::Result<()>;
    fn delete(&self, reference: &CredentialRef);
}

pub(super) struct SystemCredentials;

impl CredentialStore for SystemCredentials {
    fn get(&self, reference: &CredentialRef) -> keyring::Result<Vec<u8>> {
        keyring::Entry::new(SERVICE, &reference.id)?.get_secret()
    }

    fn put(&self, reference: &CredentialRef, bytes: &[u8]) -> keyring::Result<()> {
        keyring::Entry::new(SERVICE, &reference.id)?.set_secret(bytes)
    }

    fn delete(&self, reference: &CredentialRef) {
        if let Ok(entry) = keyring::Entry::new(SERVICE, &reference.id) {
            let _ = entry.delete_credential();
        }
    }
}
