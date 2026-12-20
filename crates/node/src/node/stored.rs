//! The records a driver persists, and their replay.

use std::collections::BTreeSet;

use airc_crypto::PublicKey;
use airc_proto::migration::{MigrationId, MigrationOwner, MigrationPolicy, MigrationPolicyId};
use airc_proto::owner::OwnerId;
use airc_proto::{ChannelId, Envelope, IdemKey, MailboxRegistration, MsgId, Signed};

use super::ingest::Arrival;
use super::{CutoverEvidence, Node};
use crate::channel::Retention;
use crate::subchannel::Subscription;

/// Something a node holds that a driver must keep across restarts.
///
/// Records come in two classes. Most are applied first and journaled
/// after: the node changes its state, queues the record, and the driver
/// collects it with [`Node::take_stored`]. Migration policy pins, vote
/// locks, and bootstrap locks are journaled first and applied after: a
/// `prepare_*` method reserves the value and returns the record, and the
/// node acts on it only once the driver has written it and replayed it with
/// [`Node::restore`]. Abandonments and unlocks are journaled first too.
/// A signature is therefore never released for a lock
/// that storage did not confirm. A cutover is journaled first when the
/// driver applies it, and applied first when the node learns its evidence
/// from a peer, as a learned owner history is: either way it releases no
/// signature.
///
/// The serde layout is persisted: append variants, never reorder them.
#[derive(Clone, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum Stored {
    /// An accepted envelope.
    Envelope(Signed<Envelope>),
    /// Proof that an author signed two entries for one log position.
    Fork(Signed<Envelope>, Signed<Envelope>),
    /// A local standing policy to renew a request.
    Renewal {
        /// Identity holding the request.
        identity: PublicKey,
        /// Channel containing the request.
        channel: ChannelId,
        /// Entry that asked for the lease.
        request: MsgId,
        /// Whether to keep renewing the request.
        enabled: bool,
    },
    /// Replaces one local identity's subscription patterns.
    Subscription {
        /// Identity whose subscriptions changed.
        identity: PublicKey,
        /// The group channel.
        channel: ChannelId,
        /// Retry key scoped to this local preference.
        idem: IdemKey,
        /// The new subscriptions.
        patterns: BTreeSet<Subscription>,
    },
    /// A change to a replica's history retention policy.
    Retention {
        /// The channel to which the local policy applies.
        channel: ChannelId,
        /// Retry key of the local change.
        idem: IdemKey,
        /// Original outcome before any further epochs arrived.
        policy: Retention,
    },
    /// An accepted envelope with its local admission time.
    TimedEnvelope {
        /// The signed entry.
        signed: Signed<Envelope>,
        /// The receiving replica's clock when it stored the entry.
        arrived_ms: u64,
    },
    /// Evidence received for a locally pinned owner, including its enrollment.
    OwnerHistory {
        /// Independently authenticated owner pin.
        owner: OwnerId,
        /// Ordered, canonical owner records comprising one verified path.
        records: Vec<Vec<u8>>,
    },
    /// Electorate whose policy ID was independently authenticated.
    MigrationPolicy {
        /// Full policy pinned to its source channel.
        policy: MigrationPolicy,
    },
    /// Durable decision to sign one statement for one source and owner.
    MigrationVoteLock {
        /// Channel whose succession is being decided.
        source: ChannelId,
        /// Stable owner recorded in the pinned policy.
        owner: MigrationOwner,
        /// The only cutover statement this owner may sign for this source.
        proposal: MigrationId,
    },
    /// Durable decision to approve one first policy in this authority store.
    MigrationBootstrapLock {
        /// Original channel whose first policy this store may approve.
        source: ChannelId,
        /// The exact policy this store may approve for the source.
        policy: MigrationPolicyId,
    },
    /// A certified cutover this replica verified and applies.
    MigrationCutover(CutoverEvidence),
    /// A moderation notice that waits until the direct channel with its
    /// recipient can be written, in clear. Journal versions 27 and 28
    /// wrote it; this build reads it and writes
    /// [`Stored::SealedModerationNotice`].
    ModerationNotice(super::PendingNotice),
    /// A first policy pinned from bootstrap evidence that verified against
    /// the source's original anchors, kept with the pin.
    MigrationBootstrapPin {
        /// [`airc_proto::migration::MigrationBootstrap::to_bytes`].
        bootstrap: Vec<u8>,
    },
    /// A moderation notice that waits until the direct channel with its
    /// recipient can be written, sealed under a key of its moderator.
    /// Journal version 29.
    SealedModerationNotice(super::SealedNotice),
    /// The signing hold as it now is; `None` once released. Journal
    /// version 29.
    SigningHold(Option<super::SigningHold>),
    /// Durable decision of one voter of this store to abandon migration
    /// proposals: it never votes for them again. Journal version 30.
    MigrationAbandonment {
        /// Channel whose succession is being decided.
        source: ChannelId,
        /// Stable owner recorded in the pinned policy.
        owner: MigrationOwner,
        /// The abandoned proposals.
        abandoned: Vec<MigrationId>,
    },
    /// An abandonment every voter of the pinned policy signed, in
    /// [`airc_proto::migration::MigrationUnlock::to_bytes`] form. Journal
    /// version 30.
    MigrationUnlock {
        /// The encoded unlock.
        unlock: Vec<u8>,
    },
    /// A writer's signed mailbox registration or withdrawal. Journal 31.
    MailboxRegistration(Signed<MailboxRegistration>),
    /// A lifecycle receipt or authority evidence, committed before it is installed.
    /// Journal version 33.
    LifecycleReceipt {
        /// The expected group.
        channel: ChannelId,
        /// A portable proof selected for this group at receipt.
        proof: Option<Vec<u8>>,
        /// An authority-verified archive waiting for history backfill.
        pending_archive: Option<Vec<u8>>,
        /// A pending archive contradicted by history now held locally.
        discard_pending_archive: Option<airc_crypto::Digest>,
        /// A verified path of scoped owner records, oldest first.
        owner_history: Vec<Vec<u8>>,
        /// Verified seat-transfer endorsements in their detached format.
        transfers: Vec<Vec<u8>>,
    },
    /// An accepted envelope whose signed bytes and arrival time are in its
    /// checkpoint row, which the same append wrote: each entry is written
    /// once (ADR 0089). Journal version 37.
    SavedEnvelope(MsgId),
}

impl Stored {
    /// The signed entry in an envelope record, including the legacy format.
    pub fn envelope(&self) -> Option<&Signed<Envelope>> {
        match self {
            Self::Envelope(signed) | Self::TimedEnvelope { signed, .. } => Some(signed),
            _ => None,
        }
    }

    /// The signed entry of an envelope record, as [`Stored::envelope`]
    /// gives it, and that of a [`Stored::SavedEnvelope`] read from its row
    /// in `rows`.
    pub fn envelope_in(&self, rows: &dyn crate::SavedRows) -> Option<Signed<Envelope>> {
        match self {
            Self::SavedEnvelope(id) => crate::channel::row_key(id)
                .ok()
                .and_then(|key| rows.row(&key))
                .and_then(|value| crate::channel::held_in_row(&value, rows))
                .map(|(signed, _)| signed),
            _ => self.envelope().cloned(),
        }
    }
}

/// A row of the driver's checkpoint store: its key and value.
pub type Row = (Vec<u8>, Vec<u8>);

impl Node {
    /// For an envelope record of entry `id` of `channel`, the rows the
    /// driver writes in its place: the entry's row, and the row that holds
    /// its author's key when this process has not written it. A driver
    /// that appends them with [`Stored::SavedEnvelope`] writes the entry
    /// once; it then calls [`Node::rows_written`].
    pub fn stored_rows(
        &mut self,
        record: &Stored,
        channel: &ChannelId,
        id: &MsgId,
    ) -> Option<crate::Result<Vec<Row>>> {
        let signed = record.envelope()?;
        let replica = self.channels.get_mut(channel)?;
        Some(replica.stored_rows(id, signed).map_err(crate::Error::from))
    }

    /// [`Node::stored_rows`] as journals 37 to 39 wrote them, without the
    /// entry's arrival index. For journal upgrade fixtures.
    #[cfg(any(test, feature = "test-utils"))]
    pub fn stored_rows_before_arrival(
        &mut self,
        record: &Stored,
        channel: &ChannelId,
        id: &MsgId,
    ) -> Option<crate::Result<Vec<Row>>> {
        crate::channel::order_ids(|| self.stored_rows(record, channel, id))
    }
}

impl Node {
    /// Replays a checkpoint and its committed tail in order. A tombstone
    /// in the tail suppresses key installation for its group throughout
    /// replay, while cutovers and authority evidence retain their order.
    pub fn restore_journal(
        &mut self,
        checkpoint: Option<&super::Checkpoint>,
        records: Vec<Stored>,
    ) -> crate::Result<()> {
        self.replay_deletions = super::lifecycle::journal_deletions(&records, &self.registry)?;
        let restored = (|| {
            if let Some(checkpoint) = checkpoint {
                self.restore_checkpoint(checkpoint)?;
            }
            for record in records {
                self.restore(record)?;
            }
            Ok(())
        })();
        self.replay_deletions.clear();
        restored
    }

    /// Loads something saved from [`Node::take_stored`]. The identities the
    /// node held when it was stored must have been added first. Nothing is
    /// sent and nothing is reported as stored again.
    pub fn restore(&mut self, stored: Stored) -> crate::Result<()> {
        let envelopes = self.stored_envelopes.len();
        let (outbox, pushes, kept) = (self.outbox.len(), self.pushes.len(), self.stored.len());
        match stored {
            Stored::Envelope(signed) => {
                self.on_envelope(signed, Arrival::Written(None));
            }
            Stored::TimedEnvelope { signed, arrived_ms } => {
                self.on_envelope(signed, Arrival::Written(Some(arrived_ms)));
            }
            Stored::Fork(first, second) => self.on_fork(None, first, second),
            Stored::Renewal {
                identity,
                channel,
                request,
                enabled,
            } => self.set_renewing(&identity, &channel, &request, enabled),
            Stored::Subscription {
                identity,
                channel,
                idem,
                patterns,
            } => {
                self.store_subscription(identity, channel, idem, patterns);
            }
            Stored::Retention {
                channel,
                idem,
                policy,
            } => {
                if self.require_not_deleted(&channel).is_err() {
                    return Ok(());
                }
                self.join(&channel);
                if let Some(replica) = self.channels.get_mut(&channel) {
                    replica.set_retention(policy.since_ms);
                }
                self.retention_retries.insert((channel, idem), policy);
            }
            Stored::OwnerHistory { owner, records } => {
                self.restore_owner_history(&owner, records)?
            }
            Stored::MigrationPolicy { policy } => {
                self.require_migration_authority()?;
                self.migrations.restore_policy(policy, &self.registry)?;
            }
            Stored::MigrationVoteLock {
                source,
                owner,
                proposal,
            } => {
                self.require_migration_authority()?;
                self.migrations
                    .restore_vote(source, owner, proposal, &self.registry)?;
            }
            Stored::MigrationBootstrapLock { source, policy } => {
                self.require_migration_authority()?;
                self.migrations
                    .restore_bootstrap(source, policy, &self.registry)?;
            }
            Stored::MigrationCutover(evidence) => {
                self.require_migration_authority()?;
                self.restore_cutover(evidence)?;
            }
            Stored::ModerationNotice(notice) => self.restore_clear_notice(notice)?,
            Stored::SealedModerationNotice(sealed) => self.restore_sealed_notice(sealed),
            Stored::SigningHold(hold) => self.restore_signing_hold(hold),
            Stored::MigrationAbandonment {
                source,
                owner,
                abandoned,
            } => {
                self.require_migration_authority()?;
                self.restore_abandonment(source, owner, abandoned)?;
            }
            Stored::MigrationUnlock { unlock } => {
                self.require_migration_authority()?;
                self.restore_unlock(unlock)?;
            }
            Stored::MailboxRegistration(signed) => {
                self.restore_mailbox_registration(signed)?;
            }
            Stored::LifecycleReceipt {
                channel,
                proof,
                pending_archive,
                discard_pending_archive,
                owner_history,
                transfers,
            } => {
                self.restore_lifecycle_receipt(
                    channel,
                    proof,
                    pending_archive,
                    discard_pending_archive,
                    owner_history,
                    transfers,
                )?;
            }
            Stored::MigrationBootstrapPin { bootstrap } => {
                self.require_migration_authority()?;
                self.migrations
                    .restore_bootstrap_pin(bootstrap, &self.registry)?;
            }
            Stored::SavedEnvelope(id) => {
                let missing = || airc_proto::Error::Invalid("a journal record names a missing row");
                let rows = self.saved_rows.clone().ok_or_else(missing)?;
                let value = crate::channel::row_key(&id)
                    .ok()
                    .and_then(|key| rows.row(&key))
                    .ok_or_else(missing)?;
                let (signed, arrived_ms) =
                    crate::channel::held_in_row(&value, rows.as_ref()).ok_or_else(missing)?;
                self.on_envelope(signed, Arrival::Saved(arrived_ms, &id));
                // A row of journal 37 to 39 holds no arrival index: it stays
                // due, and the next checkpoint writes it with one.
                if crate::channel::row_is_placed(&value)
                    && let Some(replica) = self
                        .channels
                        .values_mut()
                        .find(|replica| replica.entry(&id).is_some())
                    && replica.row_written(&id)
                {
                    replica.release_signed(&id);
                }
            }
        }
        self.outbox.truncate(outbox);
        self.pushes.truncate(pushes);
        self.stored.truncate(kept);
        self.stored_envelopes.truncate(envelopes);
        Ok(())
    }

    /// Ends a series of [`Node::restore`] calls. Wraps that did not open
    /// during the replay were dealt with before the restart and cause no
    /// new key request.
    pub fn restored(&mut self) {
        for replica in self.channels.values_mut() {
            replica.take_failed();
        }
        let channels: Vec<ChannelId> = self.channels.keys().cloned().collect();
        for channel in channels {
            self.absorb_history(&channel);
        }
    }
}
