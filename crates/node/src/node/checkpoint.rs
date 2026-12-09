//! Checkpoint replica indexes and replay only subsequent journal records.
//!
//! A checkpoint has two parts: the replica state without envelopes, encoded
//! as one value, and one row per held entry. The rows change only when
//! entries do, so a store that keeps them by key writes each entry once.

use std::collections::{BTreeMap, BTreeSet};

use airc_crypto::PublicKey;
use airc_proto::{ChannelId, IdemKey, MsgId, decode_strict, encode};
use serde::{Deserialize, Serialize};

use super::{
    Node,
    contacts::{Contacts, SavedContacts},
    migration::{BootstrapEvidence, BootstrapLocks, Migrations, SavedMigrations},
    migration_unlock::SavedAbandonments,
    revisions::{PendingNotice, SealedNotice},
    signing_hold::SigningHold,
    subchannels::ChannelSubscriptions,
    succession::CutoverEvidence,
};
use crate::acl::inline_ancestry;
use crate::channel::{Channel, Retention, decode_row, row_key, version_3};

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
const VERSION: u8 = 13;

/// A check that fails when the node holds state an earlier version cannot
/// store.
#[cfg(any(test, feature = "test-utils"))]
type Guard = fn(&Node) -> crate::Result<()>;

/// The earlier versions [`Node::checkpoint_at_version`] writes, each with
/// its guard.
#[cfg(any(test, feature = "test-utils"))]
const EARLIER_VERSIONS: [(u8, Guard); 8] = [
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
    /// Converts a version 3 checkpoint to the version 4 state and row layout.
    pub fn upgrade(value: &[u8]) -> crate::Result<Self> {
        if value.first() != Some(&3) {
            return Err(airc_proto::Error::Invalid("not a version 3 replica checkpoint").into());
        }
        let mut snapshot: Snapshot = inline_ancestry(|| version_3(|| decode_strict(value)))?;
        snapshot.version = VERSION_WITH_ROWS;
        let mut rows = BTreeMap::new();
        for replica in snapshot.channels.values() {
            rows.extend(replica.rows(true)?);
        }
        Ok(Self {
            state: inline_ancestry(|| encode(&snapshot))?,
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

/// Checkpoint state of any readable version, with what later versions
/// added empty for earlier ones.
struct Decoded {
    snapshot: Snapshot,
    owners: SavedContacts,
    migrations: SavedMigrations,
    bootstraps: BootstrapLocks,
    cutovers: Vec<CutoverEvidence>,
    notices: Notices,
    evidence: BootstrapEvidence,
    hold: Option<SigningHold>,
    abandonments: SavedAbandonments,
}

/// The waiting moderation notices of a checkpoint: in clear before
/// version 12, sealed from it on.
enum Notices {
    Clear(Vec<PendingNotice>),
    Sealed(Vec<SealedNotice>),
}

fn decode_checkpoint_state(state: &[u8]) -> crate::Result<Decoded> {
    match state.first().copied() {
        Some(
            VERSION_WITHOUT_ANCESTRY
            | VERSION_WITH_NOTICES
            | VERSION_WITH_EVIDENCE
            | VERSION_WITH_HOLD
            | VERSION,
        ) => decode_state(state),
        _ => inline_ancestry(|| decode_state(state)),
    }
}

fn decode_state(state: &[u8]) -> crate::Result<Decoded> {
    let decoded = |snapshot, owners, migrations, bootstraps, cutovers| Decoded {
        snapshot,
        owners,
        migrations,
        bootstraps,
        cutovers,
        notices: Notices::Clear(Vec::new()),
        evidence: BootstrapEvidence::new(),
        hold: None,
        abandonments: SavedAbandonments::default(),
    };
    match state.first().copied() {
        Some(VERSION_WITH_ROWS) => Ok(decoded(
            decode_strict(state)?,
            SavedContacts::new(),
            SavedMigrations::default(),
            BootstrapLocks::new(),
            Vec::new(),
        )),
        Some(VERSION_WITH_OWNERS) => {
            let (snapshot, owners) = decode_strict(state)?;
            Ok(decoded(
                snapshot,
                owners,
                SavedMigrations::default(),
                BootstrapLocks::new(),
                Vec::new(),
            ))
        }
        Some(VERSION_WITH_MIGRATION_VOTES) => {
            let (snapshot, owners, migrations) = decode_strict(state)?;
            Ok(decoded(
                snapshot,
                owners,
                migrations,
                BootstrapLocks::new(),
                Vec::new(),
            ))
        }
        Some(VERSION_WITH_BOOTSTRAP_LOCKS) => {
            let (snapshot, owners, migrations, bootstraps) = decode_strict(state)?;
            Ok(decoded(
                snapshot,
                owners,
                migrations,
                bootstraps,
                Vec::new(),
            ))
        }
        Some(VERSION_WITH_CUTOVERS | VERSION_WITHOUT_ANCESTRY) => {
            let (snapshot, owners, migrations, bootstraps, cutovers) = decode_strict(state)?;
            Ok(decoded(snapshot, owners, migrations, bootstraps, cutovers))
        }
        Some(VERSION_WITH_NOTICES) => {
            let (snapshot, owners, migrations, bootstraps, cutovers, notices) =
                decode_strict(state)?;
            Ok(Decoded {
                notices: Notices::Clear(notices),
                ..decoded(snapshot, owners, migrations, bootstraps, cutovers)
            })
        }
        Some(VERSION_WITH_EVIDENCE) => {
            let (snapshot, owners, migrations, bootstraps, cutovers, notices, evidence) =
                decode_strict(state)?;
            Ok(Decoded {
                notices: Notices::Clear(notices),
                evidence,
                ..decoded(snapshot, owners, migrations, bootstraps, cutovers)
            })
        }
        Some(VERSION_WITH_HOLD) => {
            let (snapshot, owners, migrations, bootstraps, cutovers, notices, evidence, hold) =
                decode_strict(state)?;
            Ok(Decoded {
                notices: Notices::Sealed(notices),
                evidence,
                hold,
                ..decoded(snapshot, owners, migrations, bootstraps, cutovers)
            })
        }
        Some(VERSION) => {
            let (
                snapshot,
                owners,
                migrations,
                bootstraps,
                cutovers,
                notices,
                evidence,
                hold,
                abandonments,
            ) = decode_strict(state)?;
            Ok(Decoded {
                notices: Notices::Sealed(notices),
                evidence,
                hold,
                abandonments,
                ..decoded(snapshot, owners, migrations, bootstraps, cutovers)
            })
        }
        _ => Err(airc_proto::Error::Invalid("incompatible replica checkpoint").into()),
    }
}

impl Node {
    /// Encodes replica indexes and every held signed envelope, excluding
    /// local secret keys, decrypted bodies, and transient network state.
    pub fn checkpoint(&self) -> crate::Result<Checkpoint> {
        self.encode_checkpoint(true, VERSION)
    }

    /// As [`Node::checkpoint`], with only the rows that changed since
    /// [`Node::checkpoint_written`] was last called, and the keys of rows
    /// removed since then. Applied to the store that holds the earlier
    /// checkpoint, it gives the same result as [`Node::checkpoint`].
    pub fn checkpoint_changes(&self) -> crate::Result<Checkpoint> {
        self.encode_checkpoint(false, VERSION)
    }

    /// Records that the last [`Node::checkpoint_changes`] is stored.
    pub fn checkpoint_written(&mut self) {
        for replica in self.channels.values_mut() {
            replica.saved();
        }
        self.removed_rows.clear();
        self.clear_notices = false;
    }

    /// The one value checkpoint version 3 wrote for this node. For tests of
    /// [`Checkpoint::upgrade`]: nothing else writes that version.
    #[cfg(any(test, feature = "test-utils"))]
    pub fn checkpoint_version_3(&self) -> crate::Result<Vec<u8>> {
        self.ensure_migration_restore_at_startup()?;
        Ok(inline_ancestry(|| {
            version_3(|| {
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
        })?)
    }

    /// Encodes the layout of the earlier checkpoint `version`, 5 to 12, for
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
        self.encode_checkpoint(true, version)
    }

    fn encode_checkpoint(&self, all: bool, version: u8) -> crate::Result<Checkpoint> {
        if self.migrations.has_pending() {
            return Err(airc_proto::Error::Invalid(
                "confirm pending migration writes before checkpointing",
            )
            .into());
        }
        if version < VERSION_WITH_EVIDENCE && !self.migrations.evidence_snapshot().is_empty() {
            return Err(airc_proto::Error::Invalid(
                "earlier checkpoint versions cannot store bootstrap evidence",
            )
            .into());
        }
        if version < VERSION && !self.migrations.abandonments.is_empty() {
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
        let clear: Vec<&PendingNotice> = self.notices.iter().map(|q| &q.notice).collect();
        let sealed: Vec<&SealedNotice> = self.notices.iter().map(|q| &q.sealed).collect();
        let snapshot = State {
            version,
            mailbox: self.mailbox,
            channels: &self.channels,
            cursors: &self.cursors,
            renewing: &self.renewing,
            subscriptions: &self.subscriptions,
            retention_retries: &self.retention_retries,
        };
        let owners = self.contacts.snapshot();
        let encode_state = || match version {
            VERSION_WITH_OWNERS => encode(&(snapshot, owners)),
            VERSION_WITH_MIGRATION_VOTES => encode(&(snapshot, owners, self.migrations.snapshot())),
            VERSION_WITH_BOOTSTRAP_LOCKS => encode(&(
                snapshot,
                owners,
                self.migrations.snapshot(),
                self.migrations.bootstrap_snapshot(),
            )),
            VERSION_WITH_CUTOVERS | VERSION_WITHOUT_ANCESTRY => encode(&(
                snapshot,
                owners,
                self.migrations.snapshot(),
                self.migrations.bootstrap_snapshot(),
                self.cutovers.snapshot(),
            )),
            VERSION_WITH_NOTICES => encode(&(
                snapshot,
                owners,
                self.migrations.snapshot(),
                self.migrations.bootstrap_snapshot(),
                self.cutovers.snapshot(),
                &clear,
            )),
            VERSION_WITH_EVIDENCE => encode(&(
                snapshot,
                owners,
                self.migrations.snapshot(),
                self.migrations.bootstrap_snapshot(),
                self.cutovers.snapshot(),
                &clear,
                self.migrations.evidence_snapshot(),
            )),
            VERSION_WITH_HOLD => encode(&(
                snapshot,
                owners,
                self.migrations.snapshot(),
                self.migrations.bootstrap_snapshot(),
                self.cutovers.snapshot(),
                &sealed,
                self.migrations.evidence_snapshot(),
                &self.hold,
            )),
            _ => encode(&(
                snapshot,
                owners,
                self.migrations.snapshot(),
                self.migrations.bootstrap_snapshot(),
                self.cutovers.snapshot(),
                &sealed,
                self.migrations.evidence_snapshot(),
                &self.hold,
                self.migrations.abandonments.snapshot(),
            )),
        };
        let state = if version >= VERSION_WITHOUT_ANCESTRY {
            encode_state()?
        } else {
            inline_ancestry(encode_state)?
        };
        let mut rows = BTreeMap::new();
        for replica in self.channels.values() {
            rows.extend(replica.rows(all)?);
        }
        let removed = if all {
            BTreeSet::new()
        } else {
            self.removed_rows
                .iter()
                .map(row_key)
                .collect::<airc_proto::Result<_>>()?
        };
        Ok(Checkpoint {
            state,
            rows,
            removed,
        })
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
    /// offline signing node at startup. Entry rows and channel keys are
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
        self.contacts = contacts;
        self.migrations = migrations;
        self.restore_signing_hold(hold);
        self.refresh_contact_bindings();
        Ok(())
    }

    fn ensure_migration_restore_at_startup(&self) -> crate::Result<()> {
        if !self.migrations.is_empty() || !self.cutovers.is_empty() {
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
        if !checkpoint.removed.is_empty() {
            return Err(incompatible().into());
        }
        let Decoded {
            mut snapshot,
            owners,
            migrations,
            bootstraps,
            cutovers,
            notices,
            evidence,
            hold,
            abandonments,
        } = decode_checkpoint_state(&checkpoint.state)?;
        if snapshot.mailbox != self.mailbox {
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
        for (key, value) in &checkpoint.rows {
            let (id, entry) = decode_row(key, value)?;
            let replica = snapshot
                .channels
                .get_mut(&entry.envelope.channel)
                .ok_or_else(incompatible)?;
            replica.restore_entry(id, entry);
        }
        self.channels.extend(snapshot.channels);
        self.cursors = snapshot.cursors;
        self.renewing = snapshot.renewing;
        self.subscriptions = snapshot.subscriptions;
        self.retention_retries = snapshot.retention_retries;
        self.contacts = contacts;
        self.migrations = migrations;
        self.owner_exchanges = super::owner_exchange::Exchanges::default();
        self.refresh_contact_bindings();
        for replica in self.channels.values_mut() {
            replica.restore_keys(&self.kem_secrets, &self.registry);
        }
        for evidence in cutovers {
            self.restore_cutover(evidence)?;
        }
        self.notices.clear();
        match notices {
            Notices::Clear(notices) => {
                for notice in notices {
                    self.restore_clear_notice(notice)?;
                }
            }
            Notices::Sealed(notices) => {
                for sealed in notices {
                    self.restore_sealed_notice(sealed);
                }
            }
        }
        self.restore_signing_hold(hold);
        Ok(())
    }
}
