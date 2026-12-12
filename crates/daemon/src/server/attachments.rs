//! Attachment operations for local clients.

use airc_node::{AttachmentUpload, Error};
use airc_proto::{Content, limits};
use tokio::time::Instant;

use super::waiting::{self, Wait};
use super::{Answer, Request, Shared, api, channel, encoded, message, optional_message, text};

pub(super) use airc_api::presentation::attachment as reference_out;

impl Shared {
    pub(super) async fn handle_attachment(&self, request: Request) -> Result<Answer, api::Error> {
        match request {
            Request::MessageAttach {
                channel,
                sub,
                text,
                reply_to,
                data,
                media_type,
                name,
                idem,
            } => {
                if data.len() > limits::MAX_BLOB_BYTES * 2 {
                    return Err(api::Error::argument("attachment size"));
                }
                // Decode outside the node lock. Report malformed data in
                // the same order as before, after channel and reply checks.
                let bytes = text::unhex(&data);
                drop(data);
                self.write(&channel, idem.as_deref(), |node, me, id, key, at| {
                    let sub = optional_message(sub.as_deref())?;
                    let reply_to = optional_message(reply_to.as_deref())?;
                    let bytes = bytes.ok_or_else(|| api::Error::argument("attachment"))?;
                    let upload = AttachmentUpload {
                        sub: sub.as_ref(),
                        reply_to,
                        content: Content::text(text),
                        bytes: &bytes,
                        media_type: media_type.unwrap_or_else(|| "application/octet-stream".into()),
                        name,
                        idem: key,
                    };
                    node.attach(me, id, upload, at).map_err(super::node_error)
                })
                .map(Answer::from)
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
                        Ok(attachment) => encoded(&api::AttachmentData {
                            attachment: reference_out(&attachment.reference),
                            data: text::hex(&attachment.bytes),
                        })
                        .map(Wait::Ready),
                        Err(Error::NotSynced) if Instant::now() < deadline => {
                            Ok(Wait::Until(deadline))
                        }
                        Err(error) => Err(super::node_error(error)),
                    }
                })
                .await
            }
            _ => unreachable!("attachment request"),
        }
    }
}
