//! Updates of the daemon identity's delegation.

use serde_json::Value;

use super::{Request, Shared, api, now, text};

impl Shared {
    /// Reloads the delegation from the state directory, or adopts one
    /// given, and answers with the status under the new delegation.
    pub(super) fn handle_identity(&self, request: Request) -> Result<Value, api::Error> {
        let me = &self.me;
        let status = {
            let mut core = self.core();
            let at = now();
            match request {
                Request::IdentityReload => {
                    let identity = crate::identity::load(&self.paths, at)?;
                    core.node
                        .set_delegation(me, &identity.chain, at)
                        .map_err(super::node_error)?;
                    core.identity = identity;
                }
                Request::IdentityAdopt { delegation } => {
                    let chain = text::parse_delegation(&delegation)
                        .ok_or_else(|| api::Error::argument("delegation"))?;
                    let principal = core
                        .node
                        .verify_current_delegation(&chain, me, None, at)
                        .map_err(|error| api::Error::new("delegation", error.to_string()))?;
                    crate::state::replace(
                        &self.paths.delegation(),
                        text::delegation(&chain).as_bytes(),
                    )?;
                    // This identity and its current histories still apply under the lock.
                    core.node
                        .set_delegation(me, &chain, at)
                        .map_err(super::node_error)?;
                    core.identity.chain = chain;
                    core.identity.owner = principal.owner;
                    core.identity.kind = principal.kind;
                }
                _ => unreachable!("request belongs to the identity dispatcher"),
            }
            self.status_with(&mut core)?
        };
        self.invalidate_streams(|stream| stream.reader == *me);
        Ok(status)
    }
}
