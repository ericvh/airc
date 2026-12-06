//! Platform storage for the actual private keys.

use airc_crypto::{Entropy, OsEntropy};
use serde::{Deserialize, Serialize};

const SERVICE: &str = "airc.identity-keys";

#[derive(Clone, Serialize, Deserialize)]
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
            id: crate::text::hex(&random),
        })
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
