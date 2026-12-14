//! The private identity keeps only its own authenticated copy of the
//! delivered contact. Never store the other leg, primary or introducer here.
use super::{Error, Node, Sealed};
use airc_crypto::{KeyFingerprint, PublicKey, SymmetricKey};
use airc_proto::{Error::Invalid, Signable, decode_strict, encode, introduction::Contact};

const SEAL: &str = "airc introduction private contact v1";
const INDEX: &str = "airc introduction private contact row v1";

impl Node {
    fn handoff_key(&self, actor: &PublicKey) -> crate::Result<SymmetricKey> {
        let local = self.locals.get(actor).ok_or(Error::UnknownIdentity)?;
        let suite = self.registry.get(actor.suite)?;
        Ok(suite.derive_key(SEAL, local.secret.expose(), suite.aead_key_len()))
    }

    /// The one opaque contact slot for this independent private identity.
    pub fn private_contact_selector(&self, actor: &PublicKey) -> crate::Result<[u8; 48]> {
        let key = self.handoff_key(actor)?;
        Ok(KeyFingerprint::of(INDEX, &[key.expose()]).to_bytes())
    }

    fn handoff_context(&self, actor: &PublicKey) -> crate::Result<Vec<u8>> {
        let local = self.locals.get(actor).ok_or(Error::UnknownIdentity)?;
        if !local.chain.is_empty() {
            return Err(Invalid("private contact requires an independent identity").into());
        }
        Ok(encode(&(
            actor,
            &local.kem_public,
            self.transport,
            &self.peer.0,
        ))?)
    }

    /// Seal a previously verified peer contact for the initial private
    /// journal. The caller must first check the recipient's durable decision
    /// and the selected identity. This method grants no consent.
    pub fn seal_private_contact(
        &mut self,
        actor: &PublicKey,
        peer: &Contact,
        now_ms: u64,
    ) -> crate::Result<Vec<u8>> {
        peer.validate(&self.registry)?;
        if self.locals.contains_key(&peer.route.identity)
            || peer.route.not_after_ms <= now_ms
            || peer.route.transport != self.transport
            || peer.route.node_id == self.peer.0
            || peer.kem_key == self.kem_key(actor)?
        {
            return Err(Invalid("invalid private contact").into());
        }
        let sealed = Sealed::new(
            self.registry.get(actor.suite)?,
            &self.handoff_key(actor)?,
            &self.handoff_context(actor)?,
            &encode(peer)?,
            &mut *self.entropy,
        )?;
        Ok(encode(&sealed)?)
    }

    /// Read a delivered peer contact, authenticated to this private identity,
    /// KEM key and endpoint. An expired routing claim must never be dialled.
    pub fn open_private_contact(&self, actor: &PublicKey, row: &[u8]) -> crate::Result<Contact> {
        let bytes = Sealed::decode(row)?.open(
            self.registry.get(actor.suite)?,
            &self.handoff_key(actor)?,
            &self.handoff_context(actor)?,
        )?;
        let peer: Contact = decode_strict(&bytes)?;
        peer.validate(&self.registry)?;
        self.require_current_direct_parties(actor, &peer.route.identity)?;
        Ok(peer)
    }
}

impl Node {
    /// Actor-private lookup for one verified primary handoff or coordinator acknowledgement.
    pub fn introduction_delivery_key(
        &self,
        actor: &PublicKey,
        id: &airc_crypto::Digest,
    ) -> crate::Result<[u8; 48]> {
        let key = self.handoff_key(actor)?;
        Ok(KeyFingerprint::of(
            "airc introduction delivery row v1",
            &[key.expose(), &encode(id)?],
        )
        .to_bytes())
    }

    /// Store evidence separately from the time-limited release state.
    pub fn seal_introduction_delivery(
        &mut self,
        actor: &PublicKey,
        selector: &[u8; 48],
        value: &[u8],
    ) -> crate::Result<Vec<u8>> {
        Sealed::new(
            self.registry.get(actor.suite)?,
            &self.handoff_key(actor)?,
            selector,
            value,
            &mut *self.entropy,
        )?
        .row()
    }

    /// Authenticate the saved delivery to this request and acting primary.
    pub fn open_introduction_delivery(
        &self,
        actor: &PublicKey,
        selector: &[u8; 48],
        row: &[u8],
    ) -> crate::Result<Vec<u8>> {
        Sealed::decode(row)?.open(
            self.registry.get(actor.suite)?,
            &self.handoff_key(actor)?,
            selector,
        )
    }
}
