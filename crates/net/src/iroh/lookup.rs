//! Address lookup: endpoint addresses from the configured local-network and
//! DNS services, without connecting.

use std::time::Duration;

use n0_future::StreamExt;

use super::{Error, Transport, endpoint_id};
use crate::{PeerAddr, PeerId};

/// Longest time one lookup takes.
const TIMEOUT: Duration = Duration::from_secs(5);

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
}
