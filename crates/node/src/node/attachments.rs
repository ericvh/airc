//! Attaching and reading content-addressed files.

use airc_crypto::{Digest, PublicKey, Suite};
use airc_proto::{BlobChunk, BlobRef, Body, Chain, ChannelId, Content, IdemKey, MsgId, limits};

use super::{Error, Node, Reader};

/// The decrypted contents of a referenced attachment.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Attachment {
    /// Metadata signed in the message.
    pub reference: BlobRef,
    /// Bytes verified against the signed length and digest.
    pub bytes: Vec<u8>,
}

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

pub(crate) fn attachment_digest(suite: &dyn Suite, bytes: &[u8]) -> Digest {
    suite.hash(&[b"airc/attachment/v1", bytes])
}

impl Node {
    /// Publishes encrypted attachment pieces and then the referring message.
    /// Repeating an upload with the same key returns the original message.
    pub fn attach(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        mut upload: AttachmentUpload<'_>,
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
        let registry = self.registry.clone();
        let suite = registry.get(channel.suite())?;
        let hash = attachment_digest(suite, upload.bytes);
        let mut reference = BlobRef {
            hash: hash.clone(),
            size: upload.bytes.len() as u64,
            media_type: upload.media_type,
            name: upload.name,
            pieces: Vec::with_capacity(upload.bytes.len().div_ceil(limits::BLOB_CHUNK_BYTES)),
        };
        upload.content.validate(channel.suite())?;
        reference.validate_metadata(channel.suite())?;
        let epoch = self
            .replica(channel)?
            .epoch_for(me, Chain::Content)
            .ok_or(Error::NoKey)?
            .0;
        for (index, bytes) in upload.bytes.chunks(limits::BLOB_CHUNK_BYTES).enumerate() {
            let index = u16::try_from(index).expect("bounded attachment size");
            let input = airc_proto::encode(&(&epoch, upload.sub, upload.idem, &hash, index))?;
            let chunk_id = suite.hash(&[b"airc/attachment-piece-retry/v1", &input]);
            let retry = chunk_id
                .bytes
                .first_chunk::<16>()
                .ok_or(airc_proto::Error::Invalid(
                    "suite hash is too short for attachment retry keys",
                ))?;
            let piece = self.author_in(
                me,
                channel,
                upload.sub,
                Body::BlobChunk(BlobChunk {
                    hash: hash.clone(),
                    upload: upload.idem,
                    index,
                    bytes: bytes.to_vec(),
                }),
                Some(IdemKey(*retry)),
                now_ms,
            )?;
            reference.pieces.push(piece);
        }
        upload.content.attachments.push(reference);
        self.author_in(
            me,
            channel,
            upload.sub,
            Body::Chat {
                content: upload.content,
                reply_to: upload.reply_to,
            },
            Some(upload.idem),
            now_ms,
        )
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
        let local = self.locals.get(me).ok_or(Error::UnknownIdentity)?;
        let reader = Reader {
            identity: me,
            owner: &local.owner,
            agent: local.agent,
        };
        self.channels
            .get_mut(channel)
            .ok_or(Error::UnknownChannel)?
            .attachment(reader, message, hash, &self.registry)
    }
}
