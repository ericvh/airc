//! Attaching and reading content-addressed files.

use airc_crypto::{Digest, PublicKey};
use airc_proto::{
    BlobChunk, BlobRef, Body, Chain, ChannelId, Content, IdemKey, MsgId, attachment_digest, limits,
};

use super::authoring::{ATTACHMENT_PIECE_DOMAIN, derived_idem};
use super::{Error, Node};
pub use crate::channel::Attachment;

/// One file and the message that files it in a stream.
pub struct AttachmentUpload<'a> {
    /// Sub-channel announcement ID. None selects the main stream.
    pub sub: Option<&'a MsgId>,
    /// Optional message answered by the enclosing chat entry.
    pub reply_to: Option<MsgId>,
    /// The text and mentions of the message.
    pub content: Content,
    /// Raw file contents.
    pub bytes: &'a [u8],
    /// IANA media type supplied by the caller.
    pub media_type: String,
    /// Display name supplied by the caller.
    pub name: Option<String>,
    /// Retry key of the whole operation.
    pub idem: IdemKey,
}

impl Node {
    /// Publishes encrypted attachment pieces and then the referring message.
    /// Repeating an upload with the same key returns the original message.
    pub fn attach(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        upload: AttachmentUpload<'_>,
        now_ms: u64,
    ) -> crate::Result<MsgId> {
        if let Some(existing) = self.existing(me, channel, Some(upload.idem))? {
            return Ok(existing);
        }
        if upload.bytes.len() > limits::MAX_BLOB_BYTES
            || !upload.content.attachments.is_empty()
            || upload
                .reply_to
                .as_ref()
                .is_some_and(|parent| parent.0.suite != channel.suite())
        {
            return Err(airc_proto::Error::Invalid("invalid attachment upload").into());
        }
        upload.content.validate(channel.suite())?;
        let reference = self.publish_pieces(
            me,
            channel,
            upload.sub,
            upload.idem,
            (upload.bytes, upload.media_type, upload.name),
            now_ms,
        )?;
        let mut content = upload.content;
        content.attachments.push(reference);
        self.author_in(
            me,
            channel,
            upload.sub,
            Body::Chat {
                content,
                reply_to: upload.reply_to,
            },
            Some(upload.idem),
            now_ms,
        )
    }

    /// Encrypts `bytes` as attachment pieces of `me` in `channel`, under
    /// the retry key `upload` of the whole upload, and returns the
    /// reference a chat message files them with, with the given media type
    /// and display name.
    pub(super) fn publish_pieces(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        sub: Option<&MsgId>,
        upload: IdemKey,
        (bytes, media_type, name): (&[u8], String, Option<String>),
        now_ms: u64,
    ) -> crate::Result<BlobRef> {
        let registry = self.registry.clone();
        let suite = registry.get(channel.suite())?;
        let hash = attachment_digest(suite, bytes);
        let mut reference = BlobRef {
            hash: hash.clone(),
            size: bytes.len() as u64,
            media_type,
            name,
            pieces: Vec::with_capacity(bytes.len().div_ceil(limits::BLOB_CHUNK_BYTES)),
        };
        reference.validate_metadata(channel.suite())?;
        let epoch = self
            .replica(channel)?
            .epoch_for(me, Chain::Content)
            .ok_or(Error::NoKey)?
            .0;
        for (index, piece) in bytes.chunks(limits::BLOB_CHUNK_BYTES).enumerate() {
            let index = u16::try_from(index).expect("bounded attachment size");
            let input = airc_proto::encode(&(&epoch, sub, upload, &hash, index))?;
            let retry = derived_idem(
                &self.registry,
                channel.suite(),
                &[ATTACHMENT_PIECE_DOMAIN, &input],
            )?;
            let piece = self.author_in(
                me,
                channel,
                sub,
                Body::BlobChunk(BlobChunk {
                    hash: hash.clone(),
                    upload,
                    index,
                    bytes: piece.to_vec(),
                }),
                Some(retry),
                now_ms,
            )?;
            reference.pieces.push(piece);
        }
        Ok(reference)
    }

    /// Reads an attachment from a local replica using the content keys of
    /// the local identity. The full attachment must have synced.
    pub fn attachment(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        message: &MsgId,
        hash: &Digest,
    ) -> crate::Result<Attachment> {
        let (reader, replica, registry) = self.reading(me, channel)?;
        replica.attachment(reader, message, hash, registry)
    }
    /// Recovers the bytes of a locally authored message excluded by an archive.
    pub fn archive_excluded_attachment(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        message: &MsgId,
        hash: &airc_crypto::Digest,
    ) -> crate::Result<crate::Attachment> {
        let (reader, replica, registry) = self.reading(me, channel)?;
        replica.excluded_attachment(reader.identity, message, hash, registry)
    }
}
