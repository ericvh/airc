//! What a client needs to show a closed source and its successor as one
//! conversation: entries of a local identity left outside the boundary,
//! and their resend in the successor.

use airc_crypto::PublicKey;
use airc_proto::{Body, Chain, ChannelId, MsgId};

use super::authoring::{DraftKind, RESEND_CONTEXT, derived_idem};
use super::{Item, Node};

impl Node {
    /// Returns excluded entries to their local author for manual recovery.
    /// Their positions are zero because they are in no shared stream.
    pub fn archive_excluded(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
    ) -> crate::Result<Vec<Item>> {
        if !self.locals.contains_key(me) {
            return Err(crate::Error::UnknownIdentity);
        }
        let registry = self.registry.clone();
        let replica = self.replica(channel)?;
        let mut items = Vec::new();
        for id in replica.archive_exclusions(me) {
            if let Some((envelope, body)) = replica.own_excluded_body(me, &id, &registry)
                && !matches!(body, Body::BlobChunk(_))
            {
                items.push(replica.item(id, envelope, body, false, None));
            }
        }
        Ok(items)
    }

    /// The chat entries of `me` that `source` holds outside an applied
    /// cutover's boundary: written by a node that had not learned the
    /// cutover, stored, and not valid. Their position is 0: they are in no
    /// stream. Empty for a channel no cutover closed.
    pub fn pending_resends(
        &mut self,
        me: &PublicKey,
        source: &ChannelId,
    ) -> crate::Result<Vec<Item>> {
        if !self.locals.contains_key(me) {
            return Err(crate::Error::UnknownIdentity);
        }
        let registry = self.registry.clone();
        let replica = self
            .channels
            .get_mut(source)
            .ok_or(crate::Error::UnknownChannel)?;
        let mut items = Vec::new();
        for id in replica.outside_entries(me) {
            let Some(body @ Body::Chat { .. }) = replica.body_for(me, &id, &registry) else {
                continue;
            };
            let Some(entry) = replica.entry(&id) else {
                continue;
            };
            let envelope = entry.envelope.clone();
            items.push(replica.item(id, envelope, body, false, None));
        }
        Ok(items)
    }

    /// Writes pending resend `message` of `me` in the undisputed successor
    /// of `source`: its text and mentions, and each attachment, whose
    /// pieces are read from `source`, verified against the signed length
    /// and digest, and published again in the successor. The resent message
    /// refers to the new pieces. The retry keys derive from the original's
    /// ID: a repeated resend writes once. Fails with
    /// [`crate::Error::MissingAttachment`], writing nothing, when an
    /// attachment's pieces are not all held. Returns the successor and the
    /// new entry's ID.
    pub fn resend(
        &mut self,
        me: &PublicKey,
        source: &ChannelId,
        message: &MsgId,
        now_ms: u64,
    ) -> crate::Result<(ChannelId, MsgId)> {
        let successor = match self.succession(source) {
            Some(succession) if !succession.disputed => succession.successor,
            Some(_) => return Err(crate::Error::SuccessionDisputed),
            None => return Err(crate::Error::UnknownMessage),
        };
        let key = derived_idem(
            &self.registry,
            successor.suite(),
            &[RESEND_CONTEXT, &message.0.bytes],
        )?;
        if let Some(existing) = self.existing(me, &successor, Some(key))? {
            return Ok((successor, existing));
        }
        let item = self
            .pending_resends(me, source)?
            .into_iter()
            .find(|item| item.id == *message)
            .ok_or(crate::Error::UnknownMessage)?;
        let Body::Chat { mut content, .. } = item.body else {
            return Err(crate::Error::UnknownMessage);
        };
        // Every file is read, and what can refuse a write is checked, before
        // the first piece is written: the resend writes all of it or none.
        let registry = self.registry.clone();
        let replica = self
            .channels
            .get_mut(source)
            .ok_or(crate::Error::UnknownChannel)?;
        let count = content.attachments.len();
        let files = std::mem::take(&mut content.attachments)
            .into_iter()
            .enumerate()
            .map(|(index, reference)| {
                let bytes = replica
                    .own_attachment(me, message, &reference, &registry)
                    .map_err(|_| {
                        crate::Error::MissingAttachment(format!(
                            "attachment {} of {count}, {} bytes",
                            index + 1,
                            reference.size
                        ))
                    })?;
                Ok((reference, bytes))
            })
            .collect::<crate::Result<Vec<_>>>()?;
        self.draft(me, &successor, DraftKind::Next)?;
        self.replica(&successor)?
            .epoch_for(me, Chain::Content)
            .ok_or(crate::Error::NoKey)?;
        content.validate(successor.suite())?;
        let suite = registry.get(successor.suite())?;
        for (reference, bytes) in &files {
            airc_proto::BlobRef {
                hash: airc_proto::attachment_digest(suite, bytes),
                pieces: Vec::new(),
                ..reference.clone()
            }
            .validate_metadata(successor.suite())?;
        }
        // A reader checks that each piece names the chat's retry key as its
        // upload; the digest tells the files of one message apart.
        for (reference, bytes) in files {
            let published = self.publish_pieces(
                me,
                &successor,
                None,
                key,
                (&bytes, reference.media_type, reference.name),
                now_ms,
            )?;
            content.attachments.push(published);
        }
        let body = Body::Chat {
            content,
            reply_to: None,
        };
        let written = self.author_in(me, &successor, None, body, Some(key), now_ms)?;
        Ok((successor, written))
    }
}
