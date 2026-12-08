//! Attachment operations for local clients.

use airc_node::{AttachmentUpload, Error};
use airc_proto::{BlobRef, Content, limits};
use serde_json::Value;
use tokio::time::Instant;

use super::waiting::{self, Wait};
use super::{Request, Shared, api, channel, idem, message, now, result, text};

pub(super) fn reference_out(reference: &BlobRef) -> api::AttachmentRef {
    api::AttachmentRef {
        blob: text::blob(&reference.hash),
        size: reference.size,
        media_type: reference.media_type.clone(),
        name: reference.name.clone(),
    }
}

impl Shared {
    pub(super) async fn handle_attachment(&self, request: Request) -> Result<Value, api::Error> {
        match request {
            Request::MessageAttach {
                channel: token,
                sub,
                text,
                reply_to,
                data,
                media_type,
                name,
                idem: key,
            } => {
                if data.len() > limits::MAX_BLOB_BYTES * 2 {
                    return Err(api::Error::argument("attachment size"));
                }
                let channel = channel(&token)?;
                let sub = sub.as_deref().map(message).transpose()?;
                let reply_to = reply_to.as_deref().map(message).transpose()?;
                let bytes = text::unhex(&data).ok_or_else(|| api::Error::argument("attachment"))?;
                let id = self.core().node.attach(
                    &self.me,
                    &channel,
                    AttachmentUpload {
                        sub: sub.as_ref(),
                        reply_to,
                        content: Content::text(text),
                        bytes: &bytes,
                        media_type: media_type.unwrap_or_else(|| "application/octet-stream".into()),
                        name,
                        idem: idem(key.as_deref())?,
                    },
                    now(),
                )?;
                Self::written(&id, &channel)
            }
            Request::AttachmentGet {
                channel: token,
                message: target,
                blob,
                wait_ms,
            } => {
                let channel = channel(&token)?;
                let message = message(&target)?;
                let hash = text::parse_blob(&blob)
                    .ok_or_else(|| api::Error::argument("attachment token"))?;
                let deadline = waiting::deadline(wait_ms.unwrap_or(api::DEFAULT_FETCH_WAIT_MS));
                waiting::until(self.changed.subscribe(), || {
                    let attachment = self
                        .core()
                        .node
                        .attachment(&self.me, &channel, &message, &hash);
                    match attachment {
                        Ok(attachment) => result(api::AttachmentData {
                            attachment: reference_out(&attachment.reference),
                            data: text::hex(&attachment.bytes),
                        })
                        .map(Wait::Ready),
                        Err(Error::NotSynced) if Instant::now() < deadline => {
                            Ok(Wait::Until(deadline))
                        }
                        Err(error) => Err(error.into()),
                    }
                })
                .await
            }
            _ => unreachable!("attachment request"),
        }
    }
}
