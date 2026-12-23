//! Detached control traffic on already-authenticated, live participant routes.
use super::{Error, Invalid, Node};
use airc_crypto::{Digest, PublicKey};
use airc_net::{Datagram, PeerId};
use airc_proto::TransportBinding;
use airc_proto::introduction::delivery::{Capability, Control, Frame, Message};

/// Lifetime of a capability and upper bound on transport statement freshness.
pub const ROUTE_MS: u64 = 60_000;

impl Node {
    /// Require an existing direct relationship or active shared group.
    pub fn introduction_peer(&mut self, actor: &PublicKey, other: &PublicKey) -> bool {
        if actor == other
            || actor.suite != other.suite
            || self.locals.contains_key(other)
            || self.require_current_direct_parties(actor, other).is_err()
        {
            return false;
        }
        let ids: Vec<_> = self
            .lifecycle_open_channels()
            .filter(|id| !self.channels[*id].is_closed())
            .cloned()
            .collect();
        ids.iter().any(|id| {
            if id.is_direct() {
                return self.channels[id].direct_peer(actor) == Some(other);
            }
            self.has_member(id, actor) && self.has_member(id, other)
        })
    }

    /// Check both live route claims before releasing either request.
    pub fn introduction_route(&mut self, actor: &PublicKey, cap: &Capability, at: u64) -> bool {
        self.check_route(actor, &PeerId(cap.route.node_id.clone()), cap, at)
            .is_ok()
    }

    /// Send a signed capability only on an existing route with an eligible
    /// peer: version 2, which states route-hint support, then version 1,
    /// for builds that drop version 2 (ADR 0094). A receiver that reads
    /// both keeps the later one as the route.
    pub fn advertise_introductions(
        &mut self,
        actor: &PublicKey,
        peer: &PeerId,
        at: u64,
    ) -> crate::Result<()> {
        let identities: Vec<_> = self.peer_identities(peer, at).cloned().collect();
        if self.signing_hold().is_some()
            || !identities
                .iter()
                .any(|id| self.introduction_peer(actor, id))
        {
            return Ok(());
        }
        let local = self.locals.get(actor).ok_or(Error::UnknownIdentity)?;
        self.verify_current_delegation(&local.chain, actor, None, at)?;
        let mut cap = Capability {
            route: TransportBinding {
                identity: actor.clone(),
                transport: self.transport,
                node_id: self.peer.0.clone(),
                not_after_ms: at.saturating_add(ROUTE_MS),
            },
            kem: local.kem_public.clone(),
            route_hints: true,
        };
        let hinted = Frame::advertise(&cap, &local.secret, &self.registry)?;
        cap.route_hints = false;
        let plain = Frame::advertise(&cap, &local.secret, &self.registry)?;
        self.send_bytes(peer, hinted);
        self.send_bytes(peer, plain);
        Ok(())
    }

    fn check_route(
        &mut self,
        actor: &PublicKey,
        peer: &PeerId,
        cap: &Capability,
        at: u64,
    ) -> crate::Result<()> {
        let route = &cap.route;
        if route.node_id != peer.0
            || route.transport != self.transport
            || route.not_after_ms <= at
            || route.not_after_ms > at.saturating_add(2 * ROUTE_MS)
            || !self
                .peer_identities(peer, at)
                .any(|key| key == &route.identity)
            || !self.introduction_peer(actor, &route.identity)
            || self
                .kem_of(&route.identity)
                .is_some_and(|key| key != cap.kem)
        {
            return Err(Invalid("unavailable introduction route").into());
        }
        Ok(())
    }

    /// Only accept signed controls from the current endpoint of a known participant.
    pub fn open_introduction_frame(
        &mut self,
        actor: &PublicKey,
        packet: &Datagram,
        at: u64,
    ) -> crate::Result<Frame> {
        if packet.to != self.peer || self.peer_identities(&packet.from, at).next().is_none() {
            return Err(Invalid("unbound introduction endpoint").into());
        }
        let secret = self.kem_secrets.get(actor).ok_or(Error::UnknownIdentity)?;
        let frame = Frame::open(&packet.bytes, actor, secret, &self.registry)?;
        match &frame {
            Frame::Advertise(cap) => self.check_route(actor, &packet.from, cap, at)?,
            Frame::Sealed(control) => {
                if control.until_ms <= at
                    || control.until_ms > at.saturating_add(2 * ROUTE_MS)
                    || !self
                        .peer_identities(&packet.from, at)
                        .any(|key| key == &control.sender)
                    || !self.introduction_peer(actor, &control.sender)
                {
                    return Err(Invalid("stale introduction control").into());
                }
            }
        }
        Ok(frame)
    }

    /// Queue only a verified leg's control. Never route via a mailbox or chat.
    pub fn send_introduction_frame(
        &mut self,
        actor: &PublicKey,
        cap: &Capability,
        request: &Digest,
        message: Message,
        at: u64,
    ) -> crate::Result<()> {
        if self.signing_hold().is_some() {
            return Err(Error::SigningHeld);
        }
        let peer = PeerId(cap.route.node_id.clone());
        self.check_route(actor, &peer, cap, at)?;
        let local = self.locals.get(actor).ok_or(Error::UnknownIdentity)?;
        self.verify_current_delegation(&local.chain, actor, None, at)?;
        let control = Control {
            sender: actor.clone(),
            to: cap.route.identity.clone(),
            request: request.clone(),
            until_ms: at.saturating_add(ROUTE_MS),
            message,
        };
        let bytes = Frame::seal(
            &control,
            &local.secret,
            cap,
            &self.registry,
            &mut *self.entropy,
        )?;
        self.send_bytes(&peer, bytes);
        Ok(())
    }
}
