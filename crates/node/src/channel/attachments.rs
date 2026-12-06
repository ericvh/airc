//! Attachment resolution within one replica and reader's view.

use airc_crypto::{Digest, Registry};
use airc_proto::{Body, MsgId, limits};

use super::{Channel, Reader};
use crate::node::{Attachment, Error, attachment_digest};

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
        let mut pieces = vec![None; size.div_ceil(limits::BLOB_CHUNK_BYTES)];
        let candidates = self
            .views
            .get(reader.identity)
            .and_then(|view| view.blobs.get(&(hash.clone(), upload)))
            .cloned()
            .unwrap_or_default();
        for id in candidates {
            let piece = &self.entries[&id].envelope;
            if piece.author != envelope.author
                || piece.seq >= envelope.seq
                || piece.sub != envelope.sub
                || !matches!(&piece.body, Body::Sealed(s) if s.epoch == sealed.epoch)
                || !self.is_valid(&id)
            {
                continue;
            }
            let Some(Body::BlobChunk(chunk)) = self.body_for(reader.identity, &id, registry) else {
                continue;
            };
            let index = usize::from(chunk.index);
            if let Some(slot) = pieces.get_mut(index) {
                let remaining = size - index * limits::BLOB_CHUNK_BYTES;
                if chunk.bytes.len() == remaining.min(limits::BLOB_CHUNK_BYTES) {
                    slot.get_or_insert(chunk.bytes);
                }
            }
        }
        let mut bytes = Vec::with_capacity(size);
        for piece in pieces {
            bytes.extend(piece.ok_or(Error::NotSynced)?);
        }
        let suite = registry.get(self.id.suite())?;
        if attachment_digest(suite, &bytes) != *hash {
            return Err(Error::UnknownAttachment);
        }
        Ok(Attachment { reference, bytes })
    }
}
