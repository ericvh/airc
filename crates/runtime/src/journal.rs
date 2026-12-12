//! Journal append, upgrade, checkpoint, and replay.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use airc_node::{Checkpoint, JournalClosures, Node, PreparedLifecycleReceipt, Stored};
use airc_proto::{ChannelId, decode_strict, encode};

use airc_state::{Error, Paths, io_at};

/// State needed to restore a node from the journal.
pub struct JournalContents {
    /// Latest replica checkpoint, if any.
    pub checkpoint: Option<airc_node::Checkpoint>,
    /// Records written after the checkpoint.
    pub records: Vec<Stored>,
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
const CHECKPOINT_INTERVAL: usize = 256;
/// A checkpoint rewrites the replica state, which grows with the entries
/// held; it is due after this fraction of them, so that the rewrite costs
/// about the same per record however long the history.
const CHECKPOINT_FRACTION: usize = 16;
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
            self.append_records(
                node.pending_records()
                    .iter()
                    .chain(std::iter::once(&record)),
                None,
            )?;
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
        if self.checkpoint_due(node) {
            self.checkpoint(node)?;
        }
        Ok(())
    }

    /// Whether the tail holds the larger of [`CHECKPOINT_INTERVAL`] records
    /// and one [`CHECKPOINT_FRACTION`]th of the entries `node` holds.
    fn checkpoint_due(&self, node: &Node) -> bool {
        self.tail_len >= CHECKPOINT_INTERVAL.max(node.held_entries() / CHECKPOINT_FRACTION)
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
    use crate::fixtures::{envelope, retry_key, seeded_node};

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
            checkpoint.rows.len(),
            2,
            "only the live group and its message remain"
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

    #[test]
    fn previous_migration_journals_keep_checkpoints_and_tail() {
        for (version, checkpoint_version) in [
            (22, 5),
            (23, 6),
            (24, 7),
            (25, 8),
            (26, 9),
            (27, 10),
            (28, 11),
            (29, 12),
            (30, 13),
            (32, 14),
            (33, 15),
        ] {
            check_migration_journal_upgrade(version, checkpoint_version);
        }
    }

    fn check_migration_journal_upgrade(version: u32, checkpoint_version: u8) {
        let (_directory, paths) = scratch("migration-journal-upgrade");
        fs::create_dir_all(&paths.dir).unwrap();
        let (mut node, me) = seeded_node(b"migration journal upgrade");
        let (mut journal, _) = Journal::open(&paths).unwrap();
        let channel = node
            .create_channel(&me, "prior channel", &[], retry_key(1), 1)
            .unwrap();
        journal.append(&node.take_stored()).unwrap();
        let previous_vote =
            (checkpoint_version >= 6).then(|| legacy_vote(&mut node, &channel, &me));
        let old_checkpoint = node.checkpoint_at_version(checkpoint_version).unwrap();
        assert_eq!(old_checkpoint.state.first(), Some(&checkpoint_version));
        journal
            .write_checkpoint(&mut node, &old_checkpoint)
            .unwrap();
        let next = node
            .send(
                &me,
                &channel,
                Content::text("after the old checkpoint"),
                None,
                retry_key(2),
                2,
            )
            .unwrap();
        journal.append(&node.take_stored()).unwrap();
        journal.compact().unwrap();
        drop(journal);

        // Both old versions share the SQL layout with the current build.
        // The checkpoint uses the selected legacy layout and the tail uses
        // an envelope record both readers support.
        let path = paths.journal();
        let mut database = fs::read(&path).unwrap();
        assert_eq!(&database[..16], b"SQLite format 3\0");
        database[60..64].copy_from_slice(&version.to_be_bytes());
        fs::write(&path, database).unwrap();

        let (mut restored, me) = seeded_node(b"migration journal upgrade");
        Journal::restore_owner_evidence(&paths, &mut restored).unwrap();
        assert_eq!(airc_store::inspect(&path).unwrap(), Some(version));
        let (mut upgraded, contents) = Journal::open(&paths).unwrap();
        let checkpoint = contents.checkpoint.unwrap();
        assert_eq!(checkpoint.state, old_checkpoint.state);
        assert_eq!(checkpoint.rows, old_checkpoint.rows);
        restored.restore_checkpoint(&checkpoint).unwrap();
        assert_eq!(contents.records.len(), 1);
        for record in contents.records {
            restored.restore(record).unwrap();
        }
        restored.restored();
        let messages = restored.read(&me, &channel, 0, 8).unwrap();
        assert!(messages.iter().any(|item| item.id == next));
        if let Some((proposal, secret, vote)) = previous_vote {
            assert_eq!(
                restored.endorse_migration(&proposal, &secret).unwrap(),
                vote
            );
            let mut competing = proposal;
            competing.roster = competing.history.clone();
            assert!(
                restored
                    .prepare_migration_vote(&competing, &secret)
                    .is_err()
            );
        }
        upgraded.checkpoint(&mut restored).unwrap();
        drop(upgraded);
        let (_, contents) = Journal::open(&paths).unwrap();
        assert_eq!(contents.checkpoint.unwrap().state.first(), Some(&16));
        assert!(contents.records.is_empty());
        assert_eq!(
            airc_store::inspect(&path).unwrap(),
            Some(airc_store::VERSION)
        );
        assert_eq!(
            airc_store::inspect(&paths.dir.join(format!("journal.db.v{version}"))).unwrap(),
            Some(version)
        );
    }

    fn legacy_vote(
        node: &mut Node,
        channel: &airc_proto::ChannelId,
        owner: &airc_crypto::PublicKey,
    ) -> (
        airc_proto::migration::MigrationProposal,
        airc_crypto::SecretKey,
        airc_proto::migration::MigrationVote,
    ) {
        use airc_crypto::SeededEntropy;
        use airc_proto::ChannelId;
        use airc_proto::migration::{
            MigrationOwner, MigrationPolicy, MigrationProposal, MigrationVoter,
        };

        let registry = Registry::default();
        let suite = registry.get(Classic::ID).unwrap();
        let (secret, _) = suite
            .sig_keygen(&mut SeededEntropy::new(b"migration journal upgrade"))
            .unwrap();
        let policy = MigrationPolicy::new(
            channel.clone(),
            1,
            0,
            vec![MigrationVoter {
                owner: MigrationOwner::Legacy(owner.clone()),
                authority: owner.clone(),
            }],
            &registry,
        )
        .unwrap();
        let proposal = MigrationProposal {
            source: channel.clone(),
            policy: policy.id(&registry).unwrap(),
            previous: None,
            acl: vec![airc_proto::MsgId(suite.hash(&[b"legacy ACL"]))],
            history: suite.hash(&[b"legacy history"]),
            successor: ChannelId::Group(suite.hash(&[b"successor"])),
            successor_version: airc_proto::MAX_ENVELOPE_VERSION,
            roster: suite.hash(&[b"successor roster"]),
        };
        let pin = node
            .prepare_migration_policy(&proposal.policy, &policy)
            .unwrap()
            .unwrap();
        node.restore(pin).unwrap();
        let lock = node
            .prepare_migration_vote(&proposal, &secret)
            .unwrap()
            .unwrap();
        node.restore(lock).unwrap();
        let vote = node.endorse_migration(&proposal, &secret).unwrap();
        (proposal, secret, vote)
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
            journal.append(&node.take_stored()).unwrap();
            peak.observe(JournalSizes::read(&paths));
            if journal.checkpoint_due(&node) {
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
                journal.append(&node.take_stored()).unwrap();
                journal.checkpoint_if_due(&mut node).unwrap();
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
    fn journal_checkpoints_restore_the_node_that_wrote_them() {
        let (_paths_temp, paths) = scratch("journal-checkpoints");
        fs::create_dir_all(&paths.dir).unwrap();
        let (mut node, me) = seeded_node(b"journal checkpoints");
        let (mut journal, _) = Journal::open(&paths).unwrap();
        let channel = node
            .create_channel(&me, "journal", &[], retry_key(0), 1)
            .unwrap();
        let mut sent = 0u64;
        for _round in 0..3 {
            for _ in 0..CHECKPOINT_INTERVAL + 50 {
                sent += 1;
                let text = format!("message {sent}");
                node.send(
                    &me,
                    &channel,
                    Content::text(text),
                    None,
                    retry_key(sent),
                    1 + sent,
                )
                .unwrap();
                journal.append(&node.take_stored()).unwrap();
                journal.checkpoint_if_due(&mut node).unwrap();
                journal.compact().unwrap();
            }
            node.ack(&me, &channel, sent / 2);
            drop(journal);

            let (reopened, contents) = Journal::open(&paths).unwrap();
            journal = reopened;
            assert!(contents.checkpoint.is_some());
            assert!(!contents.records.is_empty(), "the tail is replayed");
            let (mut restored, _) = seeded_node(b"journal checkpoints");
            restored
                .restore_checkpoint(&contents.checkpoint.unwrap())
                .unwrap();
            for record in contents.records {
                restored.restore(record).unwrap();
            }
            restored.restored();
            restored.ack(&me, &channel, sent / 2);
            assert!(
                restored.checkpoint().unwrap() == node.checkpoint().unwrap(),
                "the restored node encodes another checkpoint"
            );
            let read =
                |node: &mut Node| format!("{:?}", node.read(&me, &channel, 0, usize::MAX).unwrap());
            assert_eq!(read(&mut restored), read(&mut node));
        }
        let size = |name: &str| fs::metadata(paths.dir.join(name)).map_or(0, |m| m.len());
        let held: usize = node.checkpoint().unwrap().rows.values().map(Vec::len).sum();
        assert!(
            size("journal.db") < 3 * held as u64,
            "{} bytes on disk for {held} bytes of entries",
            size("journal.db")
        );
        assert!(size("journal.db-wal") <= 1 << 20);
        let _ = fs::remove_dir_all(&paths.dir);
    }

    /// Whether any of `files` holds `needle`.
    fn holds(files: &[std::path::PathBuf], needle: &[u8]) -> bool {
        files.iter().any(|path| {
            fs::read(path)
                .unwrap_or_default()
                .windows(needle.len())
                .any(|window| window == needle)
        })
    }

    #[test]
    fn queued_moderation_reasons_are_sealed_in_the_journal_its_checkpoints_and_copies() {
        use airc_node::PendingNotice;
        use airc_proto::{ChannelId, MsgId, Reason, ReasonCode};

        const REASON: &[u8] = b"synthetic withheld reason 7f3a9c";
        let (_temp, paths) = scratch("sealed-notices");
        fs::create_dir_all(&paths.dir).unwrap();
        let seed = b"moderator";
        let (_, me) = seeded_node(seed);
        let (_, author) = seeded_node(b"author");
        let registry = Registry::default();
        let suite = registry.get(Classic::ID).unwrap();
        let notice = PendingNotice {
            moderator: me,
            recipient: author,
            channel: ChannelId::Group(suite.hash(&[b"moderated"])),
            target: MsgId(suite.hash(&[b"target"])),
            retraction: MsgId(suite.hash(&[b"retraction"])),
            reason: Reason {
                code: ReasonCode::PersonalData,
                text: Some(String::from_utf8(REASON.to_vec()).unwrap()),
            },
        };

        // A journal of version 28 holds the notice in clear, as the build
        // before sealed notices wrote it.
        let (mut journal, _) = Journal::open(&paths).unwrap();
        journal
            .append(&[Stored::ModerationNotice(notice.clone())])
            .unwrap();
        journal.compact().unwrap();
        drop(journal);
        let path = paths.journal();
        let mut database = fs::read(&path).unwrap();
        database[60..64].copy_from_slice(&28u32.to_be_bytes());
        fs::write(&path, database).unwrap();
        let wal = paths.dir.join("journal.db-wal");
        let live = [path.clone(), wal];
        assert!(holds(&live, REASON));

        // The upgrade restores and seals it; the driver's checkpoint and
        // compaction replace the clear record.
        let (mut journal, contents) = Journal::open(&paths).unwrap();
        let (mut node, _) = seeded_node(seed);
        for record in contents.records {
            node.restore(record).unwrap();
        }
        node.restored();
        assert!(node.holds_clear_notices());
        assert!(journal.replace_clear_notices(&mut node).unwrap());
        assert!(!node.holds_clear_notices());
        assert!(!journal.replace_clear_notices(&mut node).unwrap());
        assert!(!holds(&live, REASON));
        drop(journal);
        assert!(!holds(&live, REASON));

        // The checkpoint keeps the notice sealed and restores it.
        let (journal, contents) = Journal::open(&paths).unwrap();
        assert!(contents.records.is_empty());
        let checkpoint = contents.checkpoint.unwrap();
        assert_eq!(checkpoint.state.first(), Some(&16));
        assert!(
            !checkpoint
                .state
                .windows(REASON.len())
                .any(|window| window == REASON)
        );
        let (mut restored, _) = seeded_node(seed);
        restored.restore_checkpoint(&checkpoint).unwrap();
        assert_eq!(restored.pending_notices(), std::slice::from_ref(&notice));
        assert!(!restored.holds_clear_notices());

        // A consistent copy, as an upgrade or a rehearsal makes, holds no
        // reason either. The copy kept before the upgrade to 29 holds the
        // record as the earlier build wrote it.
        let copy = paths.dir.join("copy.db");
        airc_store::copy(&path, &copy).unwrap();
        assert!(!holds(&[copy], REASON));
        assert!(holds(&[paths.dir.join("journal.db.v28")], REASON));
        drop(journal);
    }

    #[test]
    fn a_retracted_body_leaves_the_journal_at_the_next_checkpoint() {
        let (_temp, paths) = scratch("journal-retraction");
        fs::create_dir_all(&paths.dir).unwrap();
        let seed = b"retraction journal";
        let (mut node, me) = seeded_node(seed);
        let (mut journal, _) = Journal::open(&paths).unwrap();
        let channel = node
            .create_channel(&me, "secrets", &[], retry_key(0), 1)
            .unwrap();
        let message = node
            .send(
                &me,
                &channel,
                Content::text("the password is hunter2"),
                None,
                retry_key(1),
                2,
            )
            .unwrap();
        journal.append(&node.take_stored()).unwrap();
        journal.checkpoint(&mut node).unwrap();
        journal.compact().unwrap();
        let signed = node.export(&channel, &message).unwrap();
        let opened = airc_proto::Envelope::open(&signed, node.registry()).unwrap();
        let ciphertext = opened.envelope.body.sealed().unwrap().ciphertext.clone();
        let on_disk = || {
            let mut bytes = fs::read(paths.journal()).unwrap();
            bytes.extend(fs::read(paths.dir.join("journal.db-wal")).unwrap_or_default());
            bytes
                .windows(ciphertext.len())
                .any(|window| window == ciphertext.as_slice())
        };
        assert!(on_disk());

        node.retract(
            &me,
            &channel,
            airc_node::RetractMessage {
                target: message.clone(),
                visibility: airc_proto::Visibility::Shown,
                reason: None,
                public: false,
            },
            retry_key(2),
            3,
        )
        .unwrap();
        journal.append(&node.take_stored()).unwrap();
        // The driver checkpoints and compacts when the node asks.
        assert!(node.take_compaction_request());
        journal.checkpoint(&mut node).unwrap();
        journal.compact().unwrap();
        assert!(!on_disk());
        drop(journal);
        assert!(!on_disk());

        let (_, contents) = Journal::open(&paths).unwrap();
        let (mut restored, _) = seeded_node(seed);
        restored
            .restore_checkpoint(&contents.checkpoint.unwrap())
            .unwrap();
        for record in contents.records {
            restored.restore(record).unwrap();
        }
        restored.restored();
        let header = restored.export(&channel, &message).unwrap();
        assert!(
            !airc_proto::Envelope::open(&header, restored.registry())
                .unwrap()
                .envelope
                .has_body()
        );
    }

    #[test]
    fn envelope_17_channel_history_survives_the_version_21_journal_upgrade() {
        let (_temp, paths) = scratch("journal-demotion-upgrade");
        fs::create_dir_all(&paths.dir).unwrap();
        let seed = b"version 21 channel";
        let (mut original, me) = seeded_node(seed);
        let channel = original
            .create_channel(&me, "legacy", &[], retry_key(0), 1)
            .unwrap();
        let (mut journal, _) = Journal::open(&paths).unwrap();
        original
            .send(
                &me,
                &channel,
                Content::text("checkpoint history"),
                None,
                retry_key(1),
                2,
            )
            .unwrap();
        journal.append(&original.take_stored()).unwrap();
        let old_checkpoint = original.checkpoint_at_version(5).unwrap();
        journal
            .write_checkpoint(&mut original, &old_checkpoint)
            .unwrap();
        original
            .send(
                &me,
                &channel,
                Content::text("journal tail"),
                None,
                retry_key(2),
                3,
            )
            .unwrap();
        journal.append(&original.take_stored()).unwrap();
        drop(journal);

        let path = paths.journal();
        let mut bytes = fs::read(&path).unwrap();
        assert_eq!(&bytes[..16], b"SQLite format 3\0");
        bytes[60..64].copy_from_slice(&21u32.to_be_bytes());
        fs::write(&path, bytes).unwrap();

        let (_, contents) = Journal::open(&paths).unwrap();
        let (mut restored, _) = seeded_node(seed);
        restored
            .restore_checkpoint(&contents.checkpoint.unwrap())
            .unwrap();
        for record in contents.records {
            restored.restore(record).unwrap();
        }
        restored.restored();
        assert_eq!(
            airc_store::inspect(&path).unwrap(),
            Some(airc_store::VERSION)
        );
        assert_eq!(
            airc_store::inspect(&paths.dir.join("journal.db.v21")).unwrap(),
            Some(21)
        );
        let before = original.read(&me, &channel, 0, usize::MAX).unwrap();
        assert_eq!(before.len(), 3);
        // The genesis is of version 17; messages this build writes are of
        // version 21, with detachable bodies.
        let versions: Vec<u8> = before.iter().map(|item| item.envelope.version).collect();
        assert_eq!(versions, [17, 21, 21]);
        assert_eq!(restored.read(&me, &channel, 0, usize::MAX).unwrap(), before);
    }

    #[test]
    fn the_previous_journal_keeps_history_and_can_store_a_recovered_contact() {
        use airc_crypto::Digest;
        use airc_node::OwnerResolution;
        use airc_proto::owner::{OwnerId, OwnerRecord, OwnerRecordId};

        let (_temp, paths) = scratch("journal-owner-history");
        fs::create_dir_all(&paths.dir).unwrap();
        let seed = b"legacy journal owner history";
        let (mut original, me) = seeded_node(seed);
        let channel = original
            .create_channel(&me, "legacy", &[], retry_key(0), 1)
            .unwrap();
        let (mut journal, _) = Journal::open(&paths).unwrap();
        let old = Checkpoint::upgrade(&original.checkpoint_version_3().unwrap()).unwrap();
        assert_eq!(old.state.first(), Some(&4));
        journal
            .log()
            .checkpoint(
                &old.state,
                old.rows
                    .iter()
                    .map(|(key, value)| airc_store::Change::Put(key, value)),
            )
            .unwrap();
        original.take_stored();
        original
            .send(
                &me,
                &channel,
                Content::text("legacy tail"),
                None,
                retry_key(1),
                2,
            )
            .unwrap();
        journal.append(&original.take_stored()).unwrap();
        drop(journal);
        // The fixture uses only the v20 layout, checkpoint and record types.
        let path = paths.journal();
        let mut bytes = fs::read(&path).unwrap();
        assert_eq!(&bytes[..16], b"SQLite format 3\0");
        bytes[60..64].copy_from_slice(&20u32.to_be_bytes());
        fs::write(&path, bytes).unwrap();

        let load = |contents: JournalContents| {
            let (mut node, _) = seeded_node(seed);
            node.restore_checkpoint(&contents.checkpoint.unwrap())
                .unwrap();
            for record in contents.records {
                node.restore(record).unwrap();
            }
            node.restored();
            node
        };
        let (mut journal, contents) = Journal::open(&paths).unwrap();
        let mut restored = load(contents);
        assert_eq!(
            airc_store::inspect(&paths.dir.join("journal.db.v20")).unwrap(),
            Some(20)
        );
        let mut expected = original.read(&me, &channel, 0, usize::MAX).unwrap();
        // The genesis came from a v3 checkpoint, which had no local arrival
        // time. The v20 tail still carries its original timestamp.
        expected[0].arrived_ms = None;
        assert_eq!(
            restored.read(&me, &channel, 0, usize::MAX).unwrap(),
            expected
        );

        let pin = OwnerId(OwnerRecordId(Digest::new(
            Classic::ID,
            include_bytes!("../../node/tests/fixtures/owner-v1/enrollment.digest").to_vec(),
        )));
        let enrollment = OwnerRecord::from_bytes(include_bytes!(
            "../../node/tests/fixtures/owner-v1/enrollment.postcard"
        ))
        .unwrap();
        let recovery = OwnerRecord::from_bytes(include_bytes!(
            "../../node/tests/fixtures/owner-v1/recovery.postcard"
        ))
        .unwrap();
        assert!(
            restored
                .pin_owner(pin.clone(), std::slice::from_ref(&enrollment))
                .unwrap()
        );
        journal.append(&restored.take_stored()).unwrap();
        journal.checkpoint(&mut restored).unwrap();
        assert!(
            restored
                .learn_owner_history(&pin, &[enrollment, recovery])
                .unwrap()
        );
        journal.append(&restored.take_stored()).unwrap();
        drop(journal);

        let (_, contents) = Journal::open(&paths).unwrap();
        assert_eq!(
            contents.checkpoint.as_ref().unwrap().state.first(),
            Some(&16)
        );
        let restarted = load(contents);
        assert!(
            matches!(restarted.owner_contact(&pin), OwnerResolution::Active(history) if history.authority().len() == 2)
        );
        assert_eq!(restarted.owner_contact(&pin), restored.owner_contact(&pin));
        assert_eq!(
            restarted.checkpoint().unwrap(),
            restored.checkpoint().unwrap()
        );
    }

    #[test]
    fn journal_keeps_what_is_appended_and_refuses_what_it_cannot_read() {
        let (_paths_temp, paths) = scratch("journal");
        fs::create_dir_all(&paths.dir).unwrap();
        let (mut journal, records) = Journal::open(&paths).unwrap();
        assert!(records.records.is_empty());
        let stored = [
            Stored::Envelope(envelope(1)),
            Stored::Fork(envelope(1), envelope(2)),
            {
                let held = airc_proto::Envelope::open(&envelope(1), &Registry::default()).unwrap();
                Stored::Renewal {
                    identity: held.envelope.author,
                    channel: held.envelope.channel,
                    request: held.id,
                    enabled: true,
                }
            },
        ];
        journal.append(&stored).unwrap();
        journal.append(&[]).unwrap();
        drop(journal);
        let (journal, held) = Journal::open(&paths).unwrap();
        assert_eq!(held.records, stored);

        // A record that does not decode is refused, not skipped.
        journal
            .log()
            .append([[0xff, 0xff, 0xff].as_slice()])
            .unwrap();
        drop(journal);
        assert!(matches!(Journal::open(&paths), Err(Error::Malformed(_))));

        // A journal of the earlier file format is no database.
        fs::write(paths.journal(), b"airc-journal 2\n".repeat(64)).unwrap();
        assert!(matches!(Journal::open(&paths), Err(Error::Store(_))));
        fs::remove_file(paths.journal()).unwrap();
        fs::write(paths.dir.join("journal"), b"airc-journal 2\n").unwrap();
        assert!(matches!(Journal::open(&paths), Err(Error::Malformed(_))));
        let _ = fs::remove_dir_all(&paths.dir);
    }

    #[test]
    fn stale_rehearsal_directories_are_removed_and_running_ones_kept() {
        let (_temp, paths) = scratch("journal-stale-rehearsal");
        fs::create_dir_all(&paths.dir).unwrap();
        // Left by a killed rehearsal: unlocked, or without a lock file.
        let killed = paths.dir.join(".journal-check-killed");
        fs::create_dir_all(&killed).unwrap();
        fs::write(killed.join("lock"), b"").unwrap();
        fs::write(killed.join("journal.db"), b"copy").unwrap();
        let bare = paths.dir.join(".journal-check-bare");
        fs::create_dir_all(&bare).unwrap();
        // A rehearsal in progress holds its lock.
        let (running, _lock) = Journal::rehearsal_dir(&paths.dir).unwrap();
        Journal::remove_stale_rehearsals(&paths.dir);
        assert!(!killed.exists());
        assert!(!bare.exists());
        assert!(running.path().exists());

        // Opening the journal removes them too.
        fs::create_dir_all(&bare).unwrap();
        drop(Journal::open(&paths).unwrap());
        assert!(!bare.exists());
        assert!(running.path().exists());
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
