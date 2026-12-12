//! Pair keys have no meaning outside this acting identity's journal.
use super::{Error, Node};
use airc_crypto::{KeyFingerprint, PublicKey};

const PAIR: &str = "airc introduction suggestion v1";

impl Node {
    /// Derive an opaque local suppression marker independent of the pair order.
    pub fn suggestion_key(
        &self,
        actor: &PublicKey,
        a: &PublicKey,
        b: &PublicKey,
    ) -> crate::Result<[u8; 48]> {
        let local = self.locals.get(actor).ok_or(Error::UnknownIdentity)?;
        let suite = self.registry.get(actor.suite)?;
        let key = suite.derive_key(PAIR, local.secret.expose(), suite.aead_key_len());
        let mut pair = [a, b];
        pair.sort();
        Ok(
            KeyFingerprint::of(PAIR, &[key.expose(), &airc_proto::encode(&(actor, pair))?])
                .to_bytes(),
        )
    }

    /// Decide from local memberships alone. Never ask either party about the other.
    pub fn suggest_introduction(
        &mut self,
        actor: &PublicKey,
        a: &PublicKey,
        b: &PublicKey,
    ) -> bool {
        if a == b || !self.introduction_peer(actor, a) || !self.introduction_peer(actor, b) {
            return false;
        }
        let groups: Vec<_> = self
            .lifecycle_open_channels()
            .filter(|id| !id.is_direct() && !self.channels[*id].is_closed())
            .cloned()
            .collect();
        !groups.iter().any(|id| {
            [actor, a, b]
                .into_iter()
                .all(|identity| self.has_member(id, identity))
        })
    }
}
