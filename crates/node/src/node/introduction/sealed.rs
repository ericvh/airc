//! Journal 35 encodes a sealed row as (version, nonce, ciphertext).
use airc_crypto::{Entropy, Suite, SymmetricKey};
use airc_proto::{Error::Invalid, decode_strict};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
pub(super) struct Sealed {
    version: u8,
    #[serde(with = "airc_crypto::bytes")]
    nonce: Vec<u8>,
    #[serde(with = "airc_crypto::bytes")]
    ciphertext: Vec<u8>,
}

impl Sealed {
    pub(super) fn row(&self) -> crate::Result<Vec<u8>> {
        let bytes = airc_proto::encode(self)?;
        if bytes.len() > super::MAX_INTRODUCTION_ROW_BYTES as usize {
            return Err(Invalid("oversized local introduction").into());
        }
        Ok(bytes)
    }

    pub(super) fn decode(bytes: &[u8]) -> crate::Result<Self> {
        Ok(decode_strict(bytes)?)
    }

    pub(super) fn new(
        suite: &dyn Suite,
        key: &SymmetricKey,
        aad: &[u8],
        plain: &[u8],
        entropy: &mut dyn Entropy,
    ) -> crate::Result<Self> {
        let mut nonce = vec![0; suite.aead_nonce_len()];
        entropy.fill(&mut nonce)?;
        let ciphertext = suite.seal(key, &nonce, aad, plain)?;
        Ok(Self {
            version: 1,
            nonce,
            ciphertext,
        })
    }

    pub(super) fn open(
        &self,
        suite: &dyn Suite,
        key: &SymmetricKey,
        aad: &[u8],
    ) -> crate::Result<Vec<u8>> {
        if self.version != 1 || self.nonce.len() != suite.aead_nonce_len() {
            return Err(Invalid("invalid introduction journal record").into());
        }
        Ok(suite.open(key, &self.nonce, aad, &self.ciphertext)?)
    }
}

// The scan can cross unrelated private records. A local client may
// continue the scan without learning their journal selectors.
const CURSOR: &str = "airc introduction scan cursor v1";

impl super::Node {
    fn cursor_key(&self, actor: &airc_crypto::PublicKey) -> crate::Result<SymmetricKey> {
        let local = self
            .locals
            .get(actor)
            .ok_or(super::Error::UnknownIdentity)?;
        let suite = self.registry.get(actor.suite)?;
        Ok(suite.derive_key(CURSOR, local.secret.expose(), suite.aead_key_len()))
    }

    /// Protect a local scan position for continuation by this participant.
    pub fn introduction_cursor(
        &mut self,
        actor: &airc_crypto::PublicKey,
        position: &[u8; 48],
    ) -> crate::Result<Vec<u8>> {
        let suite = self.registry.get(actor.suite)?;
        Sealed::new(
            suite,
            &self.cursor_key(actor)?,
            CURSOR.as_bytes(),
            position,
            &mut *self.entropy,
        )?
        .row()
    }

    /// Recover a local position. This grants no authority over the row.
    pub fn open_introduction_cursor(
        &self,
        actor: &airc_crypto::PublicKey,
        bytes: &[u8],
    ) -> crate::Result<[u8; 48]> {
        let suite = self.registry.get(actor.suite)?;
        let position =
            Sealed::decode(bytes)?.open(suite, &self.cursor_key(actor)?, CURSOR.as_bytes())?;
        position
            .try_into()
            .map_err(|_| Invalid("invalid introduction cursor").into())
    }
}
