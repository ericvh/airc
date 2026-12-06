//! Consent of a successor identity to replace a member of a group.

use airc_crypto::{KemPublicKey, PublicKey, Registry};
use serde::{Deserialize, Serialize};

use crate::{ChannelId, Delegation, Error, Result, Signable, Signed, limits};

/// Authorizes the former identity to replace its seat with this signer.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Rotation {
    /// Group channel where the rotation may take effect.
    pub channel: ChannelId,
    /// Member that must sign the rotation envelope.
    pub former: PublicKey,
    /// Successor signing identity.
    pub replacement: PublicKey,
    /// Successor key for encrypted epoch deliveries.
    pub replacement_kem: KemPublicKey,
    /// Chain from the same owner when the former member is delegated.
    pub replacement_chain: Vec<Signed<Delegation>>,
}

impl Signable for Rotation {
    const DOMAIN: &'static str = "airc/identity-rotation/v1";

    fn signer(&self) -> &PublicKey {
        &self.replacement
    }

    fn validate(&self, _registry: &Registry) -> Result<()> {
        let suite = self.channel.suite();
        if self.channel.is_direct()
            || self.former == self.replacement
            || self.former.suite != suite
            || self.replacement.suite != suite
            || self.replacement_kem.suite != suite
            || self.replacement_chain.len() > limits::MAX_CHAIN_LINKS
        {
            return Err(Error::Invalid("invalid identity rotation"));
        }
        Ok(())
    }
}
