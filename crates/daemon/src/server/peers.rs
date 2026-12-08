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
                // Adding the same peer again keeps when it was first added.
                core.saved
                    .peer_history
                    .entry(text::peer(&parsed.peer))
                    .or_default()
                    .added_ms
                    .get_or_insert_with(now);
                core.saved.store(&self.paths)?;
                core.node.sync(&parsed.peer, now())?;
                result(self.peer(&core, &parsed.peer, Some(addr), Vec::new()))
            }
            Request::PeerList => {
                let core = self.core();
                let mut peer_ids = self.peers(&core);
                peer_ids.extend(core.owner_routes.iter().cloned());
                let mut notices: BTreeMap<_, Vec<_>> = BTreeMap::new();
                for (peer, notice) in version_notices(&core) {
                    peer_ids.insert(peer.clone());
                    notices.entry(peer).or_default().push(notice);
                }
                let peers: Vec<_> = peer_ids
                    .into_iter()
                    .map(|peer| {
                        let addr = if core.owner_routes.contains(&peer) {
                            self.transport
                                .configured_address(&peer)
                                .as_ref()
                                .map(text::peer_addr)
                        } else {
                            core.saved
                                .peers
                                .iter()
                                .find(|t| text::parse_peer_addr(t).is_some_and(|a| a.peer == peer))
                                .cloned()
                        };
                        let notices = notices.remove(&peer).unwrap_or_default();
                        self.peer(&core, &peer, addr, notices)
                    })
                    .collect();
                Ok(json!({ "peers": peers }))
            }
            Request::PeerDiscover { addr } => self.discover_peers(&addr).await,
            Request::PeerLookup { peer } => self.lookup_peer(&peer).await,
            _ => unreachable!("request belongs to the peer dispatcher"),
        }
    }

    fn peer(
        &self,
        core: &Core,
        peer: &PeerId,
        addr: Option<String>,
        version_notices: Vec<api::PeerVersion>,
    ) -> api::Peer {
        let connection = self.transport.peer_connection(peer);
        let contact = self.transport.contact(peer);
        let history = core
            .saved
            .peer_history
            .get(&text::peer(peer))
            .copied()
            .unwrap_or_default();
        let connected = connection.is_some();
        let now = now();
        let connected_ms = if connected {
            Some(now)
        } else {
            contact.connected_ms.max(history.connected_ms)
        };
        api::Peer {
            peer: text::peer(peer),
            addr,
            connected,
            key_exchange: connection.and_then(|connection| connection.key_exchange),
            release: core.node.peer_release(peer).map(Into::into),
            observed_sync: core.node.peer_sync_version(peer),
            version_notices,
            state: Some(api::PeerState::of(
                connected,
                connected_ms,
                contact.failing_since_ms,
                now,
            )),
            added_ms: history.added_ms,
            connected_ms,
            failing_since_ms: contact.failing_since_ms,
            failure: contact.failure,
        }
    }

    /// Writes when each peer added by address was last connected, and
    /// forgets peers no longer added. True when the history changed.
    pub(super) fn record_contacts(&self, core: &mut Core) -> bool {
        let now = now();
        let saved: BTreeSet<PeerId> = core
            .saved
            .peers
            .iter()
            .filter_map(|token| text::parse_peer_addr(token))
            .map(|addr| addr.peer)
            .collect();
        let mut changed = false;
        let before = core.saved.peer_history.len();
        let keep: BTreeSet<String> = saved.iter().map(text::peer).collect();
        core.saved
            .peer_history
            .retain(|peer, _| keep.contains(peer));
        changed |= core.saved.peer_history.len() != before;
        for peer in &saved {
            let seen = if self.transport.peer_connection(peer).is_some() {
                Some(now)
            } else {
                self.transport.contact(peer).connected_ms
            };
            let Some(seen) = seen else {
                continue;
            };
            let history = core.saved.peer_history.entry(text::peer(peer)).or_default();
            if history.connected_ms.is_none_or(|known| known < seen) {
                history.connected_ms = Some(seen);
                changed = true;
            }
        }
        changed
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
