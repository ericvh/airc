//! Local access to transport peer discovery.

use airc_net::iroh::Error;
use serde_json::{Value, json};

use super::{Shared, api, text};

impl Shared {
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
        let peers: Vec<_> = found
            .into_iter()
            .map(|addr| api::PeerHint {
                peer: text::peer(&addr.peer),
                addr: text::peer_addr(&addr),
            })
            .collect();
        Ok(json!({ "peers": peers }))
    }
}
