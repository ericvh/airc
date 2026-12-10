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

pub(super) fn endpoint_id(peer: &PeerId) -> Result<EndpointId, Error> {
    let bytes: &[u8; 32] = peer.0.as_slice().try_into().map_err(|_| Error::PeerId)?;
    EndpointId::from_bytes(bytes).map_err(|_| Error::PeerId)
}

#[derive(Default)]
pub(super) struct AddressBook {
    pub(super) advertised: HashMap<EndpointId, EndpointAddr>,
    pub(super) private: HashMap<EndpointId, EndpointAddr>,
    pub(super) sponsored: HashMap<EndpointId, EndpointAddr>,
}

impl AddressBook {
    pub(super) fn contains(&self, peer: &EndpointId) -> bool {
        self.advertised.contains_key(peer)
            || self.private.contains_key(peer)
            || self.sponsored.contains_key(peer)
    }

    pub(super) fn route(&self, peer: &EndpointId) -> Option<EndpointAddr> {
        match (self.advertised.get(peer), self.private.get(peer)) {
            (Some(public), Some(private)) => Some(EndpointAddr::from_parts(
                *peer,
                public.addrs.union(&private.addrs).cloned(),
            )),
            (Some(addr), None) | (None, Some(addr)) => Some(addr.clone()),
            (None, None) => self.sponsored.get(peer).cloned(),
        }
    }
}
