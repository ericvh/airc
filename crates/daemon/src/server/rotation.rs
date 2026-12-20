//! Group rotation operations for local clients.

use serde_json::Value;

use super::{Shared, api, channel, identity_arg, now, result, text};

impl Shared {
    pub(super) fn handle_identity_rotation_proof(
        &self,
        api::op::IdentityRotationProof {
            channel: token,
            former,
        }: api::op::IdentityRotationProof,
    ) -> Result<Value, api::Error> {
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

    pub(super) fn handle_channel_rotate(
        &self,
        api::op::ChannelRotate {
            channel,
            rotation,
            idem,
        }: api::op::ChannelRotate,
    ) -> Result<Value, api::Error> {
        self.write(&channel, idem.as_deref(), |node, me, id, key, at| {
            let proof = text::parse_rotation(&rotation)
                .ok_or_else(|| api::Error::argument("rotation token"))?;
            node.rotate_identity(me, id, proof, key, at)
                .map_err(super::node_error)
        })
    }
}
