//! Group rotation operations for local clients.

use serde_json::Value;

use super::{Request, Shared, api, channel, identity_arg, now, result, text};

impl Shared {
    pub(super) fn handle_rotation(&self, request: Request) -> Result<Value, api::Error> {
        match request {
            Request::IdentityRotationProof {
                channel: token,
                former,
            } => {
                let channel = channel(&token)?;
                let former = identity_arg(&former, "former identity")?;
                let proof = self
                    .core()
                    .node
                    .rotation_proof(&self.me, &channel, &former, now())
                    .map_err(super::node_error)?;
                result(api::RotationOffer {
                    rotation: text::rotation(&proof),
                })
            }
            Request::ChannelRotate {
                channel,
                rotation,
                idem,
            } => self.write(&channel, idem.as_deref(), |node, me, id, key, at| {
                let proof = text::parse_rotation(&rotation)
                    .ok_or_else(|| api::Error::argument("rotation token"))?;
                node.rotate_identity(me, id, proof, key, at)
                    .map_err(super::node_error)
            }),
            _ => unreachable!("rotation request"),
        }
    }
}
