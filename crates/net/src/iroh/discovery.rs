//! Explicit discovery requests over authenticated QUIC connections.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use ::iroh::EndpointId;
use ::iroh::endpoint::Connection;
use n0_future::StreamExt;

use super::{Error, PeerAddr, Shared, Transport, endpoint_id, peer_id};
use crate::PeerId;

const REQUEST: &[u8] = b"airc/share-known-peers/v1";
const MAX_PEERS: usize = 32;
const MAX_ADDRESSES: usize = 8;
const MAX_REPLY_BYTES: usize = 12 * 1024;
const TIMEOUT: Duration = Duration::from_secs(5);
const INTERVAL: Duration = Duration::from_millis(250);

type DirectPeers = BTreeMap<[u8; 32], Vec<SocketAddr>>;

impl Shared {
    pub(super) fn serve_discovery(self: &Arc<Self>, connection: Connection) {
        connection.set_max_concurrent_bi_streams(1u32.into());
        let shared = Arc::clone(self);
        tokio::spawn(async move {
            while let Ok((mut send, mut recv)) = connection.accept_bi().await {
                let _ = tokio::time::timeout(TIMEOUT, async {
                    let request = recv.read_to_end(REQUEST.len()).await.ok()?;
                    if request != REQUEST {
                        return None;
                    }
                    let peers = shared
                        .share_known_peers
                        .then(|| shared.direct_peers(connection.remote_id()));
                    let reply = postcard::to_allocvec(&peers).ok()?;
                    send.write_all(&reply).await.ok()?;
                    send.finish().ok()
                })
                .await;
                tokio::time::sleep(INTERVAL).await;
            }
        });
    }

    fn direct_peers(&self, requester: EndpointId) -> DirectPeers {
        let addresses = self.addresses.lock().expect("lock");
        let ordered: BTreeMap<_, _> = addresses.iter().collect();
        ordered
            .into_iter()
            .filter(|(id, _)| **id != requester && **id != self.endpoint.id())
            .filter_map(|(id, addr)| {
                let sockets: Vec<_> = addr
                    .ip_addrs()
                    .filter(|socket| usable(socket))
                    .take(MAX_ADDRESSES)
                    .copied()
                    .collect();
                (!sockets.is_empty()).then_some((*id.as_bytes(), sockets))
            })
            .take(MAX_PEERS)
            .collect()
    }
}

impl Transport {
    /// Looks up an endpoint key in the configured address lookup services.
    /// This returns an address hint without connecting or adding the peer.
    pub async fn lookup(&self, peer: &PeerId) -> Result<PeerAddr, Error> {
        let id = endpoint_id(peer)?;
        let lookup = self
            .shared
            .endpoint
            .address_lookup()
            .map_err(|_| Error::NoAddress)?;
        tokio::time::timeout(TIMEOUT, async {
            let mut answers = std::pin::pin!(lookup.resolve(id));
            while let Some(reply) = answers.next().await {
                let Ok(Ok(item)) = reply else {
                    continue;
                };
                let mut addr = PeerAddr::from_iroh(&item.into_endpoint_addr());
                if !self.relayed {
                    addr.relays.clear();
                }
                if !self.direct {
                    addr.direct.clear();
                }
                if addr.peer == *peer && (!addr.direct.is_empty() || !addr.relays.is_empty()) {
                    return Ok(addr);
                }
            }
            Err(Error::NoAddress)
        })
        .await
        .map_err(|_| Error::NoAddress)?
    }

    /// Requests direct addresses from a bootstrap endpoint that has opted
    /// into sharing. The result contains address hints. It does not contact
    /// the suggested endpoints or update the configured peer list.
    pub async fn discover(&self, bootstrap: &PeerAddr) -> Result<Vec<PeerAddr>, Error> {
        let addr = bootstrap.to_iroh()?;
        let peers = tokio::time::timeout(TIMEOUT, async {
            let connection = self.shared.dial(addr).await?;
            let (mut send, mut recv) = connection.open_bi().await.map_err(|_| Error::Discovery)?;
            send.write_all(REQUEST)
                .await
                .map_err(|_| Error::Discovery)?;
            send.finish().map_err(|_| Error::Discovery)?;
            let bytes = recv
                .read_to_end(MAX_REPLY_BYTES)
                .await
                .map_err(|_| Error::Discovery)?;
            let (reply, remaining): (Option<DirectPeers>, _) =
                postcard::take_from_bytes(&bytes).map_err(|_| Error::Discovery)?;
            if !remaining.is_empty() {
                return Err(Error::Discovery);
            }
            reply.ok_or(Error::SharingDisabled)
        })
        .await
        .map_err(|_| Error::Discovery)??;
        if peers.len() > MAX_PEERS {
            return Err(Error::Discovery);
        }
        let local = self.peer_id();
        peers
            .into_iter()
            .filter_map(|(id, direct)| {
                let peer = peer_id(&EndpointId::from_bytes(&id).ok()?);
                (peer != local && peer != bootstrap.peer).then_some(PeerAddr {
                    peer,
                    relays: Vec::new(),
                    direct,
                })
            })
            .map(|addr| {
                if addr.direct.is_empty()
                    || addr.direct.len() > MAX_ADDRESSES
                    || !addr.direct.iter().all(usable)
                {
                    return Err(Error::Discovery);
                }
                Ok(addr)
            })
            .collect()
    }
}

fn usable(addr: &SocketAddr) -> bool {
    addr.port() != 0 && !addr.ip().is_unspecified() && !addr.ip().is_multicast()
}
