//! What a client needs to show a closed source and its successor as one
//! conversation: entries of a local identity left outside the boundary,
//! and their resend in the successor.

use airc_crypto::PublicKey;
use airc_proto::{Body, ChannelId, MsgId};

use super::authoring::derived_idem;
use super::{Item, Node};

const RESEND_CONTEXT: &[u8] = b"airc pending resend v1";

impl Node {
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
            let arrived_ms = entry.arrived_ms;
            let (owner, kind) = replica.principal(&id).unwrap_or_else(|| (me.clone(), None));
            items.push(Item {
                position: 0,
                hops: envelope.hops,
                id,
                envelope,
                arrived_ms,
                body,
                owner,
                kind,
                addressed: false,
                revision: crate::Revision::default(),
            });
        }
        Ok(items)
    }

    /// Writes the text and mentions of pending resend `message` of `me` in
    /// the undisputed successor of `source`, with a retry key derived from
    /// the original's ID: a repeated resend writes once. Returns the
    /// successor and the new entry's ID.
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
        let item = self
            .pending_resends(me, source)?
            .into_iter()
            .find(|item| item.id == *message)
            .ok_or(crate::Error::UnknownMessage)?;
        let Body::Chat { content, .. } = item.body else {
            return Err(crate::Error::UnknownMessage);
        };
        let key = derived_idem(
            &self.registry,
            successor.suite(),
            &[RESEND_CONTEXT, &message.0.bytes],
        )?;
        let body = Body::Chat {
            content,
            reply_to: None,
        };
        let written = self.author_in(me, &successor, None, body, Some(key), now_ms)?;
        Ok((successor, written))
    }
}
