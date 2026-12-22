//! The private identity keeps only its own authenticated copy of the
//! delivered contact. Never store the other leg, primary or introducer here.
//!
//! The sealed row holds the contact, then its route hints when it has any
//! (journal 41). A row without hints is the row of journal 40.
use super::{Error, Node, Sealed};
use airc_crypto::{KeyFingerprint, PublicKey, SymmetricKey};
use airc_proto::introduction::{Contact, HintedContact};
use airc_proto::{Error::Invalid, Signable, decode_strict, encode};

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

    /// Seal a previously verified peer contact and the route hints it
    /// carried for the initial private journal. The caller must first check
    /// the recipient's durable decision and the selected identity. This
    /// method grants no consent.
    pub fn seal_private_contact(
        &mut self,
        actor: &PublicKey,
        peer: &Contact,
        route_hints: &[String],
        now_ms: u64,
    ) -> crate::Result<Vec<u8>> {
        peer.validate(&self.registry)?;
        HintedContact::check_hints(route_hints)?;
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
            &encode_contact(peer, route_hints)?,
            &mut *self.entropy,
        )?;
        Ok(encode(&sealed)?)
    }

    /// Read a delivered peer contact and its route hints, authenticated to
    /// this private identity, KEM key and endpoint. An expired routing
    /// claim must never be dialled.
    pub fn open_private_contact(
        &self,
        actor: &PublicKey,
        row: &[u8],
    ) -> crate::Result<(Contact, Vec<String>)> {
        let bytes = Sealed::decode(row)?.open(
            self.registry.get(actor.suite)?,
            &self.handoff_key(actor)?,
            &self.handoff_context(actor)?,
        )?;
        let (peer, route_hints) = decode_contact(&bytes)?;
        peer.validate(&self.registry)?;
        self.require_current_direct_parties(actor, &peer.route.identity)?;
        Ok((peer, route_hints))
    }
}

/// Encodes a delivered contact for local storage: the contact, then its
/// route hints when it has any. Without hints the bytes are the contact's.
pub fn encode_contact(peer: &Contact, route_hints: &[String]) -> airc_proto::Result<Vec<u8>> {
    if route_hints.is_empty() {
        encode(peer)
    } else {
        encode(&(peer, route_hints))
    }
}

/// Decodes what [`encode_contact`] wrote and checks the hints.
pub fn decode_contact(bytes: &[u8]) -> airc_proto::Result<(Contact, Vec<String>)> {
    if let Ok(peer) = decode_strict(bytes) {
        return Ok((peer, Vec::new()));
    }
    let (peer, route_hints): (Contact, Vec<String>) = decode_strict(bytes)?;
    if route_hints.is_empty() {
        return Err(airc_proto::Error::NonCanonical);
    }
    HintedContact::check_hints(&route_hints)?;
    Ok((peer, route_hints))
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
