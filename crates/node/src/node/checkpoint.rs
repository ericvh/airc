//! Checkpoint replica indexes and replay only subsequent journal records.
//!
//! A checkpoint has two parts: the replica state without envelopes, encoded
//! as one value, and one row per held entry. The rows change only when
//! entries do, so a store that keeps them by key writes each entry once.

use std::collections::{BTreeMap, BTreeSet};

use airc_crypto::PublicKey;
use airc_proto::{ChannelId, IdemKey, MailboxRegistration, MsgId, Signed, decode_strict, encode};
use serde::{Deserialize, Serialize};

use super::{
    Node,
    contacts::{Contacts, SavedContacts, SavedContactsRef},
    lifecycle::{LifecycleReceipts, PurgedGroups, SavedLifecycle, SavedLifecycleRef},
    migration::{
        BootstrapEvidence, BootstrapLocks, Migrations, SavedMigrations, SavedMigrationsRef,
    },
    migration_unlock::{SavedAbandonments, SavedAbandonmentsRef},
    revisions::{PendingNotice, SealedNotice},
    signing_hold::SigningHold,
    subchannels::ChannelSubscriptions,
    succession::CutoverEvidence,
};
use crate::acl::inline_ancestry;
use crate::channel::{Channel, Retention, decode_row, version_3};
use crate::channel::{inline_key_indexes, order_ids, view_ids};

/// Selected group closures read from journal metadata.
#[derive(Default)]
pub struct JournalClosures {
    /// All groups with a selected archive or deletion.
    pub closed: BTreeSet<ChannelId>,
    /// The subset permanently deleted.
    pub deleted: BTreeSet<ChannelId>,
    /// Whether any deleted history still needs journal reclamation.
    pub history_purge_pending: bool,
}

const VERSION_WITH_ROWS: u8 = 4;
const VERSION_WITH_OWNERS: u8 = 5;
const VERSION_WITH_MIGRATION_VOTES: u8 = 6;
const VERSION_WITH_BOOTSTRAP_LOCKS: u8 = 7;
const VERSION_WITH_CUTOVERS: u8 = 8;
/// Version 9 leaves the ACL ancestry out of the state; decoding derives it.
/// Versions 3 to 8 hold it: see [`inline_ancestry`].
const VERSION_WITHOUT_ANCESTRY: u8 = 9;
/// Version 10 adds the moderation notices that wait for their direct
/// channel. Version 9 reads as if none waits.
const VERSION_WITH_NOTICES: u8 = 10;
/// Version 11 adds the bootstrap each migration pin was verified from.
/// Earlier versions read as if no pin kept one.
const VERSION_WITH_EVIDENCE: u8 = 11;
/// Version 12 keeps the waiting moderation notices sealed (see
/// [`SealedNotice`]) and adds the signing hold. Versions 10 and 11 hold
/// the notices in clear: restoring them seals them and makes
/// [`Node::holds_clear_notices`] true, so that the driver replaces that
/// checkpoint. Earlier versions read as if no hold were in effect.
const VERSION_WITH_HOLD: u8 = 12;
/// Version 13 adds the migration proposals this store abandoned and the
/// unlocks it holds. Earlier versions read as if there were none.
const VERSION_WITH_ABANDONMENTS: u8 = 13;
/// Version 14 keeps signed mailbox registrations and withdrawals.
const VERSION_WITH_MAILBOX_REGISTRATIONS: u8 = 14;
/// Version 15 keeps lifecycle receipts and their scoped authority evidence.
const VERSION_WITH_LIFECYCLE: u8 = 15;
/// Version 16 retains proof routing and seat evidence after removing history.
const VERSION_WITH_PURGED_GROUPS: u8 = 16;
/// Version 17 leaves the replicas' indexes by author key out of the state;
/// restoring builds them from the entries (ADR 0089). Versions 3 to 16 hold
/// them: see [`inline_key_indexes`].
const VERSION_WITHOUT_KEY_INDEXES: u8 = 17;
/// Version 18 names the entries of each view by their index in the
/// replica's arrival order, and its seen entries as a bitmap of those
/// indices (ADR 0089). Versions 3 to 17 name them by ID: see [`view_ids`].
const VERSION_WITH_VIEW_ARRIVALS: u8 = 18;
/// Version 19 keeps each replica's arrival order in its entries' rows, as
/// each entry's index, and only the number of entries in the state (ADR
/// 0089). Versions 3 to 18 hold the order's IDs: see [`order_ids`].
const VERSION: u8 = 19;

/// A check that fails when the node holds state an earlier version cannot
/// store.
#[cfg(any(test, feature = "test-utils"))]
type Guard = fn(&Node) -> crate::Result<()>;

/// The earlier versions [`Node::checkpoint_at_version`] writes, each with
/// its guard.
#[cfg(any(test, feature = "test-utils"))]
const EARLIER_VERSIONS: [(u8, Guard); 14] = [
    (
        VERSION_WITH_OWNERS,
        Node::ensure_migration_restore_at_startup,
    ),
    (VERSION_WITH_MIGRATION_VOTES, |node| {
        refuse(
            !node.migrations.bootstrap_snapshot().is_empty(),
            "version 6 cannot store bootstrap locks",
        )
    }),
    (VERSION_WITH_BOOTSTRAP_LOCKS, |node| {
        refuse(!node.cutovers.is_empty(), "version 7 cannot store cutovers")
    }),
    (VERSION_WITH_CUTOVERS, |_| Ok(())),
    (VERSION_WITHOUT_ANCESTRY, |node| {
        refuse(!node.notices.is_empty(), "version 9 cannot store notices")
    }),
    (VERSION_WITH_NOTICES, |_| Ok(())),
    (VERSION_WITH_EVIDENCE, |_| Ok(())),
    (VERSION_WITH_ABANDONMENTS, |_| Ok(())),
    (VERSION_WITH_MAILBOX_REGISTRATIONS, |_| Ok(())),
    (VERSION_WITH_PURGED_GROUPS, |_| Ok(())),
    (VERSION_WITHOUT_KEY_INDEXES, |_| Ok(())),
    (VERSION_WITH_VIEW_ARRIVALS, |_| Ok(())),
    (VERSION_WITH_LIFECYCLE, |node| {
        refuse(
            !node.purged_groups.is_empty(),
            "version 15 cannot store purged tombstone evidence",
        )
    }),
    (VERSION_WITH_HOLD, |node| {
        refuse(
            !node.migrations.abandonments.is_empty(),
            "version 12 cannot store abandoned migrations",
        )
    }),
];

/// Fails with `reason` when the version `cannot` store the node's state.
#[cfg(any(test, feature = "test-utils"))]
fn refuse(cannot: bool, reason: &'static str) -> crate::Result<()> {
    if cannot {
        return Err(airc_proto::Error::Invalid(reason).into());
    }
    Ok(())
}

/// Saved replica state of a node, from [`Node::checkpoint`] or
/// [`Node::checkpoint_changes`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Checkpoint {
    /// Replica indexes, cursors, and local policies; no envelopes.
    pub state: Vec<u8>,
    /// Rows of held entries, by key.
    pub rows: BTreeMap<Vec<u8>, Vec<u8>>,
    /// Keys of rows that no longer exist. Applied before `rows`.
    pub removed: BTreeSet<Vec<u8>>,
}

impl Checkpoint {
    /// The version of the state this build writes.
    pub const VERSION: u8 = VERSION;

    /// Whether the row `key` holds an entry, rather than the key of a
    /// channel's author that entries' rows leave out (ADR 0089).
    pub fn is_entry_row(key: &[u8]) -> bool {
        crate::channel::author_row_of(key).is_none() && crate::channel::run_row_of(key).is_none()
    }

    /// Converts a version 3 checkpoint to the version 4 state and row layout.
    pub fn upgrade(value: &[u8]) -> crate::Result<Self> {
        if value.first() != Some(&3) {
            return Err(airc_proto::Error::Invalid("not a version 3 replica checkpoint").into());
        }
        let mut snapshot: Snapshot = order_ids(|| {
            view_ids(|| {
                inline_key_indexes(|| inline_ancestry(|| version_3(|| decode_strict(value))))
            })
        })?;
        snapshot.version = VERSION_WITH_ROWS;
        let mut rows = BTreeMap::new();
        for replica in snapshot.channels.values_mut() {
            replica.finish_restore();
            rows.extend(replica.rows(true)?);
        }
        Ok(Self {
            state: order_ids(|| {
                view_ids(|| inline_key_indexes(|| inline_ancestry(|| encode(&snapshot))))
            })?,
            rows,
            removed: BTreeSet::new(),
        })
    }
}

#[derive(Serialize, Deserialize)]
struct State<Channels, Cursors, Renewing, Subscriptions, RetentionRetries> {
    version: u8,
    mailbox: bool,
    channels: Channels,
    cursors: Cursors,
    renewing: Renewing,
    subscriptions: Subscriptions,
    retention_retries: RetentionRetries,
}

type Snapshot = State<
    BTreeMap<ChannelId, Channel>,
    BTreeMap<(PublicKey, ChannelId, Option<MsgId>), u64>,
    BTreeSet<(PublicKey, ChannelId, MsgId)>,
    BTreeMap<ChannelId, ChannelSubscriptions>,
    BTreeMap<(ChannelId, IdemKey), Retention>,
>;

/// The snapshot of a node's own state, borrowed for encoding.
type StateRef<'a> = State<
    &'a BTreeMap<&'a ChannelId, &'a Channel>,
    &'a BTreeMap<(PublicKey, ChannelId, Option<MsgId>), u64>,
    &'a BTreeSet<(PublicKey, ChannelId, MsgId)>,
    &'a BTreeMap<ChannelId, ChannelSubscriptions>,
    &'a BTreeMap<(ChannelId, IdemKey), Retention>,
>;

/// Checkpoint state of any readable version, with what later versions
/// added empty for earlier ones. Versions 10 and 11 hold the waiting
/// moderation notices in clear, later versions hold them sealed.
struct Decoded {
    snapshot: Snapshot,
    owners: SavedContacts,
    migrations: SavedMigrations,
    bootstraps: BootstrapLocks,
    cutovers: Vec<CutoverEvidence>,
    clear_notices: Vec<PendingNotice>,
    sealed_notices: Vec<SealedNotice>,
    evidence: BootstrapEvidence,
    hold: Option<SigningHold>,
    abandonments: SavedAbandonments,
    mailbox_registrations: Vec<Signed<MailboxRegistration>>,
    lifecycle: SavedLifecycle,
    purged_groups: PurgedGroups,
}

impl Decoded {
    /// The state of a version that holds only `snapshot`.
    fn empty(snapshot: Snapshot) -> Self {
        Self {
            snapshot,
            owners: SavedContacts::new(),
            migrations: SavedMigrations::default(),
            bootstraps: BootstrapLocks::new(),
            cutovers: Vec::new(),
            clear_notices: Vec::new(),
            sealed_notices: Vec::new(),
            evidence: BootstrapEvidence::new(),
            hold: None,
            abandonments: SavedAbandonments::default(),
            mailbox_registrations: Vec::new(),
            lifecycle: SavedLifecycle::new(),
            purged_groups: PurgedGroups::new(),
        }
    }
}

/// The node's checkpoint state, borrowed for encoding. Each field has the
/// name of the matching [`Decoded`] field.
struct Parts<'a, S> {
    snapshot: S,
    owners: SavedContactsRef<'a>,
    migrations: SavedMigrationsRef<'a>,
    bootstraps: &'a BootstrapLocks,
    cutovers: Vec<&'a CutoverEvidence>,
    /// Only versions 10 and 11 hold notices in clear.
    #[cfg(any(test, feature = "test-utils"))]
    clear_notices: Vec<&'a PendingNotice>,
    sealed_notices: Vec<&'a SealedNotice>,
    evidence: BTreeMap<&'a ChannelId, &'a Vec<u8>>,
    hold: &'a Option<SigningHold>,
    abandonments: SavedAbandonmentsRef<'a>,
    mailbox_registrations: Vec<&'a Signed<MailboxRegistration>>,
    lifecycle: SavedLifecycleRef<'a>,
    purged_groups: &'a PurgedGroups,
}

/// Generates `decode_state`, `encode_current_state`, and, for fixtures,
/// `encode_state` from one list of layouts: for each version, the parts its
/// state encodes after the snapshot, in order. The last line is the version
/// [`Node::checkpoint`] writes; only fixtures encode the earlier lines. Both
/// directions then agree on every version.
macro_rules! layouts {
    (
        $($version:pat => ($($part:ident),*);)*
        @current $current:ident => ($($current_part:ident),*);
    ) => {
        fn decode_state(state: &[u8]) -> crate::Result<Decoded> {
            match state.first().copied() {
                $(Some($version) => {
                    let (snapshot, $($part,)*) = decode_strict(state)?;
                    Ok(Decoded { $($part,)* ..Decoded::empty(snapshot) })
                })*
                Some($current) => {
                    let (snapshot, $($current_part,)*) = decode_strict(state)?;
                    Ok(Decoded { $($current_part,)* ..Decoded::empty(snapshot) })
                }
                _ => Err(airc_proto::Error::Invalid("incompatible replica checkpoint").into()),
            }
        }

        fn encode_current_state<S: Serialize>(parts: &Parts<'_, S>) -> crate::Result<Vec<u8>> {
            Ok(encode(&(&parts.snapshot, $(&parts.$current_part,)*))?)
        }

        #[cfg(any(test, feature = "test-utils"))]
        fn encode_state<S: Serialize>(version: u8, parts: &Parts<'_, S>) -> crate::Result<Vec<u8>> {
            match version {
                $($version => Ok(encode(&(&parts.snapshot, $(&parts.$part,)*))?),)*
                $current => encode_current_state(parts),
                _ => Err(airc_proto::Error::Invalid("no layout for this checkpoint version").into()),
            }
        }
    };
}

layouts! {
    VERSION_WITH_ROWS => ();
    VERSION_WITH_OWNERS => (owners);
    VERSION_WITH_MIGRATION_VOTES => (owners, migrations);
    VERSION_WITH_BOOTSTRAP_LOCKS => (owners, migrations, bootstraps);
    VERSION_WITH_CUTOVERS | VERSION_WITHOUT_ANCESTRY => (owners, migrations, bootstraps, cutovers);
    VERSION_WITH_NOTICES => (owners, migrations, bootstraps, cutovers, clear_notices);
    VERSION_WITH_EVIDENCE => (owners, migrations, bootstraps, cutovers, clear_notices, evidence);
    VERSION_WITH_HOLD => (owners, migrations, bootstraps, cutovers, sealed_notices, evidence, hold);
    VERSION_WITH_ABANDONMENTS => (owners, migrations, bootstraps, cutovers, sealed_notices, evidence, hold, abandonments);
    VERSION_WITH_MAILBOX_REGISTRATIONS => (owners, migrations, bootstraps, cutovers, sealed_notices, evidence, hold, abandonments, mailbox_registrations);
    VERSION_WITH_LIFECYCLE => (owners, migrations, bootstraps, cutovers, sealed_notices, evidence, hold, abandonments, mailbox_registrations, lifecycle);
    VERSION_WITH_PURGED_GROUPS | VERSION_WITHOUT_KEY_INDEXES | VERSION_WITH_VIEW_ARRIVALS => (owners, migrations, bootstraps, cutovers, sealed_notices, evidence, hold, abandonments, mailbox_registrations, lifecycle, purged_groups);
    @current VERSION => (owners, migrations, bootstraps, cutovers, sealed_notices, evidence, hold, abandonments, mailbox_registrations, lifecycle, purged_groups);
}

fn decode_checkpoint_state(state: &[u8]) -> crate::Result<Decoded> {
    match state.first().copied() {
        Some(VERSION) => decode_state(state),
        Some(VERSION_WITH_VIEW_ARRIVALS) => order_ids(|| decode_state(state)),
        Some(VERSION_WITHOUT_KEY_INDEXES) => order_ids(|| view_ids(|| decode_state(state))),
        Some(version) if version >= VERSION_WITHOUT_ANCESTRY => {
            order_ids(|| view_ids(|| inline_key_indexes(|| decode_state(state))))
        }
        _ => order_ids(|| {
            view_ids(|| inline_key_indexes(|| inline_ancestry(|| decode_state(state))))
        }),
    }
}

impl Node {
    /// Encodes replica indexes and every held signed envelope, excluding
    /// local secret keys, decrypted bodies, and transient network state.
    pub fn checkpoint(&self) -> crate::Result<Checkpoint> {
        self.write_checkpoint(true, |parts| encode_current_state(parts))
    }

    /// As [`Node::checkpoint`], with only the rows that changed since
    /// [`Node::checkpoint_written`] was last called, and the keys of rows
    /// removed since then. Applied to the store that holds the earlier
    /// checkpoint, it gives the same result as [`Node::checkpoint`].
    pub fn checkpoint_changes(&self) -> crate::Result<Checkpoint> {
        self.write_checkpoint(false, |parts| encode_current_state(parts))
    }

    /// Notes that the driver appended the rows of these newly stored
    /// entries, as [`Node::stored_rows`] gave them, in place of their envelope
    /// records: the next checkpoint does not write them again. Their signed
    /// envelopes leave memory once [`Node::take_outbound`] has sent them
    /// on (ADR 0089).
    pub fn rows_written(&mut self, ids: &[(ChannelId, MsgId)]) {
        for (channel, id) in ids {
            if let Some(replica) = self.channels.get_mut(channel)
                && replica.row_written(id)
            {
                self.written_rows.push((channel.clone(), id.clone()));
            }
        }
    }

    /// Lets the signed envelopes of the entries [`Node::rows_written`]
    /// noted leave memory.
    pub(super) fn release_written_rows(&mut self) {
        for (channel, id) in std::mem::take(&mut self.written_rows) {
            if let Some(replica) = self.channels.get_mut(&channel) {
                replica.release_signed(&id);
            }
        }
    }

    /// Reads the signed envelopes of saved entries back from `rows`, the
    /// rows of the checkpoints this node's driver stores, instead of
    /// keeping them in memory. Call it before [`Node::restore_checkpoint`]:
    /// entries restored then, and entries saved by each later checkpoint,
    /// leave their signed envelopes in their rows (ADR 0089).
    pub fn read_saved_rows(&mut self, rows: std::sync::Arc<dyn crate::SavedRows>) {
        for replica in self
            .channels
            .values_mut()
            .chain(self.retired_channels.values_mut())
        {
            replica.read_saved_rows(&rows);
        }
        self.saved_rows = Some(rows);
    }

    /// Number of held entries whose signed envelope is in memory. For tests
    /// of [`Node::read_saved_rows`].
    #[cfg(any(test, feature = "test-utils"))]
    pub fn signed_envelopes_in_memory(&self) -> usize {
        self.channels.values().map(Channel::signed_in_memory).sum()
    }

    /// The keys of the rows that deleting `channel` removes. For tests.
    #[cfg(any(test, feature = "test-utils"))]
    pub fn row_keys(&self, channel: &ChannelId) -> Vec<Vec<u8>> {
        self.channels
            .get(channel)
            .map_or_default(|replica| replica.row_keys().collect())
    }

    /// The entries of `channel` that no held entry refers to, which new
    /// entries cite as parents. For tests.
    #[cfg(any(test, feature = "test-utils"))]
    pub fn tips(&self, channel: &ChannelId) -> Vec<MsgId> {
        self.channels
            .get(channel)
            .map_or_default(|replica| replica.tips().cloned().collect())
    }

    /// Records that the last [`Node::checkpoint_changes`] is stored.
    pub fn checkpoint_written(&mut self) {
        for replica in self
            .channels
            .values_mut()
            .chain(self.retired_channels.values_mut())
        {
            replica.saved(self.saved_rows.as_ref());
        }
        self.removed_rows.clear();
        self.clear_notices = false;
    }

    /// The one value checkpoint version 3 wrote for this node. For tests of
    /// [`Checkpoint::upgrade`]: nothing else writes that version.
    #[cfg(any(test, feature = "test-utils"))]
    pub fn checkpoint_version_3(&self) -> crate::Result<Vec<u8>> {
        self.ensure_migration_restore_at_startup()?;
        Ok(order_ids(|| {
            view_ids(|| {
                inline_key_indexes(|| {
                    inline_ancestry(|| {
                        crate::channel::version_3_reading(self.saved_rows.clone(), || {
                            encode(&State {
                                version: 3,
                                mailbox: self.mailbox,
                                channels: &self.channels,
                                cursors: &self.cursors,
                                renewing: &self.renewing,
                                subscriptions: &self.subscriptions,
                                retention_retries: &self.retention_retries,
                            })
                        })
                    })
                })
            })
        })?)
    }

    /// Encodes the layout of the earlier checkpoint `version`, 5 to 17, for
    /// a journal upgrade fixture. Fails when the node holds state that
    /// version cannot store.
    #[cfg(any(test, feature = "test-utils"))]
    pub fn checkpoint_at_version(&self, version: u8) -> crate::Result<Checkpoint> {
        let guard = EARLIER_VERSIONS
            .iter()
            .find(|(earlier, _)| *earlier == version)
            .map(|(_, guard)| guard)
            .ok_or(airc_proto::Error::Invalid(
                "no fixture for this checkpoint version",
            ))?;
        guard(self)?;
        // Rows as these versions wrote them, without arrival indices.
        order_ids(|| {
            self.write_checkpoint(true, |parts| {
                self.ensure_version_stores(version)?;
                parts.snapshot.version = version;
                if version == VERSION_WITH_VIEW_ARRIVALS {
                    encode_state(version, parts)
                } else if version == VERSION_WITHOUT_KEY_INDEXES {
                    view_ids(|| encode_state(version, parts))
                } else if version >= VERSION_WITHOUT_ANCESTRY {
                    view_ids(|| inline_key_indexes(|| encode_state(version, parts)))
                } else {
                    view_ids(|| {
                        inline_key_indexes(|| inline_ancestry(|| encode_state(version, parts)))
                    })
                }
            })
        })
    }

    /// Fails when the node holds state the earlier checkpoint `version`
    /// cannot store.
    #[cfg(any(test, feature = "test-utils"))]
    fn ensure_version_stores(&self, version: u8) -> crate::Result<()> {
        if version < VERSION_WITH_EVIDENCE && !self.migrations.evidence_snapshot().is_empty() {
            return Err(airc_proto::Error::Invalid(
                "earlier checkpoint versions cannot store bootstrap evidence",
            )
            .into());
        }
        if version < VERSION_WITH_ABANDONMENTS && !self.migrations.abandonments.is_empty() {
            return Err(airc_proto::Error::Invalid(
                "earlier checkpoint versions cannot store abandoned migrations",
            )
            .into());
        }
        if version < VERSION_WITH_HOLD && self.hold.is_some() {
            return Err(airc_proto::Error::Invalid(
                "earlier checkpoint versions cannot store a signing hold",
            )
            .into());
        }
        if version < VERSION_WITH_MAILBOX_REGISTRATIONS
            && !self.saved_mailbox_registrations().is_empty()
        {
            return Err(airc_proto::Error::Invalid(
                "earlier checkpoint versions cannot store mailbox registrations",
            )
            .into());
        }
        if version < VERSION_WITH_LIFECYCLE && !self.lifecycle.is_empty() {
            return Err(airc_proto::Error::Invalid(
                "earlier checkpoint versions cannot store lifecycle receipts",
            )
            .into());
        }
        Ok(())
    }

    /// Builds the checkpoint, with the state that `encode_state` encodes
    /// from the node's parts. The parts carry [`VERSION`].
    fn write_checkpoint(
        &self,
        all: bool,
        encode_state: impl FnOnce(&mut Parts<'_, StateRef<'_>>) -> crate::Result<Vec<u8>>,
    ) -> crate::Result<Checkpoint> {
        if self.migrations.has_pending() {
            return Err(airc_proto::Error::Invalid(
                "confirm pending migration writes before checkpointing",
            )
            .into());
        }
        let channels: BTreeMap<_, _> = self.channels.iter().chain(&self.retired_channels).collect();
        let mut parts = Parts {
            snapshot: State {
                version: VERSION,
                mailbox: self.mailbox,
                channels: &channels,
                cursors: &self.cursors,
                renewing: &self.renewing,
                subscriptions: &self.subscriptions,
                retention_retries: &self.retention_retries,
            },
            owners: self.contacts.snapshot(),
            migrations: self.migrations.snapshot(),
            bootstraps: self.migrations.bootstrap_snapshot(),
            cutovers: self.cutovers.snapshot(),
            #[cfg(any(test, feature = "test-utils"))]
            clear_notices: self.notices.iter().map(|q| &q.notice).collect(),
            sealed_notices: self.notices.iter().map(|q| &q.sealed).collect(),
            evidence: self.migrations.evidence_snapshot(),
            hold: &self.hold,
            abandonments: self.migrations.abandonments.snapshot(),
            mailbox_registrations: self.saved_mailbox_registrations(),
            lifecycle: self.lifecycle.snapshot(),
            purged_groups: &self.purged_groups,
        };
        let state = encode_state(&mut parts)?;
        let mut rows = BTreeMap::new();
        for replica in channels.values() {
            rows.extend(replica.rows(all)?);
        }
        let removed = if all {
            BTreeSet::new()
        } else {
            self.removed_rows.clone()
        };
        Ok(Checkpoint {
            state,
            rows,
            removed,
        })
    }

    /// Reads committed lifecycle closures from checkpoint metadata and the
    /// journal tail without restoring entry rows or keys.
    pub fn inspect_journal_closures(
        checkpoint: Option<&[u8]>,
        records: &[super::Stored],
    ) -> crate::Result<JournalClosures> {
        let registry = airc_crypto::Registry::default();
        let deleted = super::lifecycle::journal_deletions(records, &registry)?;
        let closed = records
            .iter()
            .filter_map(|record| match record {
                super::Stored::LifecycleReceipt {
                    channel,
                    proof: Some(_),
                    ..
                } => Some(channel.clone()),
                _ => None,
            })
            .collect();
        let mut closures = JournalClosures {
            history_purge_pending: !deleted.is_empty(),
            deleted,
            closed,
        };
        if let Some(state) = checkpoint {
            let decoded = decode_checkpoint_state(state)?;
            let lifecycle = LifecycleReceipts::restore(decoded.lifecycle, &registry)?;
            closures
                .deleted
                .extend(lifecycle.deleted_channels().cloned());
            closures.closed.extend(lifecycle.closed_channels().cloned());
            closures.history_purge_pending = closures
                .deleted
                .iter()
                .any(|channel| !decoded.purged_groups.contains_key(channel));
        }
        Ok(closures)
    }

    /// Restores only the pinned histories in trusted local checkpoint state.
    /// A caller doing a local authority check needs neither entry rows nor
    /// decryption keys. Subsequent owner history records can be replayed
    /// through `restore`.
    pub fn restore_owner_checkpoint(&mut self, state: &[u8]) -> crate::Result<()> {
        self.ensure_migration_restore_at_startup()?;
        let decoded = decode_checkpoint_state(state)?;
        self.contacts = Contacts::restore(decoded.owners, &self.registry)?;
        self.refresh_contact_bindings();
        Ok(())
    }

    /// Restores the pinned owner histories and migration locks into an
    /// offline signing node at startup. Restores lifecycle receipts before
    /// the authority can sign again. Entry rows and channel keys are
    /// unneeded because the caller authenticates the cutover evidence.
    pub fn restore_migration_checkpoint(&mut self, state: &[u8]) -> crate::Result<()> {
        self.ensure_migration_restore_at_startup()?;
        let Decoded {
            snapshot,
            owners,
            migrations,
            bootstraps,
            evidence,
            hold,
            abandonments,
            lifecycle,
            ..
        } = decode_checkpoint_state(state)?;
        self.require_migration_authority()?;
        if snapshot.mailbox {
            return Err(airc_proto::Error::Invalid(
                "a mailbox checkpoint holds no channel migration authority",
            )
            .into());
        }
        let contacts = Contacts::restore(owners, &self.registry)?;
        let migrations = Migrations::from_saved(
            migrations,
            bootstraps,
            evidence,
            abandonments,
            &self.registry,
        )?;
        self.lifecycle = LifecycleReceipts::restore(lifecycle, &self.registry)?;
        self.contacts = contacts;
        self.migrations = migrations;
        self.restore_signing_hold(hold);
        self.refresh_contact_bindings();
        Ok(())
    }

    fn ensure_migration_restore_at_startup(&self) -> crate::Result<()> {
        if !self.migrations.is_empty() || !self.cutovers.is_empty() || !self.lifecycle.is_empty() {
            return Err(airc_proto::Error::Invalid(
                "cannot replace current migration authority state",
            )
            .into());
        }
        Ok(())
    }

    /// Loads this node's trusted local checkpoint after adding its identities
    /// and before restoring records appended since the checkpoint.
    pub fn restore_checkpoint(&mut self, checkpoint: &Checkpoint) -> crate::Result<()> {
        self.ensure_migration_restore_at_startup()?;
        let incompatible = || airc_proto::Error::Invalid("incompatible replica checkpoint");
        if !checkpoint.removed.is_empty() || !self.lifecycle.is_empty() {
            return Err(incompatible().into());
        }
        let Decoded {
            mut snapshot,
            owners,
            migrations,
            bootstraps,
            cutovers,
            clear_notices,
            sealed_notices,
            evidence,
            hold,
            abandonments,
            mailbox_registrations,
            lifecycle,
            purged_groups,
        } = decode_checkpoint_state(&checkpoint.state)?;
        if snapshot.mailbox != self.mailbox {
            return Err(incompatible().into());
        }
        let receipts = LifecycleReceipts::restore(lifecycle, &self.registry)?;
        if purged_groups.keys().any(|channel| {
            snapshot.channels.contains_key(channel) || !receipts.has_tombstone(channel)
        }) {
            return Err(incompatible().into());
        }
        let contacts = Contacts::restore(owners, &self.registry)?;
        let migrations = Migrations::from_saved(
            migrations,
            bootstraps,
            evidence,
            abandonments,
            &self.registry,
        )?;
        if self.mailbox && (!migrations.is_empty() || !cutovers.is_empty()) {
            return Err(incompatible().into());
        }
        for replica in snapshot.channels.values_mut() {
            replica.reserve_checkpoint_entries();
            if let Some(rows) = &self.saved_rows {
                replica.read_saved_rows(rows);
            }
        }
        // Rows the driver wrote with the tail's records are restored as the
        // tail replays: only the entries the state orders come from rows.
        // Since version 19 a row places its entry by arrival index, within
        // the number of entries the state holds; earlier states name them.
        let placed = snapshot.version >= VERSION;
        let ordered: std::collections::HashSet<&MsgId> = if placed {
            std::collections::HashSet::new()
        } else {
            snapshot
                .channels
                .values()
                .flat_map(|replica| replica.ordered_ids())
                .collect()
        };
        // Rows of version 38 leave out their author's key, which a row of
        // the channel holds once (ADR 0089).
        let mut rows = Vec::new();
        let mut authors = std::collections::HashMap::new();
        let mut saved_authors: BTreeMap<ChannelId, Vec<airc_crypto::KeyFingerprint>> =
            BTreeMap::new();
        // Rows of journal version 40 leave out their run's signature, which
        // a row of the channel holds once (ADR 0090).
        let mut runs = std::collections::HashMap::new();
        let mut saved_runs: BTreeMap<ChannelId, Vec<airc_crypto::KeyFingerprint>> = BTreeMap::new();
        for (key, value) in &checkpoint.rows {
            if let Some((channel, run)) = crate::channel::run_row_of(key) {
                let signature: airc_crypto::Signature = airc_proto::decode_strict(value)?;
                runs.insert(run, signature);
                saved_runs.entry(channel).or_default().push(run);
                continue;
            }
            if let Some((channel, author)) = crate::channel::author_row_of(key) {
                let key: airc_crypto::PublicKey = airc_proto::decode_strict(value)?;
                authors.insert(author, key);
                saved_authors.entry(channel).or_default().push(author);
                continue;
            }
            if placed {
                rows.push((key, value));
                continue;
            }
            let id: MsgId = airc_proto::decode_strict(key)?;
            if ordered.contains(&id) {
                rows.push((key, value));
            }
        }
        drop(ordered);
        for (key, value) in rows {
            let (id, entry, arrival) =
                decode_row(key, value, &|author| authors.get(author).cloned(), &|run| {
                    runs.get(run).cloned()
                })?;
            let Some(replica) = snapshot.channels.get_mut(&entry.envelope.channel) else {
                // A version 19 state skips no row by its ID: a row of a
                // channel the tail creates again is left for the tail.
                if placed {
                    continue;
                }
                return Err(incompatible().into());
            };
            if !placed {
                replica.restore_entry(id, entry);
                continue;
            }
            let arrival = arrival.ok_or(airc_proto::Error::Invalid(
                "a version 19 checkpoint row has no arrival index",
            ))?;
            replica.place_restored(arrival, id, entry)?;
        }
        if placed {
            for replica in snapshot.channels.values() {
                replica.check_placed()?;
            }
        }
        for (channel, authors) in saved_authors {
            if let Some(replica) = snapshot.channels.get_mut(&channel) {
                replica.note_saved_authors(authors);
            }
        }
        for (channel, runs) in saved_runs {
            if let Some(replica) = snapshot.channels.get_mut(&channel) {
                replica.note_saved_runs(runs);
            }
        }
        for replica in snapshot.channels.values_mut() {
            replica.finish_restore();
            if !placed {
                replica.rewrite_rows();
            }
        }
        // Startup can pre-join channels from settings before the journal
        // tells it that one of those groups was already purged.
        self.channels
            .retain(|channel, _| !purged_groups.contains_key(channel));
        self.channels.extend(snapshot.channels);
        self.cursors = snapshot.cursors;
        self.renewing = snapshot.renewing;
        self.subscriptions = snapshot.subscriptions;
        self.retention_retries = snapshot.retention_retries;
        self.contacts = contacts;
        self.lifecycle = receipts;
        self.purged_groups = purged_groups;
        self.migrations = migrations;
        self.owner_exchanges = super::owner_exchange::Exchanges::default();
        let deleted: Vec<_> = self
            .channels
            .keys()
            .filter(|id| self.require_not_deleted(id).is_err())
            .cloned()
            .collect();
        for channel in deleted {
            self.retire_channel(&channel);
        }
        self.refresh_contact_bindings();
        for evidence in cutovers {
            self.restore_cutover(evidence)?;
        }
        for (channel, history) in self.lifecycle.archive_boundaries(false) {
            if let Some(replica) = self.channels.get_mut(channel) {
                replica.apply_archive(history.clone());
            }
        }
        let waiting: Vec<_> = self
            .lifecycle
            .archive_boundaries(true)
            .map(|(channel, history)| (channel.clone(), history.clone()))
            .collect();
        for (channel, history) in waiting {
            if let Some(replica) = self.channels.get_mut(&channel) {
                replica.set_pending_archive(Some(history));
                self.recheck_archive_after_history(&channel);
            }
        }
        for (id, replica) in &mut self.channels {
            if !self.replay_deletions.contains(id) {
                replica.restore_keys(&self.kem_secrets, &self.registry);
            }
        }
        self.notices.clear();
        for notice in clear_notices {
            self.restore_clear_notice(notice)?;
        }
        for sealed in sealed_notices {
            self.restore_sealed_notice(sealed);
        }
        self.restore_signing_hold(hold);
        for registration in mailbox_registrations {
            self.restore_mailbox_registration(registration)?;
        }
        Ok(())
    }
}
