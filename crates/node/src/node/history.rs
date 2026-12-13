//! Fetching older content without changing a stream or its retention.

use airc_crypto::PublicKey;
use airc_net::PeerId;
use airc_proto::{ChannelId, Envelope, MsgId, Signed, Verified, Wire};

use super::bounded::make_room;
use super::{Error, Node};

const MAX_HISTORY_FETCHES: usize = 32;
const FETCH_LIFETIME_MS: u64 = 5 * 60 * 1_000;

pub(super) struct Fetch {
    until: u64,
    envelope: Option<Verified>,
}

impl Node {
    /// Requests an older entry from a peer. Replies expire from the temporary cache.
    pub fn fetch_history(
        &mut self,
        peer: &PeerId,
        channel: &ChannelId,
        message: &MsgId,
        now_ms: u64,
    ) -> crate::Result<()> {
        if !self.replica(channel)?.archive_allows(message) {
            return Err(Error::UnknownMessage);
        }
        if self.mailbox || message.0.suite != channel.suite() {
            return Err(airc_proto::Error::Invalid("invalid history request").into());
        }
        self.history.retain(|_, fetch| fetch.until > now_ms);
        let key = (channel.clone(), message.clone());
        let finished = |fetch: &Fetch| fetch.envelope.is_some().then_some(fetch.until);
        if !make_room(&mut self.history, &key, MAX_HISTORY_FETCHES, finished) {
            return Err(airc_proto::Error::Invalid("too many pending history requests").into());
        }
        self.history.entry(key).or_insert(Fetch {
            until: now_ms.saturating_add(FETCH_LIFETIME_MS),
            envelope: None,
        });
        self.emit(
            peer,
            &Wire::Fetch {
                channel: channel.clone(),
                message: message.clone(),
            },
        )
    }

    /// Removes an unanswered request so a timed-out caller frees its slot.
    pub fn cancel_history(&mut self, channel: &ChannelId, message: &MsgId) {
        let key = (channel.clone(), message.clone());
        if self
            .history
            .get(&key)
            .is_some_and(|fetch| fetch.envelope.is_none())
        {
            self.history.remove(&key);
        }
    }

    /// Reads an entry already held or returned by a peer after a history request.
    /// Its position is zero because it does not advance a read cursor.
    pub fn history_entry(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        message: &MsgId,
        now_ms: u64,
    ) -> crate::Result<Option<crate::Item>> {
        self.require_not_deleted(channel)?;
        let local = self.locals.get(me).ok_or(Error::UnknownIdentity)?;
        let replica = self
            .channels
            .get_mut(channel)
            .ok_or(Error::UnknownChannel)?;
        let fetched = replica
            .entry(message)
            .filter(|entry| entry.is_signed())
            .and_then(|_| replica.full_envelope(message))
            .map(|envelope| Verified {
                id: message.clone(),
                envelope: envelope.into_owned(),
            })
            .or_else(|| {
                let fetch = self.history.get(&(channel.clone(), message.clone()))?;
                (fetch.until > now_ms)
                    .then_some(fetch.envelope.as_ref()?)
                    .cloned()
            });
        Ok(fetched.and_then(|fetched| replica.history(local.reader(me), fetched, &self.registry)))
    }

    pub(super) fn on_fetch(
        &mut self,
        from: &PeerId,
        channel: &ChannelId,
        message: &MsgId,
        now_ms: u64,
    ) -> crate::Result<()> {
        if !self.mailbox_tracks(channel) {
            return Ok(());
        }
        if self.require_not_deleted(channel).is_err()
            || !self.archived_peer_ready(from, channel, now_ms)
        {
            self.offer_lifecycle(from, channel, now_ms);
            return Ok(());
        }
        let Some(replica) = self.channels.get_mut(channel) else {
            return Ok(());
        };
        if self.mailbox
            && !replica.allows_authenticated_mailbox(
                self.transport,
                &self.peer.0,
                self.mailbox_key.as_ref(),
            )
        {
            return Ok(());
        }
        let allowed = super::sync::peer_signers(&self.peers, from, now_ms)
            .any(|reader| replica.sent_to(reader, message));
        if allowed
            && replica.is_valid(message)
            && let Some(signed) = replica.signed(message)
        {
            self.emit(from, &Wire::History(signed))?;
        }
        Ok(())
    }

    pub(super) fn on_history(&mut self, signed: Signed<Envelope>, now_ms: u64) {
        let Ok(verified) = Envelope::open(&signed, &self.registry) else {
            return;
        };
        let key = (verified.envelope.channel.clone(), verified.id.clone());
        if self
            .channels
            .get(&key.0)
            .is_some_and(|replica| !replica.archive_allows(&key.1))
        {
            return;
        }
        if let Some(fetch) = self.history.get_mut(&key)
            && fetch.until > now_ms
        {
            fetch.envelope = Some(verified);
        }
    }
}
