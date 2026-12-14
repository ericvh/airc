//! Journal append, upgrade, checkpoint, and replay.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use airc_node::{Checkpoint, JournalClosures, Node, PreparedLifecycleReceipt, Stored};
use airc_proto::{ChannelId, MsgId, decode_strict, encode};

use airc_state::{Error, Paths, io_at};

/// One bounded scan of opaque local journal keys. A page may contain no
/// matching records and still have a continuation.
pub struct IntroductionPage {
    /// Authenticated rows for this actor. Recheck each row before acting.
    pub records: Vec<airc_node::introduction::IntroductionRecord>,
    /// Last key examined, when a further page might exist.
    pub next: Option<[u8; 48]>,
}

/// State needed to restore a node from the journal.
pub struct JournalContents {
    /// Latest replica checkpoint, if any.
    pub checkpoint: Option<airc_node::Checkpoint>,
    /// Records written after the checkpoint.
    pub records: Vec<Stored>,
    /// Reads the journal's checkpoint rows back for the node, so that it
    /// keeps no saved signed envelope in memory (ADR 0089).
    pub rows: Option<Arc<dyn airc_node::SavedRows>>,
}

/// The rows of a journal's checkpoints, read on a connection of their own.
struct StoreRows(airc_store::RowReader);

impl airc_node::SavedRows for StoreRows {
    fn row(&self, key: &[u8]) -> Option<Vec<u8>> {
        self.0.row(key).ok().flatten()
    }

    fn read(&self, key: &[u8]) -> Result<Option<Vec<u8>>, airc_node::RowUnreadable> {
        self.0.row(key).map_err(|error| {
            tracing::warn!(%error, "a checkpoint row could not be read");
            airc_node::RowUnreadable
        })
    }
}

impl JournalContents {
    /// Replay the checkpoint and tail, then release the encoded rows before
    /// the driver starts serving. A mailbox can otherwise retain them until
    /// the end of its long-running task.
    pub fn restore(self, node: &mut Node) -> airc_node::Result<()> {
        if let Some(rows) = self.rows {
            node.read_saved_rows(rows);
        }
        node.restore_journal(self.checkpoint.as_ref(), self.records)?;
        drop(self.checkpoint);
        node.restored();
        Ok(())
    }
}

/// The result of checking a proof and committing any receipt evidence.
#[derive(Debug, PartialEq, Eq)]
pub enum LifecycleReceiptOutcome {
    /// The proof established authority now or already had a durable receipt.
    Authorized,
    /// The archive still needs its history boundary checked.
    AwaitingHistory,
    /// The proof did not establish the requested decision. Conflict evidence may have committed.
    Refused(airc_node::Error),
}

/// What [`Journal::rehearse`] found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rehearsal {
    /// Format version of the journal; `None` without a journal.
    pub found: Option<u32>,
    /// Format version this build writes.
    pub reads: u32,
    /// Name of the copy the next [`Journal::open`] keeps of the journal as
    /// it is, when it will upgrade it.
    pub backup: Option<String>,
}

/// Prefix of the directory a rehearsal upgrades a copy of the journal in.
const REHEARSAL_PREFIX: &str = ".journal-check-";
/// File inside a rehearsal directory that its rehearsal holds locked.
const REHEARSAL_LOCK: &str = "lock";
/// File in the state directory held locked while a rehearsal directory is
/// made and locked, and while stale ones are removed, so that no cleanup
/// sees a new directory before its rehearsal holds it.
const REHEARSALS_LOCK: &str = ".journal-check.lock";

/// Fewest tail records that make a checkpoint due.
pub(crate) const CHECKPOINT_INTERVAL: usize = 256;
/// A checkpoint rewrites the replica state, which grows with the entries
/// held; it is due after this fraction of them, so that the rewrite costs
/// about the same per record however long the history.
pub(crate) const CHECKPOINT_FRACTION: usize = 16;
const COMPACTION_RETRY_DELAY: Duration = Duration::from_secs(5);
const FIRST_LIFECYCLE_VERSION: u32 = 33;
const PURGE_KEY: &[u8] = b"journal/lifecycle-purge";

#[derive(Clone, Copy, Eq, PartialEq)]
enum HistoryPurge {
    Idle,
    /// A durable marker was left by an earlier process. Inspect the node.
    Resume,
    Checkpoint,
    Compact,
}

enum Compaction {
    Idle,
    Pending,
    RetryAfter(Instant),
}

/// Envelopes, fork proofs, and local renewal policies in the order stored.
///
/// The records are kept in the SQLite database `journal.db`
/// ([`airc_store::Log`]), each the canonical encoding of a [`Stored`]. An
/// append is one transaction, flushed to the device before it returns, so
/// an interrupted one leaves no part of itself. A checkpoint stores the
/// node's replica state and the entry rows that changed since the previous
/// one.
///
/// Appends and checkpoints run on the caller's thread. Compaction started by
/// [`Journal::compact_if_due`] runs on a thread of its own; the log's lock
/// orders it with appends and checkpoints.
pub struct Journal {
    path: PathBuf,
    log: Arc<Mutex<airc_store::Log>>,
    tail_len: usize,
    compaction: Compaction,
    history_purge: HistoryPurge,
    purge_retry_at: Option<Instant>,
    /// The compaction running on its own thread, if any.
    compacting: Option<JoinHandle<Result<(), Error>>>,
}

impl Journal {
    /// Opens the journal and returns its records. A database of an earlier
    /// format version, from [`airc_store::OLDEST`] on, is first brought to
    /// the current one; the store keeps a copy of it as it was. A database
    /// of any other version, a damaged one, and one holding a record that
    /// does not decode are refused.
    pub fn open(paths: &Paths) -> Result<(Self, JournalContents), Error> {
        Self::refuse_earlier_file(paths)?;
        Self::remove_stale_rehearsals(&paths.dir);
        Self::open_at(paths.journal())
    }

    /// Removes the directories of rehearsals that no process runs any
    /// more, such as one whose `daemon check` was killed at its time limit.
    /// A rehearsal holds the lock file of its directory until it ends; a
    /// directory without a lock file is stale too. Failures are ignored:
    /// the next call tries again.
    pub fn remove_stale_rehearsals(dir: &Path) {
        let Ok(_guard) = Self::lock_rehearsals(dir) else {
            return;
        };
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            if !entry
                .file_name()
                .to_string_lossy()
                .starts_with(REHEARSAL_PREFIX)
            {
                continue;
            }
            let path = entry.path();
            let lock = std::fs::OpenOptions::new()
                .write(true)
                .open(path.join(REHEARSAL_LOCK));
            match lock {
                Ok(file) if file.try_lock().is_ok() => {
                    let _ = std::fs::remove_dir_all(&path);
                }
                Ok(_) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    let _ = std::fs::remove_dir_all(&path);
                }
                Err(_) => {}
            }
        }
    }

    /// The journal file of versions before the database. Starting without
    /// its entries would write new ones at log positions already used.
    fn refuse_earlier_file(paths: &Paths) -> Result<(), Error> {
        let earlier = paths.dir.join("journal");
        if earlier.exists() {
            return Err(Error::Malformed(earlier));
        }
        Ok(())
    }

    /// Checks the format version without changing the journal, including
    /// while a daemon has it open. A journal that needs an upgrade is copied,
    /// upgraded and read on the copy, and the copy is removed.
    pub fn rehearse(paths: &Paths) -> Result<Rehearsal, Error> {
        Self::refuse_earlier_file(paths)?;
        let path = paths.journal();
        let found = airc_store::inspect(&path)?;
        if found.is_some_and(|found| found < airc_store::VERSION) {
            Self::remove_stale_rehearsals(&paths.dir);
            let (scratch, _lock) = Self::rehearsal_dir(&paths.dir)?;
            let trial = scratch.path().join("journal.db");
            airc_store::copy(&path, &trial)?;
            Self::open_at(trial)?;
        }
        Ok(Rehearsal {
            found,
            reads: airc_store::VERSION,
            backup: found
                .filter(|found| *found < airc_store::VERSION)
                .map(|found| format!("journal.db{}", airc_store::backup_suffix(found))),
        })
    }

    /// Holds the lock that orders making rehearsal directories with
    /// removing stale ones, until the returned file is dropped.
    fn lock_rehearsals(dir: &Path) -> Result<std::fs::File, Error> {
        airc_state::upgrade::lock(&dir.join(REHEARSALS_LOCK))
    }

    /// A new rehearsal directory in `dir` and its lock file, held locked.
    fn rehearsal_dir(dir: &Path) -> Result<(tempfile::TempDir, std::fs::File), Error> {
        let _guard = Self::lock_rehearsals(dir)?;
        let scratch = tempfile::Builder::new()
            .prefix(REHEARSAL_PREFIX)
            .tempdir_in(dir)
            .map_err(io_at(dir))?;
        let path = scratch.path().join(REHEARSAL_LOCK);
        let file = airc_state::upgrade::lock(&path)?;
        Ok((scratch, file))
    }

    fn open_at(path: PathBuf) -> Result<(Self, JournalContents), Error> {
        // What this crate stores changed with these versions of the store.
        let mut upgrade = |from: u32, mut held: airc_store::Contents| match from {
            // 17: one checkpoint value with every entry inside the replica
            // state. 18: the state, and a row for each entry.
            17 => {
                if let Some(value) = held.checkpoint.take() {
                    let checkpoint = airc_node::Checkpoint::upgrade(&value)
                        .map_err(|error| format!("the replica checkpoint: {error}"))?;
                    held.checkpoint = Some(checkpoint.state);
                    held.rows = checkpoint.rows.into_iter().collect();
                }
                Ok(held)
            }
            _ => Err("this build holds no upgrade from that version".to_owned()),
        };
        let (log, held) = airc_store::Log::open_upgrading(&path, &mut upgrade)?;
        let rows: Arc<dyn airc_node::SavedRows> = Arc::new(StoreRows(log.row_reader()?));
        let records = held
            .records
            .iter()
            .map(|record| decode_strict(record).map_err(|_| Error::Malformed(path.clone())))
            .collect::<Result<Vec<Stored>, Error>>()?;
        let tail_len = records.len();
        let history_purge = if log.private(PURGE_KEY)?.is_some() {
            HistoryPurge::Resume
        } else {
            HistoryPurge::Idle
        };
        Ok((
            Self {
                path,
                log: Arc::new(Mutex::new(log)),
                tail_len,
                compaction: Compaction::Idle,
                history_purge,
                purge_retry_at: None,
                compacting: None,
            },
            JournalContents {
                checkpoint: held.checkpoint.map(|state| airc_node::Checkpoint {
                    state,
                    rows: held.rows.into_iter().collect(),
                    removed: BTreeSet::new(),
                }),
                records,
                rows: Some(rows),
            },
        ))
    }

    /// Restores journaled owner evidence without reading entry rows or
    /// upgrading the journal. Version [`airc_store::STATE_AND_TAIL_SINCE`] first stored owner histories.
    pub fn restore_owner_evidence(paths: &Paths, node: &mut Node) -> Result<(), Error> {
        Self::refuse_earlier_file(paths)?;
        let path = paths.journal();
        if !airc_store::inspect(&path)?
            .is_some_and(|version| version >= airc_store::STATE_AND_TAIL_SINCE)
        {
            return Ok(());
        }
        let malformed = || Error::Malformed(path.clone());
        let held = airc_store::read_state_and_tail(&path)?;
        if let Some(state) = held.checkpoint {
            node.restore_owner_checkpoint(&state)
                .map_err(|_| malformed())?;
        }
        for bytes in held.records {
            let record = decode_strict(&bytes).map_err(|_| malformed())?;
            if matches!(record, Stored::OwnerHistory { .. }) {
                node.restore(record).map_err(|_| malformed())?;
            }
        }
        Ok(())
    }

    /// Appends records and flushes them to the device.
    pub fn append(&mut self, records: &[Stored]) -> Result<(), Error> {
        self.append_with_private(records, None)
    }

    /// Appends records as [`Journal::append`] does, with each envelope
    /// record, whose channel and ID `ids` gives in order, written as the
    /// entry's checkpoint row and a record that names the row: each entry
    /// is written once (ADR 0089).
    pub fn append_entries(
        &mut self,
        node: &mut Node,
        records: &[Stored],
        ids: &[(ChannelId, MsgId)],
    ) -> Result<(), Error> {
        let malformed = || Error::Malformed(self.path.clone());
        let mut ids = ids.iter();
        let mut rows = Vec::new();
        let mut written = Vec::new();
        let encoded = records
            .iter()
            .map(|record| {
                if record.envelope().is_some() {
                    let (channel, id) = ids.next().ok_or_else(malformed)?;
                    if let Some(entry_rows) = node.stored_rows(record, channel, id) {
                        rows.extend(entry_rows.map_err(|_| malformed())?);
                        written.push((channel.clone(), id.clone()));
                        return encode(&Stored::SavedEnvelope(id.clone())).map_err(|_| malformed());
                    }
                }
                encode(record).map_err(|_| malformed())
            })
            .collect::<Result<Vec<Vec<u8>>, Error>>()?;
        if encoded.is_empty() {
            return Ok(());
        }
        self.log().append_with_rows(
            encoded.iter().map(Vec::as_slice),
            rows.iter()
                .map(|(key, value)| airc_store::Change::Put(key, value)),
            None,
        )?;
        self.tail_len = self.tail_len.saturating_add(encoded.len());
        node.rows_written(&written);
        Ok(())
    }

    /// Commits private local updates and node records together.
    pub fn append_with_private<'state>(
        &mut self,
        records: &[Stored],
        private: impl IntoIterator<Item = airc_store::Change<'state>>,
    ) -> Result<(), Error> {
        self.append_records(records, private)
    }

    fn append_records<'record, 'state>(
        &mut self,
        records: impl IntoIterator<Item = &'record Stored>,
        private: impl IntoIterator<Item = airc_store::Change<'state>>,
    ) -> Result<(), Error> {
        let mut records = records.into_iter().peekable();
        let mut private = private.into_iter().peekable();
        if records.peek().is_none() && private.peek().is_none() {
            return Ok(());
        }
        let encoded = records
            .map(|record| encode(record).map_err(|_| Error::Malformed(self.path.clone())))
            .collect::<Result<Vec<Vec<u8>>, Error>>()?;
        self.log()
            .append_with_private(encoded.iter().map(Vec::as_slice), private)?;
        self.tail_len = self.tail_len.saturating_add(encoded.len());
        Ok(())
    }

    /// Records a lifecycle receipt after the node's earlier queued records
    /// in the same transaction. A refused proof can still contribute
    /// conflict evidence. A failed append leaves the queued records and
    /// the receipt state available for recovery.
    pub fn record_lifecycle_receipt(
        &mut self,
        node: &mut Node,
        channel: &ChannelId,
        proof: &[u8],
    ) -> Result<LifecycleReceiptOutcome, Error> {
        let prepared = node.prepare_lifecycle_receipt(channel, proof);
        self.commit_lifecycle_receipt(node, prepared)
    }

    /// Records a proof received through an authenticated invitation route.
    /// This may commit a receipt for a group with no local replica.
    pub fn record_invitation_lifecycle_receipt(
        &mut self,
        node: &mut Node,
        channel: &ChannelId,
        proof: &[u8],
    ) -> Result<LifecycleReceiptOutcome, Error> {
        let prepared = node.prepare_invitation_lifecycle_receipt(channel, proof);
        self.commit_lifecycle_receipt(node, prepared)
    }

    fn commit_lifecycle_receipt(
        &mut self,
        node: &mut Node,
        prepared: airc_node::Result<PreparedLifecycleReceipt>,
    ) -> Result<LifecycleReceiptOutcome, Error> {
        let prepared = match prepared {
            Ok(prepared) => prepared,
            Err(error) => return Ok(LifecycleReceiptOutcome::Refused(error)),
        };
        if let Some(record) = prepared.record {
            let retention_changed = node
                .pending_records()
                .iter()
                .any(|entry| matches!(entry, Stored::Retention { .. }));
            if prepared.changes_history {
                // Revoke frames from the previous history before commit.
                // Sync can regenerate them if the write fails.
                node.invalidate_outbound();
            }
            if let Stored::LifecycleReceipt {
                channel,
                proof: Some(_),
                ..
            } = &record
            {
                node.invalidate_lifecycle_reply(channel);
            }
            tracing::debug!(name: "lifecycle_receipt_committing", "committing lifecycle receipt");
            self.append_records(
                node.pending_records()
                    .iter()
                    .chain(std::iter::once(&record)),
                None,
            )?;
            tracing::debug!(name: "lifecycle_receipt_committed", "committed lifecycle receipt");
            node.take_stored();
            node.restore(record)
                .map_err(|_| Error::Malformed(self.path.clone()))?;
            if node.take_compaction_request() || retention_changed {
                self.checkpoint(node)?;
            } else {
                self.checkpoint_if_due(node)?;
            }
            if !node.has_retired_history() {
                self.compact_if_due();
            }
        }
        Ok(match prepared.authority {
            Ok(()) if prepared.waiting_for_history => LifecycleReceiptOutcome::AwaitingHistory,
            Ok(()) => LifecycleReceiptOutcome::Authorized,
            Err(error) => LifecycleReceiptOutcome::Refused(error),
        })
    }

    /// Reads the deleted groups and pending journal purge state.
    pub fn inspect_history_purge(paths: &Paths) -> Result<(BTreeSet<ChannelId>, bool), Error> {
        let closures = Self::inspect_closures(paths)?;
        Ok((closures.deleted, closures.history_purge_pending))
    }

    /// Reads selected group closures without opening replica rows or upgrading
    /// the journal. The caller holds the stopped daemon's state directory lock
    /// through snapshot capture.
    pub fn inspect_closures(paths: &Paths) -> Result<JournalClosures, Error> {
        let path = paths.journal();
        if airc_store::inspect(&path)?.is_none_or(|version| version < FIRST_LIFECYCLE_VERSION) {
            return Ok(JournalClosures::default());
        }
        let (state, marker) = airc_store::read_state_and_tail_with_private(&path, PURGE_KEY)?;
        let records = state
            .records
            .iter()
            .map(|record| decode_strict(record).map_err(|_| Error::Malformed(path.clone())))
            .collect::<Result<Vec<Stored>, Error>>()?;
        let mut closures = Node::inspect_journal_closures(state.checkpoint.as_deref(), &records)
            .map_err(|_| Error::Malformed(path.clone()))?;
        closures.history_purge_pending |= marker.is_some();
        Ok(closures)
    }

    /// Whether lifecycle reclamation still has a durable journal marker.
    pub fn history_purge_pending(&self) -> bool {
        self.history_purge != HistoryPurge::Idle
    }

    /// Replaces retired replica history with its proof and routing evidence.
    /// The marker outlives both the checkpoint and any blocked compaction.
    pub(crate) fn maintain_history_purge(&mut self, node: &mut Node) {
        if self
            .purge_retry_at
            .is_some_and(|retry| Instant::now() < retry)
        {
            return;
        }
        if let Err(error) = self.checkpoint_retired_history(node) {
            self.purge_retry_at = Some(Instant::now() + COMPACTION_RETRY_DELAY);
            tracing::warn!(%error, "deleted history checkpoint failed; will retry");
        } else {
            self.purge_retry_at = None;
        }
    }

    fn checkpoint_retired_history(&mut self, node: &mut Node) -> Result<(), Error> {
        if node.has_retired_history() {
            if self.history_purge == HistoryPurge::Idle {
                // Commit the marker before removing any checkpoint rows.
                self.append_with_private(
                    &[],
                    Some(airc_store::Change::Put(PURGE_KEY, b"pending")),
                )?;
            }
            self.history_purge = HistoryPurge::Checkpoint;
            node.purge_retired_history();
        }
        if self.history_purge == HistoryPurge::Checkpoint {
            self.checkpoint(node)?;
            tracing::debug!(name: "history_purge_checkpointed", "checkpointed retired history removal");
            self.history_purge = HistoryPurge::Compact;
        }
        if self.history_purge == HistoryPurge::Resume {
            // No retired replica was restored. The checkpoint committed;
            // reclamation or removal of the marker was interrupted.
            self.history_purge = HistoryPurge::Compact;
            self.compaction = Compaction::Pending;
        }
        Ok(())
    }

    fn complete_history_purge(&mut self) -> Result<(), Error> {
        if self.history_purge == HistoryPurge::Compact
            && matches!(self.compaction, Compaction::Idle)
        {
            self.append_with_private(&[], Some(airc_store::Change::Delete(PURGE_KEY)))?;
            self.history_purge = HistoryPurge::Idle;
        }
        Ok(())
    }

    /// Replaces private state and keeps reclamation pending until SQLite
    /// has compacted the journal after the replacement transaction.
    pub fn replace_private_for_purge(&mut self, key: &[u8], value: &[u8]) -> Result<(), Error> {
        self.append_with_private(
            &[],
            [
                airc_store::Change::Put(key, value),
                airc_store::Change::Put(PURGE_KEY, b"pending"),
            ],
        )?;
        if self.history_purge != HistoryPurge::Checkpoint {
            self.history_purge = HistoryPurge::Compact;
        }
        self.compaction = Compaction::Pending;
        Ok(())
    }

    /// Examine at most sixteen candidate rows without exposing a list of
    /// other participants or changing the database. Keep the cursor local.
    /// Rescan from the start to pick up concurrent inserts behind the cursor.
    pub fn introduction_page(
        &self,
        reader: &airc_node::introduction::IntroductionReader<'_>,
        after: Option<&[u8; 48]>,
    ) -> Result<airc_node::Result<IntroductionPage>, Error> {
        const LIMIT: u16 = 16;
        let rows = self.log().private_page(
            after,
            LIMIT,
            airc_node::introduction::MAX_INTRODUCTION_ROW_BYTES,
        )?;
        let next = rows.get(usize::from(LIMIT) - 1).map(|row| row.key);
        let mut records = Vec::new();
        for row in rows {
            let Some(bytes) = row.value else { continue };
            match reader.identify(&row.key, &bytes) {
                Ok(Some(record)) => records.push(record),
                Ok(None) => {}
                Err(error) => return Ok(Err(error)),
            }
        }
        Ok(Ok(IntroductionPage { records, next }))
    }

    /// Continue a rediscovered exchange without the initial start token.
    /// Always reread the current row and require a matching durable commit.
    pub fn resume_introduction(
        &mut self,
        node: &mut Node,
        handle: &airc_node::introduction::SavedIntroduction,
        action: airc_node::introduction::Action<'_>,
        now_ms: u64,
    ) -> Result<airc_node::Result<airc_node::introduction::Progress>, Error> {
        let key = handle.journal_key();
        let Some(prior) = self.private(&key)? else {
            return Ok(Err(
                airc_proto::Error::Invalid("unknown introduction").into()
            ));
        };
        let prepared = match node.prepare_saved_introduction(handle, action, &prior, now_ms) {
            Ok(prepared) => prepared,
            Err(error) => return Ok(Err(error)),
        };
        prepared.commit(|next| Ok(self.log().commit_private(&key, Some(&prior), next, None)?))
    }

    /// Advances the local introducer's exchange in one durable conditional
    /// write. The outer error is a journal failure and stops the driver.
    /// An inner refusal leaves the existing exchange available for retry.
    pub fn coordinate_introduction(
        &mut self,
        node: &mut Node,
        handle: &airc_node::introduction::Introduction,
        action: airc_node::introduction::Action<'_>,
        now_ms: u64,
    ) -> Result<airc_node::Result<airc_node::introduction::Progress>, Error> {
        let key = handle.journal_key();
        let prior = self.private(&key)?;
        let prepared = match node.prepare_introduction(handle, action, prior.as_deref(), now_ms) {
            Ok(prepared) => prepared,
            Err(error) => return Ok(Err(error)),
        };
        prepared.commit(|next| {
            Ok(self
                .log()
                .commit_private(&key, prior.as_deref(), next, None)?)
        })
    }

    /// Silently block this introducer for this local recipient. Even
    /// an already prepared approval or delivery must check the marker.
    /// A duplicate leaves the existing block intact.
    pub fn block_introducer(
        &mut self,
        node: &Node,
        handle: &airc_node::introduction::RecipientRequest,
    ) -> Result<airc_node::Result<()>, Error> {
        let key = match node.introduction_block_key(handle) {
            Ok(key) => key,
            Err(error) => return Ok(Err(error)),
        };
        self.log().compare_exchange_private(&key, None, &[1])?;
        Ok(Ok(()))
    }

    /// Persist a verified request, choice or delivery before returning any
    /// decision, relay or contact. A journal error stops the driver.
    pub fn respond_to_introduction(
        &mut self,
        node: &mut Node,
        handle: &airc_node::introduction::RecipientRequest,
        action: airc_node::introduction::Response<'_>,
        now_ms: u64,
    ) -> Result<airc_node::Result<airc_node::introduction::ResponseStatus>, Error> {
        use airc_node::introduction::{Response, ResponseStatus};
        if !matches!(
            action,
            Response::Decline | Response::Dismiss | Response::Acknowledge(_)
        ) {
            let marker = match node.introduction_block_key(handle) {
                Ok(key) => key,
                Err(error) => return Ok(Err(error)),
            };
            if self.private(&marker)?.is_some() {
                return Ok(Ok(ResponseStatus::Blocked));
            }
        }
        let key = handle.journal_key();
        let prior = self.private(&key)?;
        let prepared = match node.prepare_response(handle, action, prior.as_deref(), now_ms) {
            Ok(prepared) => prepared,
            Err(error) => return Ok(Err(error)),
        };
        prepared.commit(|next, unless| {
            Ok(self
                .log()
                .commit_private(&key, prior.as_deref(), next, unless)?)
        })
    }

    /// Looks up state held alongside the journal for its local driver.
    pub fn private(&self, key: &[u8]) -> Result<Option<Vec<u8>>, Error> {
        Ok(self.log().private(key)?)
    }

    /// After a restore from a journal an earlier build wrote: when it held
    /// moderation notices in clear ([`Node::holds_clear_notices`]), writes
    /// a checkpoint, which holds them sealed and replaces the records and
    /// the checkpoint that held them, and compacts the journal, which
    /// overwrites the freed pages and truncates the write-ahead log.
    /// Returns whether it did. A compaction that a reader blocks, such as
    /// `daemon backup` or `daemon check`, is left to
    /// [`Journal::compact_if_due`] to retry, with a warning; until then the
    /// freed pages and the write-ahead log can still hold the clear
    /// records. Upgrade copies from before version 29 still hold them as
    /// the earlier build wrote them.
    pub fn replace_clear_notices(&mut self, node: &mut Node) -> Result<bool, Error> {
        if !node.holds_clear_notices() {
            return Ok(false);
        }
        self.checkpoint(node)?;
        self.compact_or_warn();
        Ok(true)
    }

    /// Periodically replaces the tail with the node's current replica state.
    pub fn checkpoint_if_due(&mut self, node: &mut Node) -> Result<(), Error> {
        if self.checkpoint_due_after(node, 0) {
            self.checkpoint(node)?;
        }
        Ok(())
    }

    /// Whether the tail including this event reaches the larger of the
    /// minimum interval and the proportional interval.
    pub(crate) fn checkpoint_due_after(&self, node: &Node, additional: usize) -> bool {
        // Most driver events append nothing. Avoid walking every channel
        // until the tail can possibly qualify for a checkpoint.
        let len = self.tail_len.saturating_add(additional);
        len >= CHECKPOINT_INTERVAL && len >= node.held_entries() / CHECKPOINT_FRACTION
    }

    /// Writes a checkpoint that subsumes all records in the tail: the
    /// node's replica state and the entries that changed since the last one.
    pub fn checkpoint(&mut self, node: &mut Node) -> Result<(), Error> {
        let changes = node
            .checkpoint_changes()
            .map_err(|_| Error::Malformed(self.path.clone()))?;
        self.write_checkpoint(node, &changes)
    }

    fn write_checkpoint(&mut self, node: &mut Node, changes: &Checkpoint) -> Result<(), Error> {
        let removed = changes
            .removed
            .iter()
            .map(|key| airc_store::Change::Delete(key));
        let rows = changes
            .rows
            .iter()
            .map(|(key, value)| airc_store::Change::Put(key, value));
        self.log().checkpoint(&changes.state, removed.chain(rows))?;
        node.checkpoint_written();
        self.tail_len = 0;
        if matches!(self.compaction, Compaction::Idle) {
            self.compaction = Compaction::Pending;
        }
        Ok(())
    }

    fn log(&self) -> MutexGuard<'_, airc_store::Log> {
        self.log.lock().expect("journal log")
    }

    /// Reclaims the pages a checkpoint freed and truncates the write-ahead
    /// log, if a checkpoint was written since the last successful call.
    /// Waits for a compaction running on its own thread first.
    /// A failure leaves the space in the file; the next call tries again.
    pub fn compact(&mut self) -> Result<(), Error> {
        self.finish_compacting(true);
        if !matches!(self.compaction, Compaction::Idle) {
            self.log().compact()?;
            self.compaction = Compaction::Idle;
        }
        self.complete_history_purge()
    }

    /// Starts pending compaction on a thread of its own unless one is
    /// running or a recent failure delayed the retry. Returns at once.
    pub fn compact_if_due(&mut self) {
        self.finish_compacting(false);
        if self.compacting.is_some()
            || matches!(self.compaction, Compaction::Idle)
            || matches!(self.compaction, Compaction::RetryAfter(at) if Instant::now() < at)
        {
            return;
        }
        let log = Arc::clone(&self.log);
        let started = std::thread::Builder::new()
            .name("journal compaction".to_owned())
            .spawn(move || {
                let log = log.lock().expect("journal log");
                log.compact().map_err(Error::from)
            });
        match started {
            // A checkpoint written while this runs makes compaction pending again.
            Ok(handle) => {
                self.compaction = Compaction::Idle;
                self.compacting = Some(handle);
            }
            Err(error) => self.compaction_failed(&io_at(&self.path)(error)),
        }
    }

    /// Attempts pending compaction immediately, including during shutdown.
    /// A failure produces a warning and delays retries by `compact_if_due`.
    pub fn compact_or_warn(&mut self) {
        if let Err(error) = self.compact() {
            self.compaction_failed(&error);
        }
    }

    /// Collects the outcome of a compaction on its own thread once it has
    /// ended, or waits for it to end when `wait` is set.
    fn finish_compacting(&mut self, wait: bool) {
        let Some(handle) = self
            .compacting
            .take_if(|handle| wait || handle.is_finished())
        else {
            return;
        };
        let outcome = handle.join().unwrap_or_else(|_| {
            Err(io_at(&self.path)(std::io::Error::other(
                "the compaction thread panicked",
            )))
        });
        if let Err(error) = outcome.and_then(|()| self.complete_history_purge()) {
            self.compaction_failed(&error);
        }
    }

    fn compaction_failed(&mut self, error: &Error) {
        self.compaction = Compaction::RetryAfter(Instant::now() + COMPACTION_RETRY_DELAY);
        tracing::warn!(%error, "database compaction failed");
    }
}

impl Drop for Journal {
    /// Closes the database only after a compaction in progress has ended.
    fn drop(&mut self) {
        if let Some(handle) = self.compacting.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::fixtures::{retry_key, seeded_node};

    fn scratch(name: &str) -> (tempfile::TempDir, Paths) {
        let temp = tempfile::Builder::new()
            .prefix(&format!("airc-journal-{name}-"))
            .tempdir()
            .unwrap();
        let paths = Paths::at(temp.path().join("state"));
        (temp, paths)
    }
    use airc_crypto::{Registry, suites::Classic};
    use airc_proto::Content;

    fn deletion_proof(node: &Node, channel: &ChannelId, seed: &[u8]) -> Vec<u8> {
        let (secret, _) = node
            .registry()
            .get(Classic::ID)
            .unwrap()
            .sig_keygen(&mut airc_crypto::SeededEntropy::new(seed))
            .unwrap();
        crate::fixtures::deletion_proof(node, channel, &secret)
    }

    #[test]
    fn lifecycle_receipt_commits_after_queued_entries_and_survives_checkpoint() {
        for (retention_changed, checkpoint_before_deletion) in
            [(false, false), (true, false), (false, true)]
        {
            let (_directory, paths) = scratch("lifecycle-receipt");
            fs::create_dir_all(&paths.dir).unwrap();
            let seed = b"lifecycle receipt";
            let (mut node, me) = seeded_node(seed);
            let channel = node
                .create_channel(&me, "Lifecycle", &[], retry_key(1), 1)
                .unwrap();
            if retention_changed {
                node.set_retention(&channel, Some(1), retry_key(2)).unwrap();
            }
            let proof = deletion_proof(&node, &channel, seed);
            let (mut journal, _) = Journal::open(&paths).unwrap();
            let id = node
                .send(
                    &me,
                    &channel,
                    airc_proto::Content::text("Before deletion"),
                    None,
                    retry_key(4),
                    2,
                )
                .unwrap();
            if checkpoint_before_deletion {
                journal.checkpoint(&mut node).unwrap();
                node.take_stored();
            }
            assert_eq!(node.lifecycle_proof(&channel), None);
            let pending = node.pending_records().to_vec();
            assert!(
                node.prepare_lifecycle_receipt(&channel, &proof)
                    .unwrap()
                    .record
                    .is_some()
            );
            assert_eq!(node.lifecycle_proof(&channel), None);
            assert_eq!(node.pending_records(), pending);
            assert_eq!(
                journal
                    .record_lifecycle_receipt(&mut node, &channel, &proof)
                    .unwrap(),
                LifecycleReceiptOutcome::Authorized,
            );
            assert!(node.pending_records().is_empty());
            assert_eq!(node.lifecycle_proof(&channel), Some(proof.as_slice()));
            drop(journal);

            let (mut journal, contents) = Journal::open(&paths).unwrap();
            let (mut replayed, me) = seeded_node(seed);
            assert_eq!(
                contents.checkpoint.is_some(),
                retention_changed || checkpoint_before_deletion
            );
            if retention_changed {
                assert!(contents.records.is_empty());
            } else {
                assert_eq!(contents.records[..pending.len()], pending);
                assert!(matches!(
                    contents.records.last(),
                    Some(Stored::LifecycleReceipt { .. })
                ));
            }
            if checkpoint_before_deletion {
                let checkpoint = contents.checkpoint.as_ref();
                let (mut no_tombstone, _) = seeded_node(seed);
                no_tombstone.restore_journal(checkpoint, vec![]).unwrap();
                assert!(
                    no_tombstone
                        .history_entry(&me, &channel, &id, 3)
                        .unwrap()
                        .is_some()
                );

                // Stop between loading the checkpoint and applying the
                // tombstone. The lookahead must already have skipped keys.
                let (mut interrupted, _) = seeded_node(seed);
                let mut tail = vec![Stored::MigrationBootstrapPin { bootstrap: vec![] }];
                tail.extend(contents.records.iter().cloned());
                assert!(interrupted.restore_journal(checkpoint, tail).is_err());
                assert!(interrupted.lifecycle_proof(&channel).is_none());
                assert!(
                    interrupted
                        .history_entry(&me, &channel, &id, 3)
                        .unwrap()
                        .is_none()
                );
            }
            replayed
                .restore_journal(contents.checkpoint.as_ref(), contents.records)
                .unwrap();
            assert_eq!(replayed.lifecycle_proof(&channel), Some(proof.as_slice()));
            assert_eq!(
                replayed.history_entry(&me, &channel, &id, 3).map(|_| ()),
                Err(airc_node::Error::DeletedChannel),
            );
            assert!(replayed.export(&channel, &id).is_none());
            assert_eq!(
                replayed.send(
                    &me,
                    &channel,
                    airc_proto::Content::text("After deletion"),
                    None,
                    retry_key(3),
                    3
                ),
                Err(airc_node::Error::DeletedChannel)
            );
            assert!(
                replayed
                    .prepare_lifecycle_receipt(&channel, &proof)
                    .unwrap()
                    .record
                    .is_none()
            );
            journal.checkpoint(&mut replayed).unwrap();
            drop(journal);

            let (_, contents) = Journal::open(&paths).unwrap();
            let (mut restored, _) = seeded_node(seed);
            assert!(contents.records.is_empty());
            restored
                .restore_journal(contents.checkpoint.as_ref(), contents.records)
                .unwrap();
            assert_eq!(restored.lifecycle_proof(&channel), Some(proof.as_slice()));
            assert!(restored.export(&channel, &id).is_none());
        }
    }

    #[test]
    fn a_keyless_mailbox_records_and_serves_a_deletion_after_restart() {
        use airc_crypto::SeededEntropy;
        use airc_net::PeerId;
        use airc_node::MemberAdmission;
        use airc_proto::{HistoryAccess, Role, TransportKind};

        fn mailbox() -> Node {
            Node::new_mailbox(
                Registry::default(),
                PeerId(b"mailbox".to_vec()),
                TransportKind::InMemory,
                Box::new(SeededEntropy::new(b"mailbox")),
            )
        }

        fn synchronize(a: &mut Node, b: &mut Node, start_ms: u64) {
            for now in start_ms..start_ms + 6 {
                a.sync(b.peer_id(), now).unwrap();
                b.sync(a.peer_id(), now).unwrap();
                loop {
                    let left = a.take_outbox();
                    let right = b.take_outbox();
                    if left.is_empty() && right.is_empty() {
                        break;
                    }
                    for packet in left {
                        b.handle(&packet, now);
                    }
                    for packet in right {
                        a.handle(&packet, now);
                    }
                }
            }
        }

        let seed = b"owner";
        let (mut owner, root) = seeded_node(seed);
        let (mut member, reader) = seeded_node(b"member");
        let mut broker = mailbox();
        let channel = owner
            .create_channel(&root, "Shared", &[], retry_key(1), 1)
            .unwrap();
        owner
            .grant(
                &root,
                &channel,
                MemberAdmission {
                    subject: &reader,
                    kem_key: &member.kem_key(&reader).unwrap(),
                    chain: &[],
                    role: Role::Reader,
                    history: HistoryAccess::Full,
                },
                retry_key(2),
                2,
            )
            .unwrap();
        owner
            .set_mailbox(&root, &channel, broker.peer_id(), true, retry_key(3), 3)
            .unwrap();
        member.join(&channel);
        broker.join(&channel);
        synchronize(&mut owner, &mut member, 10);
        synchronize(&mut owner, &mut broker, 20);

        let proof = deletion_proof(&owner, &channel, seed);
        let receipt = owner.prepare_lifecycle_receipt(&channel, &proof).unwrap();
        receipt.authority.unwrap();
        owner.restore(receipt.record.unwrap()).unwrap();
        synchronize(&mut owner, &mut broker, 30);
        assert!(broker.lifecycle_proof(&channel).is_none());

        let (_directory, paths) = scratch("mailbox-lifecycle-proof");
        fs::create_dir_all(&paths.dir).unwrap();
        let (mut journal, _) = Journal::open(&paths).unwrap();
        let stored = broker.take_stored();
        crate::driver::record(&mut journal, &mut broker, &stored).unwrap();
        assert_eq!(broker.lifecycle_proof(&channel), Some(proof.as_slice()));
        assert!(!broker.has_retired_history());
        journal.checkpoint(&mut broker).unwrap();
        drop(journal);

        let (_, saved) = Journal::open(&paths).unwrap();
        let mut restored = mailbox();
        restored
            .restore_journal(saved.checkpoint.as_ref(), saved.records)
            .unwrap();
        synchronize(&mut restored, &mut member, 40);
        assert!(member.lifecycle_proof(&channel).is_none());
        let (_directory, paths) = scratch("member-lifecycle-proof");
        fs::create_dir_all(&paths.dir).unwrap();
        let (mut journal, _) = Journal::open(&paths).unwrap();
        let stored = member.take_stored();
        crate::driver::record(&mut journal, &mut member, &stored).unwrap();
        assert_eq!(member.lifecycle_proof(&channel), Some(proof.as_slice()));
        assert!(!member.has_retired_history());
    }

    #[test]
    fn deletion_purge_resumes_before_checkpoint_and_before_compaction() {
        use airc_proto::{AclOp, Body, Envelope};

        fn includes_history(paths: &Paths, ciphertext: &[u8]) -> bool {
            [paths.journal(), paths.dir.join("journal.db-wal")]
                .iter()
                .filter_map(|path| fs::read(path).ok())
                .any(|bytes| {
                    ciphertext.windows(16).any(|fragment| {
                        bytes
                            .windows(fragment.len())
                            .any(|window| window == fragment)
                    })
                })
        }

        let (_directory, paths) = scratch("deletion-purge");
        fs::create_dir_all(&paths.dir).unwrap();
        let seed = b"deletion purge";
        let (mut node, me) = seeded_node(seed);
        let deleted = node
            .create_channel(&me, "Retired group", &[], retry_key(1), 1)
            .unwrap();
        let proof = deletion_proof(&node, &deleted, seed);
        let genesis = node
            .pending_records()
            .iter()
            .find_map(Stored::envelope)
            .unwrap();
        let genesis = Envelope::open(genesis, node.registry()).unwrap().envelope;
        let Body::Acl(AclOp::Create(_, keys)) = genesis.body else {
            panic!("expected genesis")
        };
        let wrap = &keys.wraps[0].ciphertext;
        assert!(wrap.len() >= 16);
        let live = node
            .create_channel(&me, "Other group", &[], retry_key(2), 1)
            .unwrap();
        let message = node
            .send(
                &me,
                &deleted,
                Content::text("private report"),
                None,
                retry_key(3),
                2,
            )
            .unwrap();
        let live_message = node
            .send(
                &me,
                &live,
                Content::text("retained report"),
                None,
                retry_key(4),
                2,
            )
            .unwrap();
        let signed = node.export(&deleted, &message).unwrap();
        let envelope = Envelope::open(&signed, node.registry()).unwrap().envelope;
        let encrypted = &envelope.body.sealed().unwrap().ciphertext;
        assert!(encrypted.len() >= 16);

        let (mut journal, _) = Journal::open(&paths).unwrap();
        assert_eq!(
            journal
                .record_lifecycle_receipt(&mut node, &deleted, &proof)
                .unwrap(),
            LifecycleReceiptOutcome::Authorized
        );
        let older = node.checkpoint_at_version(15).unwrap();
        journal.write_checkpoint(&mut node, &older).unwrap();
        journal
            .append_with_private(&[], Some(airc_store::Change::Put(PURGE_KEY, b"pending")))
            .unwrap();
        assert!(includes_history(&paths, encrypted));
        assert!(includes_history(&paths, wrap));
        drop(journal);

        let (mut journal, contents) = Journal::open(&paths).unwrap();
        let (mut node, _) = seeded_node(seed);
        node.restore_journal(contents.checkpoint.as_ref(), contents.records)
            .unwrap();
        assert!(node.has_retired_history());
        assert!(journal.history_purge_pending());
        let reader = rusqlite::Connection::open_with_flags(
            paths.journal(),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        reader.execute_batch("BEGIN").unwrap();
        let rows: i64 = reader
            .query_row("SELECT count(*) FROM rows", [], |row| row.get(0))
            .unwrap();
        assert!(rows > 2);
        journal.checkpoint_retired_history(&mut node).unwrap();
        assert!(!node.has_retired_history());
        assert!(journal.history_purge_pending());
        assert!(includes_history(&paths, encrypted));
        assert!(includes_history(&paths, wrap));
        let Err(Error::Store(error)) = journal.compact() else {
            panic!("the held reader must block compaction");
        };
        assert!(matches!(
            error.downcast_ref::<airc_store::Error>(),
            Some(airc_store::Error::Busy(_))
        ));
        assert!(journal.history_purge_pending());
        assert!(journal.private(PURGE_KEY).unwrap().is_some());
        assert_eq!(
            Journal::inspect_history_purge(&paths).unwrap(),
            (BTreeSet::from([deleted.clone()]), true),
        );
        assert!(includes_history(&paths, encrypted));
        assert!(includes_history(&paths, wrap));
        drop(reader);
        drop(journal);

        let (mut journal, contents) = Journal::open(&paths).unwrap();
        let (mut node, _) = seeded_node(seed);
        node.join(&deleted);
        let checkpoint = contents.checkpoint.as_ref().unwrap();
        assert!(contents.records.is_empty());
        assert_eq!(
            checkpoint
                .rows
                .keys()
                .filter(|key| Checkpoint::is_entry_row(key))
                .count(),
            2,
            "only the live group and its message remain"
        );
        assert_eq!(
            checkpoint.rows.len(),
            3,
            "and the row of the live group's author's key, not the deleted group's"
        );
        node.restore_journal(Some(checkpoint), contents.records)
            .unwrap();
        assert!(!node.has_retired_history());
        assert_eq!(node.lifecycle_proof(&deleted), Some(proof.as_slice()));
        assert!(
            node.verify_lifecycle_proof_authority(&deleted, &proof)
                .is_ok()
        );
        assert!(node.export(&live, &live_message).is_some());
        assert_eq!(
            node.history_entry(&me, &deleted, &message, 3).map(|_| ()),
            Err(airc_node::Error::DeletedChannel)
        );
        assert!(journal.history_purge_pending());
        journal.checkpoint_retired_history(&mut node).unwrap();
        journal.compact().unwrap();
        assert!(!journal.history_purge_pending());
        assert!(!includes_history(&paths, encrypted));
        assert!(!includes_history(&paths, wrap));
        assert_eq!(
            Journal::inspect_history_purge(&paths).unwrap(),
            (BTreeSet::from([deleted]), false),
        );
        drop(journal);

        let (journal, _) = Journal::open(&paths).unwrap();
        assert!(!journal.history_purge_pending());
    }

    #[derive(Default)]
    struct JournalSizes {
        database: u64,
        wal: u64,
        combined: u64,
    }

    impl JournalSizes {
        fn read(paths: &Paths) -> Self {
            let database = fs::metadata(paths.journal()).unwrap().len();
            let wal = match fs::metadata(paths.dir.join("journal.db-wal")) {
                Ok(file) => file.len(),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => 0,
                Err(error) => panic!("journal WAL size: {error}"),
            };
            Self {
                database,
                wal,
                combined: database + wal,
            }
        }

        fn observe(&mut self, sample: Self) {
            self.database = self.database.max(sample.database);
            self.wal = self.wal.max(sample.wal);
            self.combined = self.combined.max(sample.combined);
        }
    }

    #[test]
    #[ignore = "release benchmark of journal sizes, checkpoint writes, and open time"]
    fn benchmark_journal_growth() {
        let messages = std::env::var("AIRC_JOURNAL_MESSAGES").map_or(5_000, |value| {
            value
                .parse::<u64>()
                .expect("positive AIRC_JOURNAL_MESSAGES")
        });
        assert!(messages > 0, "AIRC_JOURNAL_MESSAGES must be positive");

        let (_temp, paths) = scratch("journal-benchmark");
        fs::create_dir_all(&paths.dir).unwrap();
        let (mut node, me) = seeded_node(b"journal benchmark");
        let (mut journal, _) = Journal::open(&paths).unwrap();
        let channel = node
            .create_channel(&me, "journal", &[], retry_key(0), 1)
            .unwrap();
        let mut peak = JournalSizes::default();
        let mut checkpoint_bytes = 0;
        let mut checkpoint_time = Duration::ZERO;
        let mut checkpoints = 0;

        for sent in 1..=messages {
            node.send(
                &me,
                &channel,
                Content::text(format!("message {sent}")),
                None,
                retry_key(sent),
                1 + sent,
            )
            .unwrap();
            let records = node.take_stored();
            if journal.checkpoint_due_after(&node, records.len()) {
                let start = Instant::now();
                let changes = node.checkpoint_changes().unwrap();
                journal.write_checkpoint(&mut node, &changes).unwrap();
                checkpoint_time += start.elapsed();
                checkpoint_bytes += changes.state.len()
                    + changes
                        .rows
                        .iter()
                        .map(|(key, value)| key.len() + value.len())
                        .sum::<usize>();
                checkpoints += 1;
                peak.observe(JournalSizes::read(&paths));
                journal.compact().unwrap();
                peak.observe(JournalSizes::read(&paths));
            } else {
                journal.append(&records).unwrap();
                peak.observe(JournalSizes::read(&paths));
            }
        }

        let end = JournalSizes::read(&paths);
        let tail = journal.tail_len;
        drop(journal);
        let start = Instant::now();
        let (_journal, contents) = Journal::open(&paths).unwrap();
        let open_time = start.elapsed();
        assert_eq!(contents.records.len(), tail);
        assert_eq!(contents.checkpoint.is_some(), checkpoints > 0);
        let (mut restored, _) = seeded_node(b"journal benchmark");
        let start = Instant::now();
        if let Some(checkpoint) = &contents.checkpoint {
            restored.restore_checkpoint(checkpoint).unwrap();
        }
        let restored_checkpoint = start.elapsed();
        for record in contents.records {
            restored.restore(record).unwrap();
        }
        restored.restored();
        let replay_time = start.elapsed().checked_sub(restored_checkpoint).unwrap();
        println!(
            "messages={messages} checkpoints={checkpoints} tail_records={tail} \
             database_bytes={} wal_bytes={} peak_database_bytes={} peak_wal_bytes={} \
             peak_combined_bytes={} checkpoint_bytes={checkpoint_bytes} checkpoint_ms={:.3} \
             open_ms={:.3} restore_checkpoint_ms={:.3} replay_ms={:.3}",
            end.database,
            end.wal,
            peak.database,
            peak.wal,
            peak.combined,
            checkpoint_time.as_secs_f64() * 1_000.0,
            open_time.as_secs_f64() * 1_000.0,
            restored_checkpoint.as_secs_f64() * 1_000.0,
            replay_time.as_secs_f64() * 1_000.0,
        );
    }

    /// Times the journal work of the daemon's flush: append, checkpoint when
    /// due, and compaction, inline or on its own thread.
    #[test]
    #[ignore = "release benchmark of the time journal flushes hold the caller's thread"]
    fn benchmark_compaction_on_caller_thread() {
        let messages = std::env::var("AIRC_JOURNAL_MESSAGES").map_or(20_000, |value| {
            value.parse::<u64>().expect("AIRC_JOURNAL_MESSAGES")
        });
        for background in [false, true] {
            let (_temp, paths) = scratch("compaction-benchmark");
            fs::create_dir_all(&paths.dir).unwrap();
            let (mut node, me) = seeded_node(b"compaction benchmark");
            let (mut journal, _) = Journal::open(&paths).unwrap();
            let channel = node
                .create_channel(&me, "journal", &[], retry_key(0), 1)
                .unwrap();
            let (mut flush, mut flush_max) = (Duration::ZERO, Duration::ZERO);
            let (mut compact, mut compact_max) = (Duration::ZERO, Duration::ZERO);
            for sent in 1..=messages {
                node.send(
                    &me,
                    &channel,
                    Content::text(format!("message {sent}")),
                    None,
                    retry_key(sent),
                    1 + sent,
                )
                .unwrap();
                let start = Instant::now();
                let records = node.take_stored();
                if journal.checkpoint_due_after(&node, records.len()) {
                    journal.checkpoint(&mut node).unwrap();
                } else {
                    journal.append(&records).unwrap();
                }
                let compacting = Instant::now();
                if background {
                    journal.compact_if_due();
                } else {
                    journal.compact_or_warn();
                }
                let end = Instant::now();
                flush += end - start;
                flush_max = flush_max.max(end - start);
                compact += end - compacting;
                compact_max = compact_max.max(end - compacting);
            }
            journal.compact().unwrap();
            let ms = |duration: Duration| duration.as_secs_f64() * 1_000.0;
            println!(
                "compaction={} messages={messages} flush_ms={:.3} flush_max_ms={:.3} \
                 compact_on_caller_ms={:.3} compact_on_caller_max_ms={:.3}",
                if background { "thread" } else { "inline" },
                ms(flush),
                ms(flush_max),
                ms(compact),
                ms(compact_max),
            );
        }
    }

    #[test]
    fn overlapping_rehearsals_leave_the_previous_journal_unchanged() {
        let (_temp, paths) = scratch("journal-rehearsal");
        fs::create_dir_all(&paths.dir).unwrap();
        drop(Journal::open(&paths).unwrap());
        let path = paths.journal();
        let mut old = fs::read(&path).unwrap();
        // Versions 18 and 19 have identical layouts. The empty database
        // holds no records in a newer format. SQLite stores user_version
        // as a big-endian integer at offset 60 in the database header.
        assert_eq!(&old[..16], b"SQLite format 3\0");
        old[60..64].copy_from_slice(&18u32.to_be_bytes());
        fs::write(&path, &old).unwrap();
        let ready = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            for _ in 0..2 {
                scope.spawn(|| {
                    ready.wait();
                    let result = Journal::rehearse(&paths).unwrap();
                    assert_eq!(result.found, Some(18));
                    assert_eq!(result.backup.as_deref(), Some("journal.db.v18"));
                });
            }
        });
        assert_eq!(fs::read(&path).unwrap(), old);
        assert!(fs::read_dir(&paths.dir).unwrap().all(|entry| {
            !entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".journal-check-")
        }));
        assert!(!paths.dir.join("journal.db.v18").exists());
        drop(Journal::open(&paths).unwrap());
        assert_eq!(
            airc_store::inspect(&path).unwrap(),
            Some(airc_store::VERSION)
        );
        assert_eq!(
            airc_store::inspect(&paths.dir.join("journal.db.v18")).unwrap(),
            Some(18)
        );
    }
}
