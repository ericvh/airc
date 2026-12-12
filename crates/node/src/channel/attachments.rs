//! Attachment resolution within one replica.

use airc_crypto::{Digest, PublicKey, Registry};
use airc_proto::{BlobRef, Body, Envelope, MsgId, attachment_digest, limits};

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

#[derive(Clone, Copy, PartialEq, Eq)]
enum AttachmentAccess {
    Stream,
    Resend,
    ArchiveRecovery,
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
        let (_, kind) = self.principal_for(&envelope, message);
        self.visible_hops(&reader, &envelope, &body, kind, registry)
            .ok_or(Error::UnknownAttachment)?;
        let bytes = self.assemble(
            reader.identity,
            &envelope,
            &reference,
            AttachmentAccess::Stream,
            registry,
        )?;
        Ok(Attachment { reference, bytes })
    }

    /// The bytes of attachment `reference` of chat message `message`, which
    /// `author` wrote, for a resend: the pieces must be `author`'s, and need
    /// not be valid, since a closed source holds pending messages and their
    /// pieces outside its boundary. The bytes are verified against the
    /// signed length and digest.
    pub(crate) fn own_attachment(
        &mut self,
        author: &PublicKey,
        message: &MsgId,
        reference: &BlobRef,
        registry: &Registry,
    ) -> crate::Result<Vec<u8>> {
        let envelope = self
            .entries
            .get(message)
            .ok_or(Error::UnknownAttachment)?
            .envelope
            .clone();
        if envelope.author != *author {
            return Err(Error::UnknownAttachment);
        }
        self.assemble(
            author,
            &envelope,
            reference,
            AttachmentAccess::Resend,
            registry,
        )
    }

    pub(crate) fn excluded_attachment(
        &mut self,
        author: &PublicKey,
        message: &MsgId,
        hash: &Digest,
        registry: &Registry,
    ) -> crate::Result<Attachment> {
        let (envelope, body) = self
            .own_excluded_body(author, message, registry)
            .ok_or(Error::UnknownAttachment)?;
        let reference = body
            .content()
            .and_then(|content| content.attachments.iter().find(|item| &item.hash == hash))
            .ok_or(Error::UnknownAttachment)?
            .clone();
        let bytes = self.assemble(
            author,
            &envelope,
            &reference,
            AttachmentAccess::ArchiveRecovery,
            registry,
        )?;
        Ok(Attachment { reference, bytes })
    }

    /// Reads and verifies the pieces of `reference`. Ordinary reads require
    /// valid pieces. Recovery reads have already verified the local author.
    fn assemble(
        &mut self,
        reader: &PublicKey,
        envelope: &Envelope,
        reference: &BlobRef,
        access: AttachmentAccess,
        registry: &Registry,
    ) -> crate::Result<Vec<u8>> {
        let hash = &reference.hash;
        let upload = envelope.idem.ok_or(Error::UnknownAttachment)?;
        let Some(sealed) = envelope.body.sealed() else {
            return Err(Error::UnknownAttachment);
        };
        let size = usize::try_from(reference.size).map_err(|_| Error::UnknownAttachment)?;
        if size > limits::MAX_BLOB_BYTES {
            return Err(Error::UnknownAttachment);
        }
        // A waiting reader retries on each arrival. Blob chunks deliberately
        // bypass the plaintext cache. Check the entire reference before
        // allocating the file or opening the same prefix again.
        for id in &reference.pieces {
            let entry = self.entries.get(id).ok_or(Error::NotSynced)?;
            let piece = &entry.envelope;
            if !entry.holds_body()
                || piece.author != envelope.author
                || piece.seq >= envelope.seq
                || piece.sub != envelope.sub
                || piece.body.sealed().is_none_or(|s| s.epoch != sealed.epoch)
                || (access == AttachmentAccess::Stream && !self.is_valid(id))
            {
                return Err(Error::UnknownAttachment);
            }
        }
        let mut bytes = Vec::with_capacity(size);
        for (index, id) in reference.pieces.iter().enumerate() {
            let body = if access == AttachmentAccess::ArchiveRecovery {
                self.held_body(reader, id, registry)
            } else {
                self.body_for(reader, id, registry)
            };
            let Some(Body::BlobChunk(chunk)) = body else {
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
        Ok(bytes)
    }
}
