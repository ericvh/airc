//! Attachment resolution within one replica.

use airc_crypto::{Digest, Registry};
use airc_proto::{BlobRef, Body, MsgId, attachment_digest, limits};

use super::{Channel, Reader};
use crate::Error;

/// The decrypted contents of a referenced attachment.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Attachment {
    /// Metadata signed in the message.
    pub reference: BlobRef,
    /// Bytes verified against the signed length and digest.
    pub bytes: Vec<u8>,
}

impl Channel {
    pub(crate) fn attachment(
        &mut self,
        reader: Reader<'_>,
        message: &MsgId,
        hash: &Digest,
        registry: &Registry,
    ) -> crate::Result<Attachment> {
        if !self.is_valid(message) {
            return Err(Error::UnknownAttachment);
        }
        let body = self
            .body_for(reader.identity, message, registry)
            .ok_or(Error::UnknownAttachment)?;
        let reference = body
            .content()
            .and_then(|content| {
                content
                    .attachments
                    .iter()
                    .find(|reference| &reference.hash == hash)
            })
            .ok_or(Error::UnknownAttachment)?
            .clone();
        let envelope = self.entries[message].envelope.clone();
        let (_, kind) = self.principal_for(envelope.clone(), message);
        self.visible_hops(&reader, &envelope, &body, kind, registry)
            .ok_or(Error::UnknownAttachment)?;
        let upload = envelope.idem.ok_or(Error::UnknownAttachment)?;
        let Body::Sealed(sealed) = &envelope.body else {
            return Err(Error::UnknownAttachment);
        };
        let size = usize::try_from(reference.size).map_err(|_| Error::UnknownAttachment)?;
        if size > limits::MAX_BLOB_BYTES {
            return Err(Error::UnknownAttachment);
        }
        let mut bytes = Vec::with_capacity(size);
        for (index, id) in reference.pieces.iter().enumerate() {
            let piece = &self.entries.get(id).ok_or(Error::NotSynced)?.envelope;
            if piece.author != envelope.author
                || piece.seq >= envelope.seq
                || piece.sub != envelope.sub
                || !matches!(&piece.body, Body::Sealed(s) if s.epoch == sealed.epoch)
                || !self.is_valid(id)
            {
                return Err(Error::UnknownAttachment);
            }
            let Some(Body::BlobChunk(chunk)) = self.body_for(reader.identity, id, registry) else {
                return Err(Error::UnknownAttachment);
            };
            let remaining = size - bytes.len();
            if chunk.hash != *hash
                || chunk.upload != upload
                || usize::from(chunk.index) != index
                || chunk.bytes.len() != remaining.min(limits::BLOB_CHUNK_BYTES)
            {
                return Err(Error::UnknownAttachment);
            }
            bytes.extend(chunk.bytes);
        }
        let suite = registry.get(self.id.suite())?;
        if bytes.len() != size || attachment_digest(suite, &bytes) != *hash {
            return Err(Error::UnknownAttachment);
        }
        Ok(Attachment { reference, bytes })
    }
}
