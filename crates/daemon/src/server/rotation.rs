//! Group rotation operations for local clients.

use serde_json::Value;

use super::{Request, Shared, api, channel, idem, now, result, text};

impl Shared {
    pub(super) fn handle_rotation(&self, request: Request) -> Result<Value, api::Error> {
        match request {
            Request::IdentityRotationProof {
                channel: token,
                former,
            } => {
                let channel = channel(&token)?;
                let former = text::parse_identity(&former)
                    .ok_or_else(|| api::Error::argument("former identity"))?;
                let proof = self
                    .core()
                    .node
                    .rotation_proof(&self.me, &channel, &former, now())?;
                result(api::RotationOffer {
                    rotation: text::rotation(&proof),
                })
            }
            Request::ChannelRotate {
                channel: token,
                rotation,
                idem: key,
            } => {
                let channel = channel(&token)?;
                let proof = text::parse_rotation(&rotation)
                    .ok_or_else(|| api::Error::argument("rotation token"))?;
                let id = self.core().node.rotate_identity(
                    &self.me,
                    &channel,
                    proof,
                    idem(key.as_deref())?,
                    now(),
                )?;
                Self::written(&id, &channel)
            }
            _ => unreachable!("rotation request"),
        }
    }
}
