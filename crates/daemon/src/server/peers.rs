//! Local access to transport peer discovery.

use std::collections::BTreeSet;

use airc_net::PeerId;
use airc_net::iroh::{Error, PeerAddr};
use serde_json::{Value, json};

use super::{Core, Request, Shared, api, now, result, text};

fn hint(addr: PeerAddr) -> api::PeerHint {
    api::PeerHint {
        peer: text::peer(&addr.peer),
        addr: text::peer_addr(&addr),
    }
}

impl Shared {
    pub(super) async fn handle_peer(&self, request: Request) -> Result<Value, api::Error> {
        match request {
            Request::PeerAdd { addr } => {
                let parsed =
                    text::parse_peer_addr(&addr).ok_or_else(|| api::Error::argument("address"))?;
                self.transport
                    .add_peer(&parsed)
                    .map_err(|_| api::Error::argument("address"))?;
                let mut core = self.core();
                core.saved.peers.retain(|held| {
                    text::parse_peer_addr(held).is_none_or(|a| a.peer != parsed.peer)
                });
                core.saved.peers.push(addr.clone());
                core.saved.store(&self.paths)?;
                core.node.sync(&parsed.peer, now())?;
                result(self.peer(&parsed.peer, Some(addr)))
            }
            Request::PeerList => {
                let core = self.core();
                let peers: Vec<api::Peer> = self
                    .peers(&core)
                    .union(&core.owner_routes)
                    .map(|peer| {
                        let addr = if core.owner_routes.contains(peer) {
                            self.transport
                                .configured_address(peer)
                                .as_ref()
                                .map(text::peer_addr)
                        } else {
                            core.saved
                                .peers
                                .iter()
                                .find(|t| text::parse_peer_addr(t).is_some_and(|a| &a.peer == peer))
                                .cloned()
                        };
                        self.peer(peer, addr)
                    })
                    .collect();
                Ok(json!({ "peers": peers }))
            }
            Request::PeerDiscover { addr } => self.discover_peers(&addr).await,
            Request::PeerLookup { peer } => self.lookup_peer(&peer).await,
            _ => unreachable!("request belongs to the peer dispatcher"),
        }
    }

    fn peer(&self, peer: &PeerId, addr: Option<String>) -> api::Peer {
        let connection = self.transport.peer_connection(peer);
        api::Peer {
            peer: text::peer(peer),
            addr,
            connected: connection.is_some(),
            key_exchange: connection.and_then(|connection| connection.key_exchange),
        }
    }

    pub(super) fn owner_only(&self, core: &Core, peer: &PeerId) -> bool {
        core.owner_routes.contains(peer) && !self.transport.has_public_address(peer)
    }

    /// Endpoints used for ordinary channel sync and fetches. Pairing alone
    /// does not turn an endpoint into a channel peer.
    pub(super) fn peers(&self, core: &Core) -> BTreeSet<PeerId> {
        let mut peers: BTreeSet<PeerId> = self
            .transport
            .connected()
            .into_iter()
            .filter(|peer| !self.owner_only(core, peer))
            .collect();
        peers.extend(
            core.saved
                .peers
                .iter()
                .filter_map(|token| text::parse_peer_addr(token))
                .map(|addr| addr.peer)
                .filter(|peer| !self.owner_only(core, peer)),
        );
        peers
    }

    pub(super) async fn lookup_peer(&self, endpoint: &str) -> Result<Value, api::Error> {
        let id = text::unhex(endpoint).ok_or_else(|| api::Error::argument("endpoint ID"))?;
        let addr = self
            .transport
            .lookup(&PeerId(id))
            .await
            .map_err(|error| match error {
                Error::PeerId => api::Error::argument("endpoint ID"),
                _ => api::Error {
                    code: "peer_not_found".to_owned(),
                    message: "address lookup found no route to the endpoint".to_owned(),
                    retryable: true,
                },
            })?;
        Ok(json!(hint(addr)))
    }

    pub(super) async fn discover_peers(&self, token: &str) -> Result<Value, api::Error> {
        let addr = text::parse_peer_addr(token).ok_or_else(|| api::Error::argument("address"))?;
        let found = self
            .transport
            .discover(&addr)
            .await
            .map_err(|error| match error {
                Error::Address(_) | Error::PeerId => api::Error::argument("address"),
                Error::HybridRequired => api::Error::new(
                    "peer_hybrid_required",
                    "the bootstrap connection did not negotiate X25519MLKEM768",
                ),
                Error::SharingDisabled => api::Error::new(
                    "peer_sharing_disabled",
                    "the bootstrap peer has sharing disabled",
                ),
                _ => api::Error {
                    code: "peer_discovery_failed".to_owned(),
                    message: "the bootstrap peer did not complete discovery".to_owned(),
                    retryable: true,
                },
            })?;
        let peers: Vec<_> = found.into_iter().map(hint).collect();
        Ok(json!({ "peers": peers }))
    }
}
