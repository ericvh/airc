//! Epoch creation and recovery for a node's channels.

use std::collections::BTreeMap;

use airc_crypto::{KemPublicKey, PublicKey};
use airc_proto::{
    AclOp, Body, Chain, ChannelId, EpochKeys, KeyBundle, KeyUpdate, MsgId, Role, Slot, Wrap,
};

use super::{DraftKind, Error, Node};
use crate::acl::Member;

/// Earlier epoch keys carried by one entry. Further ones follow in
/// entries of their own, so that the number of epochs a channel has had
/// does not bound what a new member can be given.
pub(super) const KEYS_PER_ENTRY: usize = 128;

/// How long an admin other than the first waits before creating a missing
/// key epoch itself.
const REKEY_DELAY_MS: u64 = 5_000;

/// Time between two answers to key requests of one member.
const KEY_REQUEST_INTERVAL_MS: u64 = 60_000;

pub(super) enum KeyUpdateKind {
    NewEpoch,
    EarlierOnly,
}

pub(super) struct Recipient {
    pub(super) identity: PublicKey,
    pub(super) kem_key: KemPublicKey,
    pub(super) earlier: Vec<(MsgId, EpochKeys)>,
}

impl Recipient {
    pub(super) fn new(identity: PublicKey, kem_key: KemPublicKey) -> Self {
        Self {
            identity,
            kem_key,
            earlier: Vec::new(),
        }
    }
}

/// Every member as a recipient of a new epoch only.
/// The local operator or admin that answers for `members`, and whether it
/// is the first by key order, which acts without waiting.
fn local_responder<T>(
    members: &BTreeMap<PublicKey, Member>,
    locals: &BTreeMap<PublicKey, T>,
) -> Option<(PublicKey, bool)> {
    let mut responders = members
        .iter()
        .filter(|(_, member)| member.role >= Role::Operator)
        .map(|(identity, _)| identity)
        .peekable();
    let first = responders.peek().copied().cloned();
    let me = responders.find(|responder| locals.contains_key(*responder))?;
    Some((me.clone(), first.as_ref() == Some(me)))
}

pub(super) fn recipients_of(members: &BTreeMap<PublicKey, Member>) -> Vec<Recipient> {
    members
        .iter()
        .map(|(identity, member)| Recipient::new(identity.clone(), member.kem_key.clone()))
        .collect()
}

#[derive(Default)]
pub(super) struct KeyRecovery {
    /// When each channel was first seen without a usable key epoch.
    keyless_since: BTreeMap<ChannelId, u64>,
    /// When each open key request was first seen.
    requested_since: BTreeMap<(ChannelId, MsgId), u64>,
    /// When each member's key request was last answered.
    answered_at: BTreeMap<(ChannelId, PublicKey), u64>,
    /// When each local identity last wrote a key request by itself.
    requested_at: BTreeMap<(ChannelId, PublicKey), u64>,
}

impl KeyRecovery {
    pub(super) fn discard_channel(&mut self, channel: &ChannelId) {
        self.keyless_since.remove(channel);
        self.requested_since.retain(|(id, _), _| id != channel);
        self.answered_at.retain(|(id, _), _| id != channel);
        self.requested_at.retain(|(id, _), _| id != channel);
    }
}

impl Node {
    /// Creates the key of a direct channel unless `me` holds one. Without
    /// `to_kem` the key of `to` is read from a group channel both are in.
    pub(super) fn direct_key(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        to: &PublicKey,
        to_kem: Option<&KemPublicKey>,
        now_ms: u64,
    ) -> crate::Result<()> {
        if self
            .replica(channel)?
            .epoch_for(me, Chain::Content)
            .is_some()
        {
            return Ok(());
        }
        self.require_current_direct_parties(me, to)?;
        let to_kem = match to_kem {
            Some(key) => key.clone(),
            None => self.kem_of(to).ok_or(Error::UnconfirmedKey)?,
        };
        let recipients = vec![
            Recipient::new(me.clone(), self.kem_key(me)?),
            Recipient::new(to.clone(), to_kem),
        ];
        self.write_rekey(me, channel, KeyUpdateKind::NewEpoch, now_ms, |_, _| {
            Ok(recipients)
        })?;
        Ok(())
    }

    /// Delivers earlier epoch keys to member `to`, [`KEYS_PER_ENTRY`] per
    /// entry.
    pub(super) fn deliver(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        to: &PublicKey,
        kem_key: &KemPublicKey,
        keys: Vec<(MsgId, EpochKeys)>,
        now_ms: u64,
    ) -> crate::Result<()> {
        for chunk in keys.chunks(KEYS_PER_ENTRY) {
            let recipient = Recipient {
                earlier: chunk.to_vec(),
                ..Recipient::new(to.clone(), kem_key.clone())
            };
            self.write_rekey(me, channel, KeyUpdateKind::EarlierOnly, now_ms, |_, _| {
                Ok(vec![recipient])
            })?;
        }
        Ok(())
    }

    /// Asks the operators and admins of `channel` to deliver again the keys local
    /// identity `me` is entitled to. `delivery` names the operation whose
    /// wrap did not open, if that is the cause. Sent automatically when a
    /// wrap for a local identity does not open.
    pub fn request_keys(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        delivery: Option<MsgId>,
        now_ms: u64,
    ) -> crate::Result<MsgId> {
        self.author(me, channel, Body::KeyRequest { delivery }, None, now_ms)
    }

    /// Builds one wrap per recipient for this log slot. Each wrap carries the
    /// recipient's earlier keys and, for a new epoch, the freshly generated keys.
    pub(super) fn key_update(
        &mut self,
        slot: Slot<'_>,
        kind: KeyUpdateKind,
        mut recipients: Vec<Recipient>,
    ) -> crate::Result<KeyUpdate> {
        let fresh = matches!(kind, KeyUpdateKind::NewEpoch);
        let new = if fresh {
            Some(EpochKeys::generate(
                slot.channel.suite(),
                &self.registry,
                &mut *self.entropy,
            )?)
        } else {
            None
        };
        // A group channel's key updates name their recipients, whose keys
        // its membership holds (envelope version 22); a direct channel's
        // carry them, as they tell each party the other's key.
        let named = !slot.channel.is_direct();
        recipients.sort_by(|a, b| a.identity.cmp(&b.identity));
        let mut wraps = Vec::with_capacity(recipients.len());
        for Recipient {
            identity,
            kem_key,
            earlier,
        } in recipients
        {
            let bundle = KeyBundle {
                fresh: new.clone(),
                earlier,
            };
            wraps.push(Wrap::seal(
                slot,
                airc_proto::Recipient::of(&identity, named),
                &kem_key,
                &bundle,
                &self.registry,
                &mut *self.entropy,
            )?);
        }
        wraps.sort_by(|a, b| a.recipient.cmp(&b.recipient));
        Ok(KeyUpdate { fresh, wraps })
    }

    /// Creates a key epoch in every group channel that lacks one matching its
    /// membership, which happens after a leave and after concurrent
    /// membership changes.
    ///
    /// The first admin by key order acts at once. Any other admin acts once
    /// the channel has been without a usable epoch for [`REKEY_DELAY_MS`], so
    /// that an absent first admin does not block the channel.
    pub(super) fn maintain(&mut self, now_ms: u64) -> bool {
        self.settle_signing_hold();
        let mut active = false;
        let channels: Vec<ChannelId> = self.lifecycle_open_channels().cloned().collect();
        for channel in &channels {
            self.request_failed(channel, now_ms);
            active |= self.answer_requests(channel, now_ms);
        }
        self.key_recovery
            .answered_at
            .retain(|_, at| now_ms.saturating_sub(*at) < KEY_REQUEST_INTERVAL_MS);
        self.key_recovery
            .requested_at
            .retain(|_, at| now_ms.saturating_sub(*at) < KEY_REQUEST_INTERVAL_MS);
        self.prune_buckets(now_ms);
        for channel in channels {
            let replica = self.channels.get_mut(&channel).expect("listed above");
            if replica.is_direct() || replica.awaiting_genesis() || replica.has_usable_epoch() {
                self.key_recovery.keyless_since.remove(&channel);
                continue;
            }
            let members = replica.members();
            let Some((me, first)) = local_responder(&members, &self.locals) else {
                continue;
            };
            active = true;
            let since = *self
                .key_recovery
                .keyless_since
                .entry(channel.clone())
                .or_insert(now_ms);
            if !first && now_ms.saturating_sub(since) < REKEY_DELAY_MS {
                continue;
            }
            // A failure leaves the channel keyless until the next call.
            let _ = self.rekey(&me, &channel, now_ms);
        }
        active
    }

    /// Writes a key request for each wrap that did not open for a local
    /// member.
    fn request_failed(&mut self, channel: &ChannelId, now_ms: u64) {
        let replica = self.channels.get_mut(channel).expect("listed");
        let failed = replica.take_failed();
        if failed.is_empty() || replica.is_direct() {
            return;
        }
        let members = replica.members();
        for (me, delivery) in failed {
            // One open request per member, and one per interval: a stream
            // of bad wraps must not become a stream of requests.
            let key = (channel.clone(), me.clone());
            let recent = self
                .key_recovery
                .requested_at
                .get(&key)
                .is_some_and(|at| now_ms.saturating_sub(*at) < KEY_REQUEST_INTERVAL_MS);
            let replica = self.channels.get(channel).expect("listed");
            if recent || !members.contains_key(&me) || replica.has_open_request(&me) {
                continue;
            }
            if self
                .request_keys(&me, channel, Some(delivery), now_ms)
                .is_ok()
            {
                self.key_recovery.requested_at.insert(key, now_ms);
            }
        }
    }

    /// Delivers to each member with an open key request the keys it is
    /// entitled to.
    ///
    /// The first operator or admin by key order answers at once, any other once
    /// the request has been open for [`REKEY_DELAY_MS`]. One member is
    /// answered at most once per [`KEY_REQUEST_INTERVAL_MS`]; requests in
    /// between are dropped.
    fn answer_requests(&mut self, channel: &ChannelId, now_ms: u64) -> bool {
        let replica = self.channels.get_mut(channel).expect("listed");
        let open = replica.open_requests();
        self.key_recovery
            .requested_since
            .retain(|(c, id), _| c != channel || open.iter().any(|(held, _)| held == id));
        if open.is_empty() {
            return false;
        }
        let members = replica.members();
        let Some((me, first)) = local_responder(&members, &self.locals) else {
            return false;
        };
        let mut pending = false;
        for (id, requester) in open {
            let since = *self
                .key_recovery
                .requested_since
                .entry((channel.clone(), id.clone()))
                .or_insert(now_ms);
            let Some(member) = members.get(&requester).filter(|_| requester != me) else {
                self.close(channel, &id);
                continue;
            };
            if !first && now_ms.saturating_sub(since) < REKEY_DELAY_MS {
                pending = true;
                continue;
            }
            self.close(channel, &id);
            let key = (channel.clone(), requester.clone());
            if self
                .key_recovery
                .answered_at
                .get(&key)
                .is_some_and(|at| now_ms.saturating_sub(*at) < KEY_REQUEST_INTERVAL_MS)
            {
                continue;
            }
            self.key_recovery.answered_at.insert(key, now_ms);
            let kem_key = member.kem_key.clone();
            let replica = self.channels.get_mut(channel).expect("listed");
            let keys = replica.entitled(&me, &requester);
            // A failure leaves the request to other responders.
            let _ = self.deliver(&me, channel, &requester, &kem_key, keys, now_ms);
        }
        pending
    }

    fn close(&mut self, channel: &ChannelId, request: &MsgId) {
        if let Some(replica) = self.channels.get_mut(channel) {
            replica.close_request(request);
        }
        self.key_recovery
            .requested_since
            .remove(&(channel.clone(), request.clone()));
    }

    fn rekey(&mut self, me: &PublicKey, channel: &ChannelId, now_ms: u64) -> crate::Result<MsgId> {
        self.write_rekey(
            me,
            channel,
            KeyUpdateKind::NewEpoch,
            now_ms,
            |node, auth| Ok(recipients_of(&node.replica(channel)?.members_at(auth))),
        )
    }

    /// Writes a `Rekey` at the next position of `me`'s log, wrapped to the
    /// recipients `recipients` names for the draft's ACL predecessors.
    fn write_rekey(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        kind: KeyUpdateKind,
        now_ms: u64,
        recipients: impl FnOnce(&mut Self, &[MsgId]) -> crate::Result<Vec<Recipient>>,
    ) -> crate::Result<MsgId> {
        let draft = self.draft(me, channel, DraftKind::Next)?;
        let recipients = recipients(self, &draft.auth)?;
        let keys = self.key_update(draft.slot(me, channel), kind, recipients)?;
        self.commit(
            me,
            channel,
            draft,
            Body::Acl(AclOp::Rekey(keys)),
            None,
            now_ms,
        )
    }
}
