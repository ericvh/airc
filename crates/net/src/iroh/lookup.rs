//! Address lookup: endpoint addresses from the configured local-network and
//! DNS services, without connecting.

use std::time::Duration;

use ::iroh::{EndpointAddr, EndpointId};
use n0_future::{Stream, StreamExt};

use super::{Error, Transport, endpoint_id};
use crate::{PeerAddr, PeerId};

/// Longest time one lookup takes.
const TIMEOUT: Duration = Duration::from_secs(5);

impl Transport {
    /// Looks up an endpoint key in the configured address lookup services.
    /// This returns an address hint without connecting or adding the peer.
    pub async fn lookup(&self, peer: &PeerId) -> Result<PeerAddr, Error> {
        let id = endpoint_id(peer)?;
        let lookup = self.lookup_addresses(id).ok_or(Error::NoAddress)?;
        tokio::time::timeout(TIMEOUT, async {
            let mut answers = std::pin::pin!(lookup);
            while let Some(reply) = answers.next().await {
                let mut addr = PeerAddr::from_iroh(&reply);
                if self.relays == super::Relays::Disabled {
                    addr.relays.clear();
                }
                if !self.direct {
                    addr.direct.clear();
                }
                if !addr.direct.is_empty() || !addr.relays.is_empty() {
                    return Ok(addr);
                }
            }
            Err(Error::NoAddress)
        })
        .await
        .map_err(|_| Error::NoAddress)?
    }

    pub(super) fn lookup_addresses(
        &self,
        peer: EndpointId,
    ) -> Option<impl Stream<Item = EndpointAddr> + use<>> {
        let lookup = self.shared.endpoint.address_lookup().ok()?;
        (!lookup.is_empty()).then(|| {
            lookup.resolve(peer).filter_map(move |reply| {
                let Ok(Ok(item)) = reply else {
                    return None;
                };
                (item.endpoint_id() == peer).then(|| item.into_endpoint_addr())
            })
        })
    }
}
