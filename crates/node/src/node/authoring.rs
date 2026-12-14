//! Drafting, sealing, and storing locally authored envelopes.

use airc_crypto::PublicKey;
use airc_proto::{
    AclOp, Body, Chain, ChannelId, DETACHABLE_ENVELOPE_VERSION, Detachable, Envelope, IdemKey,
    MentionTarget, MsgId, RUN_ENVELOPE_VERSION, Sealed, Slot, limits,
};

use super::{Error, Node, Reject};
use crate::channel::{Incoming, Outcome};

pub(super) enum DraftKind {
    Genesis,
    Next,
}

/// Position and references of an entry about to be written.
pub(super) struct Draft {
    hops: u8,
    seq: u64,
    prev: Option<MsgId>,
    control_prev: Option<MsgId>,
    sub: Option<MsgId>,
    parents: Vec<MsgId>,
    pub(super) auth: Vec<MsgId>,
}

impl Draft {
    /// The draft of the entry written right after this one in the same
    /// log, outside any sub-channel.
    fn follow_up(&self) -> Self {
        Self {
            seq: self.seq.saturating_add(1),
            sub: None,
            prev: None,
            hops: self.hops,
            control_prev: self.control_prev.clone(),
            parents: self.parents.clone(),
            auth: self.auth.clone(),
        }
    }

    pub(super) fn slot<'a>(&self, author: &'a PublicKey, channel: &'a ChannelId) -> Slot<'a> {
        Slot {
            channel,
            author,
            seq: self.seq,
        }
    }
}

impl Node {
    /// Writes `body` as the next entry of `me` in `channel`.
    ///
    /// Any body other than an ACL operation is sealed under an epoch that
    /// matches the current membership. With a retry key that `me` already
    /// used in the channel, returns the existing entry and writes nothing.
    pub fn author(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        body: Body,
        idem: Option<IdemKey>,
        now_ms: u64,
    ) -> crate::Result<MsgId> {
        self.author_in(me, channel, None, body, idem, now_ms)
    }

    /// Writes a body in the main channel or one open sub-channel.
    ///
    /// Tagged messages with addressees also write a control notice.
    /// In a DM a third participant's identity is included only if all three
    /// are current members of one open group. Text stays unchanged.
    pub fn author_in(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        sub: Option<&MsgId>,
        mut body: Body,
        idem: Option<IdemKey>,
        now_ms: u64,
    ) -> crate::Result<MsgId> {
        if let Some(existing) = self.existing(me, channel, idem)? {
            return Ok(existing);
        }
        self.require_lifecycle_writable(channel)?;
        if let Body::HistoryKeys { source, .. } = &body {
            self.require_lifecycle_writable(source)?;
        }
        if let Body::Acl(operation) = &body {
            self.authorize_acl_op(operation, channel, now_ms)?;
        }
        // Named before the keys are looked for: a wrong key recorded for
        // `me` is also why none may open.
        let heads = self.replica(channel)?.acl_heads();
        self.own_key(me, channel, &heads)?;
        if !matches!(body, Body::Acl(_))
            && let Some(to) = self.direct_peer(me, channel)
        {
            self.private_references(me, &to, channel, &mut body)?;
            self.direct_key(me, channel, &to, None, now_ms)?;
        }
        let mut draft = self.draft(me, channel, DraftKind::Next)?;
        if let Some(sub) = sub {
            if self.subchannel(me, channel, sub)?.archived {
                return Err(Error::ArchivedSubchannel);
            }
            draft.sub = Some(sub.clone());
        }
        if self.locals[me].agent
            && !matches!(
                body,
                Body::Acl(_)
                    | Body::Contract(_)
                    | Body::Quorum(_)
                    | Body::Subchannel(_)
                    | Body::SubMention { .. }
                    | Body::Edit { .. }
                    | Body::Retract { .. }
                    | Body::ModerationNotice { .. }
            )
        {
            let registry = self.registry.clone();
            let replica = self.replica(channel)?;
            let answered = body
                .refers_to()
                .map_or(0, |target| replica.hops(me, target, &registry));
            draft.hops = answered.saturating_add(1);
            if draft.hops > replica.max_hops() {
                return Err(Error::HopLimit);
            }
        }
        let targets = body.content().map(|content| {
            content
                .mentions
                .iter()
                .map(|m| m.target.clone())
                .collect::<Vec<_>>()
        });
        let notice = sub
            .zip(targets.filter(|targets| !targets.is_empty()))
            .map(|(sub, targets)| (sub, targets, draft.follow_up()));
        let first = self.seal_and_sign(me, channel, draft, body, idem, now_ms)?;
        let second = if let Some((sub, targets, mut draft)) = notice {
            let source = first.id().clone();
            draft.prev = Some(source.clone());
            let body = Body::SubMention {
                sub: sub.clone(),
                source,
                targets,
            };
            Some(self.seal_and_sign(me, channel, draft, body, None, now_ms)?)
        } else {
            None
        };
        let id = self.accept_local(channel, first)?;
        if let Some(second) = second {
            self.accept_local(channel, second)?;
        }
        Ok(id)
    }

    /// Writes `messages`, chat bodies with their retry keys, as the next
    /// entries of `me` in the main stream of `channel`, each run of up to
    /// [`limits::MAX_RUN_ENTRIES`] new entries signed once (ADR 0090). A
    /// message under a retry key `me` already used, in the channel or
    /// earlier in `messages`, gives the entry written for it then. A run of
    /// one is written as [`Node::author`] writes it. The IDs come back in
    /// the order of `messages`.
    pub fn author_run(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        messages: Vec<(Body, Option<IdemKey>)>,
        now_ms: u64,
    ) -> crate::Result<Vec<MsgId>> {
        if messages
            .iter()
            .any(|(body, _)| !matches!(body, Body::Chat { .. }))
        {
            return Err(airc_proto::Error::Invalid("a run holds chat messages alone").into());
        }
        let mut ids: Vec<Option<MsgId>> = Vec::with_capacity(messages.len());
        // Messages to write, by their place in `messages`, and earlier
        // places that a repeated retry key points to.
        let mut new = Vec::new();
        let mut repeats = Vec::new();
        let mut keys: std::collections::HashMap<IdemKey, usize> = std::collections::HashMap::new();
        for (index, (body, idem)) in messages.into_iter().enumerate() {
            if let Some(existing) = self.existing(me, channel, idem)? {
                ids.push(Some(existing));
                continue;
            }
            if let Some(key) = idem {
                if let Some(earlier) = keys.get(&key) {
                    repeats.push((index, *earlier));
                    ids.push(None);
                    continue;
                }
                keys.insert(key, index);
            }
            new.push((index, body, idem));
            ids.push(None);
        }
        // Every entry is sealed and signed before any is stored: a message
        // the protocol refuses writes none of them.
        let bodies = new
            .iter()
            .map(|(_, body, idem)| (body.clone(), *idem))
            .collect();
        let prepared = self.prepare_entries(me, channel, bodies, now_ms)?;
        for ((index, _, _), incoming) in new.iter().zip(prepared) {
            ids[*index] = Some(self.accept_local(channel, incoming)?);
        }
        for (index, earlier) in repeats {
            let id = ids[earlier].clone();
            ids[index] = id;
        }
        Ok(ids
            .into_iter()
            .map(|id| id.expect("every message has its entry"))
            .collect())
    }

    /// The chat messages `bodies` as the next entries of `me` in the main
    /// stream of `channel`, sealed and signed, not yet stored. Consecutive
    /// entries are signed once as runs of up to [`limits::MAX_RUN_ENTRIES`]
    /// where a run carries fewer bytes than a signature for each; a run of
    /// one is signed alone, as [`Node::author`] signs (ADR 0090).
    fn prepare_entries(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        bodies: Vec<(Body, Option<IdemKey>)>,
        now_ms: u64,
    ) -> crate::Result<Vec<Incoming>> {
        if bodies.is_empty() {
            return Ok(Vec::new());
        }
        self.require_lifecycle_writable(channel)?;
        let heads = self.replica(channel)?.acl_heads();
        self.own_key(me, channel, &heads)?;
        let direct = self.direct_peer(me, channel);
        if let Some(to) = &direct {
            self.direct_key(me, channel, to, None, now_ms)?;
        }
        let draft = self.draft(me, channel, DraftKind::Next)?;
        self.own_key(me, channel, &draft.auth)?;
        let agent = self.locals[me].agent;
        // A suite whose signatures are short signs each entry (ADR 0090).
        let suite = self.registry.get(channel.suite())?;
        let longest = if airc_proto::run_pays(suite, limits::MAX_RUN_ENTRIES.min(bodies.len())) {
            limits::MAX_RUN_ENTRIES
        } else {
            1
        };
        let count = bodies.len();
        let mut prev = draft.prev.clone();
        let mut envelopes = Vec::with_capacity(count);
        for (offset, (mut body, idem)) in bodies.into_iter().enumerate() {
            if let Some(to) = &direct {
                self.private_references(me, to, channel, &mut body)?;
            }
            let hops = if agent {
                let registry = self.registry.clone();
                let replica = self.replica(channel)?;
                let answered = body
                    .refers_to()
                    .map_or(0, |target| replica.hops(me, target, &registry));
                let hops = answered.saturating_add(1);
                if hops > replica.max_hops() {
                    return Err(Error::HopLimit);
                }
                hops
            } else {
                0
            };
            // The run this entry belongs to, and whether it has others.
            let start = offset - offset % longest;
            let in_run = (count - start).min(longest) > 1;
            let version = if in_run {
                RUN_ENVELOPE_VERSION
            } else {
                body.version()
            };
            let seq = draft.seq + offset as u64;
            let body = self.seal_body(me, channel, seq, body)?;
            let envelope = Envelope {
                hops,
                seq,
                prev: prev.clone(),
                control_prev: draft.control_prev.clone(),
                sub: None,
                // The first entry cites the tips; each later one follows it.
                parents: if offset == 0 {
                    draft.parents.clone()
                } else {
                    Vec::new()
                },
                auth: draft.auth.clone(),
                timestamp_ms: now_ms,
                idem,
                version,
                ..Envelope::new(channel.clone(), me.clone(), 0, None, body)
            };
            prev = Some(envelope.unsigned_id(&self.registry)?);
            envelopes.push(envelope);
        }
        let local = self.locals.get(me).ok_or(Error::UnknownIdentity)?;
        let mut prepared = Vec::with_capacity(count);
        let mut envelopes = envelopes.into_iter().peekable();
        while envelopes.peek().is_some() {
            let run: Vec<Envelope> = envelopes.by_ref().take(longest).collect();
            let sealed = if run.len() > 1 {
                Envelope::seal_run(run, &local.secret, &self.registry)?
            } else {
                run.into_iter()
                    .map(|envelope| envelope.seal_verified(&local.secret, &self.registry))
                    .collect::<airc_proto::Result<_>>()?
            };
            prepared.extend(
                sealed
                    .into_iter()
                    .map(|(signed, verified)| Incoming::signed_here(signed, verified, now_ms)),
            );
        }
        Ok(prepared)
    }

    /// Use only local membership evidence. Looking up a third party on the
    /// recipient's daemon would itself reveal the reference.
    fn private_references(
        &mut self,
        me: &PublicKey,
        peer: &PublicKey,
        channel: &ChannelId,
        body: &mut Body,
    ) -> crate::Result<()> {
        let (text, mentions) = match body {
            Body::Chat { content, .. }
            | Body::Forward { content, .. }
            | Body::Request { content, .. }
            | Body::Progress { content, .. }
            | Body::Result { content, .. } => (&content.text, &mut content.mentions),
            Body::Edit { text, mentions, .. } => (&*text, mentions),
            _ => return Ok(()),
        };
        if mentions.is_empty() {
            return Ok(());
        }
        // Filtering must not turn malformed spans or oversized lists into valid input.
        airc_proto::validate_text(channel.suite(), text, mentions)?;
        let mut shared = None;
        mentions.retain(|mention| match &mention.target {
            MentionTarget::Everyone => true,
            MentionTarget::Owner(_) => false,
            MentionTarget::Identity(key) if key == me || key == peer => true,
            MentionTarget::Identity(key) => {
                let groups = shared.get_or_insert_with(|| {
                    let mut groups: Vec<_> = self
                        .lifecycle_open_channels()
                        // A certified cutover leaves the predecessor's ACL
                        // readable, but ends its current membership.
                        .filter(|id| !id.is_direct() && !self.channels[*id].is_closed())
                        .cloned()
                        .collect();
                    groups.retain(|id| self.has_member(id, me) && self.has_member(id, peer));
                    groups
                });
                groups.iter().any(|id| self.has_member(id, key))
            }
        });
        Ok(())
    }

    fn seal_body(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        seq: u64,
        body: Body,
    ) -> crate::Result<Body> {
        if matches!(
            body,
            Body::Acl(_) | Body::KeyRequest { .. } | Body::Sealed(_) | Body::Detachable(_)
        ) {
            return Ok(body);
        }
        let detachable = body.version() >= DETACHABLE_ENVELOPE_VERSION;
        let retracts = body.retracts().cloned();
        let chain = if body.is_control() {
            Chain::Control
        } else {
            Chain::Content
        };
        let (epoch, keys) = self
            .replica(channel)?
            .epoch_for(me, chain)
            .ok_or(Error::NoKey)?;
        let slot = Slot {
            channel,
            author: me,
            seq,
        };
        let sealed = Sealed::seal(slot, chain, &epoch, &keys, &body, &self.registry)?;
        if !detachable {
            return Ok(Body::Sealed(sealed));
        }
        Ok(Body::Detachable(Detachable::new(
            sealed,
            retracts,
            channel.suite(),
            &self.registry,
        )?))
    }

    /// Entry `me` already wrote in `channel` under `idem`.
    pub(super) fn existing(
        &self,
        me: &PublicKey,
        channel: &ChannelId,
        idem: Option<IdemKey>,
    ) -> crate::Result<Option<MsgId>> {
        if !self.locals.contains_key(me) {
            return Err(Error::UnknownIdentity);
        }
        self.require_not_deleted(channel)?;
        let replica = self.channels.get(channel).ok_or(Error::UnknownChannel)?;
        Ok(idem.and_then(|key| replica.by_idem(me, &key)).cloned())
    }

    /// Position and references of the next entry of `me` in `channel`.
    pub(super) fn draft(
        &self,
        me: &PublicKey,
        channel: &ChannelId,
        kind: DraftKind,
    ) -> crate::Result<Draft> {
        if !self.locals.contains_key(me) {
            return Err(Error::UnknownIdentity);
        }
        self.require_lifecycle_writable(channel)?;
        let replica = self.channels.get(channel).ok_or(Error::UnknownChannel)?;
        if replica.is_closed() {
            return Err(self.closed_channel(channel));
        }
        // A genesis too: its channel ID derives from its retry key or a
        // successor roster, so it may have been written before.
        self.check_signing_hold(me, channel)?;
        let last = replica.last_seq(me);
        let control_prev = last.and_then(|(_, id)| {
            let envelope = &replica.entry(id)?.envelope;
            if envelope.is_sealed_control() {
                Some(id.clone())
            } else {
                envelope.control_prev.clone()
            }
        });
        let mut auth = replica.acl_heads();
        auth.truncate(limits::MAX_AUTH);
        if channel.is_direct() || matches!(kind, DraftKind::Genesis) {
            auth.clear();
        } else if auth.is_empty() {
            return Err(Error::NotSynced);
        }
        let mut skip = auth.clone();
        skip.extend(last.map(|(_, id)| id.clone()));
        Ok(Draft {
            hops: 0,
            seq: last.map_or(0, |(seq, _)| seq + 1),
            prev: last.map(|(_, id)| id.clone()),
            control_prev,
            sub: None,
            parents: replica.parents(&skip),
            auth,
        })
    }

    /// Seals `body` under the current epoch of its chain, then signs,
    /// stores, and forwards the drafted entry.
    pub(super) fn commit_sealed(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        draft: Draft,
        body: Body,
        idem: IdemKey,
        now_ms: u64,
    ) -> crate::Result<MsgId> {
        let signed = self.seal_and_sign(me, channel, draft, body, Some(idem), now_ms)?;
        self.accept_local(channel, signed)
    }

    /// Seals `body` under the current epoch of its chain and signs the
    /// drafted entry, without storing it.
    fn seal_and_sign(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        draft: Draft,
        body: Body,
        idem: Option<IdemKey>,
        now_ms: u64,
    ) -> crate::Result<Incoming> {
        if let Body::HistoryKeys { source, .. } = &body {
            self.require_not_deleted(source)?;
        }
        let version = body.version();
        let body = self.seal_body(me, channel, draft.seq, body)?;
        self.own_key(me, channel, &draft.auth)?;
        self.sign_entry(me, channel, draft, (version, body), idem, now_ms)
    }

    /// Checks the delegation chains a local ACL operation carries before it
    /// is written.
    fn authorize_acl_op(
        &mut self,
        operation: &AclOp,
        channel: &ChannelId,
        now_ms: u64,
    ) -> crate::Result<()> {
        match operation {
            AclOp::Create(genesis, _) => self.authorize_new_genesis(genesis, channel, now_ms)?,
            AclOp::Grant(grant) => {
                self.verify_membership_delegation(&grant.chain, &grant.subject, channel, now_ms)?;
            }
            AclOp::Rotate { consent, .. } => {
                let rotation = consent.open(&self.registry)?.value;
                self.verify_current_delegation(
                    &rotation.replacement_chain,
                    &rotation.replacement,
                    Some(channel),
                    now_ms,
                )?;
            }
            _ => {}
        }
        Ok(())
    }

    /// Signs and stores the drafted entry and forwards it.
    pub(super) fn commit(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        draft: Draft,
        body: Body,
        idem: Option<IdemKey>,
        now_ms: u64,
    ) -> crate::Result<MsgId> {
        self.own_key(me, channel, &draft.auth)?;
        let signed = self.sign_entry(me, channel, draft, (body.version(), body), idem, now_ms)?;
        self.accept_local(channel, signed)
    }

    /// Signs the entry of `me` that `draft` describes. `body` is the
    /// version of the plaintext body and the body as sent, sealed or not.
    fn sign_entry(
        &self,
        me: &PublicKey,
        channel: &ChannelId,
        draft: Draft,
        (version, body): (u8, Body),
        idem: Option<IdemKey>,
        now_ms: u64,
    ) -> crate::Result<Incoming> {
        let local = self.locals.get(me).ok_or(Error::UnknownIdentity)?;
        if matches!(&body, Body::Acl(AclOp::Rekey(keys)) if keys.fresh)
            && let Some(peer) = self.direct_peer(me, channel)
        {
            self.require_current_direct_parties(me, &peer)?;
        }
        let envelope = Envelope {
            hops: draft.hops,
            seq: draft.seq,
            prev: draft.prev,
            control_prev: draft.control_prev,
            sub: draft.sub,
            parents: draft.parents,
            auth: draft.auth,
            timestamp_ms: now_ms,
            idem,
            version,
            ..Envelope::new(channel.clone(), me.clone(), 0, None, body)
        };
        let (signed, verified) = envelope.seal_verified(&local.secret, &self.registry)?;
        Ok(Incoming::signed_here(signed, verified, now_ms))
    }

    fn accept_local(&mut self, channel: &ChannelId, incoming: Incoming) -> crate::Result<MsgId> {
        let id = incoming.id().clone();
        let now_ms = incoming.envelope().timestamp_ms;
        let replica = self
            .channels
            .get_mut(channel)
            .ok_or(Error::UnknownChannel)?;
        let ingested = replica.ingest(incoming, &self.registry, &self.kem_secrets);
        match ingested.outcome {
            Outcome::Accepted => {}
            Outcome::Rejected(reject) => return Err(reject.into()),
            Outcome::Pending => return Err(Error::NotSynced),
            Outcome::Duplicate | Outcome::Fork => return Err(Reject::Forked.into()),
        }
        self.record_readable_streams(channel, ingested.readable);
        self.push(channel, &ingested.accepted, None, Some(now_ms));
        Ok(id)
    }
}

/// Domain of the retry key of the moderation notice for one retraction.
pub(super) const NOTICE_DOMAIN: &[u8] = b"airc/moderation-notice/v1";
/// Domain of a pending message's resend retry key.
pub(super) const RESEND_CONTEXT: &[u8] = b"airc pending resend v1";
/// Domain of a history key delivery's retry key.
pub(super) const HISTORY_DELIVERY_DOMAIN: &[u8] = b"airc/history-delivery/v1";
/// Domain of a successor grant's retry key.
pub(super) const SUCCESSOR_GRANT_DOMAIN: &[u8] = b"airc/successor-grant/v1";
/// Domain of an automatic quorum lease renewal's retry key.
pub(super) const QUORUM_RENEW_DOMAIN: &[u8] = b"airc/quorum-auto-renew/v1";
/// Domain of a rotation's history delivery retry key.
pub(super) const ROTATION_HISTORY_DOMAIN: &[u8] = b"airc/rotation-history-retry/v1";
/// Domain of an attachment piece's retry key.
pub(super) const ATTACHMENT_PIECE_DOMAIN: &[u8] = b"airc/attachment-piece-retry/v1";

/// The retry key a node derives for a write it may repeat: the first 16
/// bytes of the `suite` hash of `parts`, the first of which is the domain.
pub(super) fn derived_idem(
    registry: &airc_crypto::Registry,
    suite: airc_crypto::SuiteId,
    parts: &[&[u8]],
) -> crate::Result<IdemKey> {
    let digest = registry.get(suite)?.hash(parts);
    let key = digest
        .bytes
        .first_chunk::<16>()
        .ok_or(airc_proto::Error::Invalid(
            "suite hash is too short for retry keys",
        ))?;
    Ok(IdemKey(*key))
}
