//! Local access to transport peer discovery.

use std::collections::{BTreeMap, BTreeSet};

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
                result(api::Peer {
                    peer: text::peer(&parsed.peer),
                    addr: Some(addr),
                    connected: self.transport.connected().contains(&parsed.peer),
                    release: core.node.peer_release(&parsed.peer).map(Into::into),
                    observed_sync: core.node.peer_sync_version(&parsed.peer),
                    version_notices: Vec::new(),
                })
            }
            Request::PeerList => {
                let core = self.core();
                let connected: BTreeSet<_> = self.transport.connected().into_iter().collect();
                let mut peers: BTreeMap<_, _> =
                    connected.iter().cloned().map(|id| (id, None)).collect();
                for token in &core.saved.peers {
                    if let Some(addr) = text::parse_peer_addr(token) {
                        peers.insert(addr.peer, Some(token.clone()));
                    }
                }
                let mut notices: BTreeMap<_, Vec<_>> = BTreeMap::new();
                for (peer, notice) in version_notices(&core) {
                    peers.entry(peer.clone()).or_default();
                    notices.entry(peer).or_default().push(notice);
                }
                let peers: Vec<_> = peers
                    .into_iter()
                    .map(|(peer, addr)| api::Peer {
                        addr,
                        connected: connected.contains(&peer),
                        peer: text::peer(&peer),
                        release: core.node.peer_release(&peer).map(Into::into),
                        observed_sync: core.node.peer_sync_version(&peer),
                        version_notices: notices.remove(&peer).unwrap_or_default(),
                    })
                    .collect();
                Ok(json!({ "peers": peers }))
            }
            Request::PeerDiscover { addr } => self.discover_peers(&addr).await,
            Request::PeerLookup { peer } => self.lookup_peer(&peer).await,
            _ => unreachable!("request belongs to the peer dispatcher"),
        }
    }

    /// Connected endpoints and endpoints saved by address.
    pub(super) fn peers(&self, core: &Core) -> BTreeSet<PeerId> {
        let mut peers: BTreeSet<PeerId> = self.transport.connected().into_iter().collect();
        peers.extend(
            core.saved
                .peers
                .iter()
                .filter_map(|token| text::parse_peer_addr(token))
                .map(|addr| addr.peer),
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

pub(super) fn version_notices(core: &Core) -> impl Iterator<Item = (PeerId, api::PeerVersion)> {
    core.node
        .version_observations()
        .map(|(peer, kind, notice)| {
            let (layer, supported) = match kind {
                airc_node::VersionKind::Sync => (api::VersionLayer::Sync, airc_proto::WIRE_VERSION),
                airc_node::VersionKind::Envelope => (
                    api::VersionLayer::Envelope,
                    airc_proto::MAX_ENVELOPE_VERSION,
                ),
            };
            (
                peer.clone(),
                api::PeerVersion {
                    peer: text::peer(peer),
                    layer,
                    version: notice.version,
                    supported,
                    count: notice.count,
                },
            )
        })
}
