//! Endpoint addresses: conversion between [`PeerAddr`] and iroh's, and the
//! addresses the application gave.

use std::collections::HashMap;
use std::net::SocketAddr;

use ::iroh::{EndpointAddr, EndpointId, RelayUrl};

use super::Error;
use crate::{PeerAddr, PeerId};

impl PeerAddr {
    /// Checks the endpoint key, relay URLs, and advertised socket addresses.
    pub fn validate(&self) -> Result<(), Error> {
        if let Some(unusable) = self.direct.iter().find(|addr| !usable(addr)) {
            return Err(Error::Address(unusable.to_string()));
        }
        self.to_iroh().map(drop)
    }

    pub(super) fn to_iroh(&self) -> Result<EndpointAddr, Error> {
        let mut addr = EndpointAddr::new(endpoint_id(&self.peer)?);
        for relay in &self.relays {
            addr = addr.with_relay_url(relay_url(relay)?);
        }
        for socket in &self.direct {
            addr = addr.with_ip_addr(*socket);
        }
        Ok(addr)
    }

    pub(super) fn from_iroh(addr: &EndpointAddr) -> Self {
        Self {
            peer: peer_id(&addr.id),
            relays: addr.relay_urls().map(ToString::to_string).collect(),
            direct: addr.ip_addrs().copied().collect(),
        }
    }
}

pub(super) fn usable(addr: &SocketAddr) -> bool {
    addr.port() != 0 && !addr.ip().is_unspecified() && !addr.ip().is_multicast()
}

pub(super) fn relay_url(url: &str) -> Result<RelayUrl, Error> {
    url.parse().map_err(|_| Error::Address(url.to_owned()))
}

pub(super) fn peer_id(id: &EndpointId) -> PeerId {
    PeerId(id.as_bytes().to_vec())
}

/// Lookup key for maps populated with validated endpoint IDs. Constructing
/// an endpoint for a new route or dial still checks the curve point.
pub(super) fn endpoint_bytes(peer: &PeerId) -> Result<&[u8; 32], Error> {
    peer.0.as_slice().try_into().map_err(|_| Error::PeerId)
}

pub(super) fn endpoint_id(peer: &PeerId) -> Result<EndpointId, Error> {
    EndpointId::from_bytes(endpoint_bytes(peer)?).map_err(|_| Error::PeerId)
}

#[derive(Default)]
struct Routes {
    peers: HashMap<EndpointId, EndpointAddr>,
    /// Counted because multiple configured endpoints can name one socket.
    direct: HashMap<SocketAddr, usize>,
}

impl Routes {
    fn insert(&mut self, addr: EndpointAddr) {
        for socket in addr.ip_addrs() {
            *self.direct.entry(*socket).or_default() += 1;
        }
        if let Some(previous) = self.peers.insert(addr.id, addr) {
            for socket in previous.ip_addrs() {
                let count = self.direct.get_mut(socket).expect("indexed route");
                *count -= 1;
                if *count == 0 {
                    self.direct.remove(socket);
                }
            }
        }
    }
}

#[derive(Default)]
pub(super) struct AddressBook {
    advertised: Routes,
    private: Routes,
    sponsored: Routes,
}

impl AddressBook {
    pub(super) fn add_advertised(&mut self, addr: EndpointAddr) {
        self.advertised.insert(addr);
    }

    pub(super) fn add_private(&mut self, addr: EndpointAddr) {
        self.private.insert(addr);
    }

    pub(super) fn set_sponsored(&mut self, peers: HashMap<EndpointId, EndpointAddr>) {
        let mut direct = HashMap::new();
        for socket in peers.values().flat_map(EndpointAddr::ip_addrs) {
            *direct.entry(*socket).or_default() += 1;
        }
        self.sponsored = Routes { peers, direct };
    }

    pub(super) fn advertised(&self) -> &HashMap<EndpointId, EndpointAddr> {
        &self.advertised.peers
    }

    pub(super) fn contains(&self, peer: &[u8; 32]) -> bool {
        self.advertised.peers.contains_key(peer)
            || self.private.peers.contains_key(peer)
            || self.sponsored.peers.contains_key(peer)
    }

    pub(super) fn contains_direct(&self, socket: &SocketAddr) -> bool {
        self.advertised.direct.contains_key(socket)
            || self.private.direct.contains_key(socket)
            || self.sponsored.direct.contains_key(socket)
    }

    pub(super) fn route(&self, peer: &[u8; 32]) -> Option<EndpointAddr> {
        match (
            self.advertised.peers.get(peer),
            self.private.peers.get(peer),
        ) {
            (Some(public), Some(private)) => Some(EndpointAddr::from_parts(
                public.id,
                public.addrs.union(&private.addrs).cloned(),
            )),
            (Some(addr), None) | (None, Some(addr)) => Some(addr.clone()),
            (None, None) => self.sponsored.peers.get(peer).cloned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_borrowed_endpoint_matches_only_its_own_routes() {
        let id = ::iroh::SecretKey::from_bytes(&[1; 32]).public();
        let other = ::iroh::SecretKey::from_bytes(&[2; 32]).public();
        let public = "127.0.0.1:5000".parse().unwrap();
        let private = "127.0.0.1:5001".parse().unwrap();
        let mut book = AddressBook::default();
        book.add_advertised(EndpointAddr::new(id).with_ip_addr(public));
        book.add_private(EndpointAddr::new(id).with_ip_addr(private));

        let peer = peer_id(&id);
        let bytes = endpoint_bytes(&peer).unwrap();
        assert!(book.contains(bytes));
        assert_eq!(
            book.route(bytes),
            Some(
                EndpointAddr::new(id)
                    .with_ip_addr(public)
                    .with_ip_addr(private)
            )
        );
        assert!(!book.contains(other.as_bytes()));
        assert!(book.route(other.as_bytes()).is_none());
        let mut longer = peer;
        longer.0.push(0);
        assert!(endpoint_bytes(&longer).is_err());
    }

    #[test]
    fn a_socket_stays_indexed_only_while_an_approved_route_uses_it() {
        let first = ::iroh::SecretKey::from_bytes(&[1; 32]).public();
        let second = ::iroh::SecretKey::from_bytes(&[2; 32]).public();
        let shared = "127.0.0.1:5000".parse().unwrap();
        let replacement = "127.0.0.1:5001".parse().unwrap();
        let mut book = AddressBook::default();
        book.add_private(EndpointAddr::new(first).with_ip_addr(shared));
        book.add_private(EndpointAddr::new(second).with_ip_addr(shared));

        book.add_private(EndpointAddr::new(first).with_ip_addr(replacement));
        assert!(book.contains_direct(&shared));
        assert!(book.contains_direct(&replacement));
        book.add_private(EndpointAddr::new(second));
        assert!(!book.contains_direct(&shared));

        book.set_sponsored([(first, EndpointAddr::new(first).with_ip_addr(shared))].into());
        assert!(book.contains_direct(&shared));
        book.set_sponsored(HashMap::new());
        assert!(!book.contains_direct(&shared));
        assert!(book.contains_direct(&replacement));
    }
}
