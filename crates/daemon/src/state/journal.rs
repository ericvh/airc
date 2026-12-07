//! Journal append, upgrade, checkpoint, and replay.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use airc_node::{Node, Stored};
use airc_proto::{decode_strict, encode};

use super::{Error, Paths};

/// State needed to restore a node from the journal.
pub struct JournalContents {
    /// Latest replica checkpoint, if any.
    pub checkpoint: Option<airc_node::Checkpoint>,
    /// Records written after the checkpoint.
    pub records: Vec<Stored>,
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

const CHECKPOINT_INTERVAL: usize = 256;

/// Envelopes, fork proofs, and local renewal policies in the order stored.
///
/// The records are kept in the SQLite database `journal.db`
/// ([`airc_store::Log`]), each the canonical encoding of a [`Stored`]. An
/// append is one transaction, flushed to the device before it returns, so
/// an interrupted one leaves no part of itself. A checkpoint stores the
/// node's replica state and the entry rows that changed since the previous
/// one.
pub struct Journal {
    path: PathBuf,
    log: airc_store::Log,
    tail_len: usize,
    /// A checkpoint was written and its free pages are not yet reclaimed.
    compact_due: bool,
}

impl Journal {
    /// Opens the journal and returns its records. A database of an earlier
    /// format version, from [`airc_store::OLDEST`] on, is first brought to
    /// the current one; the store keeps a copy of it as it was. A database
    /// of any other version, a damaged one, and one holding a record that
    /// does not decode are refused.
    pub fn open(paths: &Paths) -> Result<(Self, JournalContents), Error> {
        Self::refuse_earlier_file(paths)?;
        Self::open_at(paths.journal())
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

    /// Checks that [`Journal::open`] would succeed, without changing the
    /// journal and while a daemon may have it open. A journal of an earlier
    /// format version is copied, the copy is upgraded and read, and the
    /// copy is removed.
    pub fn rehearse(paths: &Paths) -> Result<Rehearsal, Error> {
        Self::refuse_earlier_file(paths)?;
        let path = paths.journal();
        let found = airc_store::inspect(&path)?;
        if found.is_some_and(|found| found < airc_store::VERSION) {
            let trial = paths.dir.join("journal.db.check");
            let leftovers = |trial: &Path| {
                let mut names = vec![trial.to_owned()];
                for suffix in ["-wal", "-shm"]
                    .map(str::to_owned)
                    .into_iter()
                    .chain(found.map(airc_store::backup_suffix))
                {
                    let mut name = trial.as_os_str().to_owned();
                    name.push(suffix);
                    names.push(PathBuf::from(name));
                }
                for name in names {
                    let _ = fs::remove_file(name);
                }
            };
            leftovers(&trial);
            let opened = airc_store::copy(&path, &trial)
                .map_err(Error::from)
                .and_then(|()| Self::open_at(trial.clone()).map(drop));
            leftovers(&trial);
            opened?;
        }
        Ok(Rehearsal {
            found,
            reads: airc_store::VERSION,
            backup: found
                .filter(|found| *found < airc_store::VERSION)
                .map(|found| format!("journal.db{}", airc_store::backup_suffix(found))),
        })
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
        Ok((
            Self {
                path,
                log,
                tail_len,
                compact_due: false,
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

    /// Appends records and flushes them to the device.
    pub fn append(&mut self, records: &[Stored]) -> Result<(), Error> {
        if records.is_empty() {
            return Ok(());
        }
        let encoded = records
            .iter()
            .map(|record| encode(record).map_err(|_| Error::Malformed(self.path.clone())))
            .collect::<Result<Vec<Vec<u8>>, Error>>()?;
        self.log.append(encoded.iter().map(Vec::as_slice))?;
        self.tail_len = self.tail_len.saturating_add(records.len());
        Ok(())
    }

    /// Periodically replaces the tail with the node's current replica state.
    pub fn checkpoint_if_due(&mut self, node: &mut Node) -> Result<(), Error> {
        if self.tail_len >= CHECKPOINT_INTERVAL {
            self.checkpoint(node)?;
        }
        Ok(())
    }

    /// Writes a checkpoint that subsumes all records in the tail: the
    /// node's replica state and the entries that changed since the last one.
    pub fn checkpoint(&mut self, node: &mut Node) -> Result<(), Error> {
        let changes = node
            .checkpoint_changes()
            .map_err(|_| Error::Malformed(self.path.clone()))?;
        let removed = changes
            .removed
            .iter()
            .map(|key| airc_store::Change::Delete(key));
        let rows = changes
            .rows
            .iter()
            .map(|(key, value)| airc_store::Change::Put(key, value));
        self.log.checkpoint(&changes.state, removed.chain(rows))?;
        node.checkpoint_written();
        self.tail_len = 0;
        self.compact_due = true;
        Ok(())
    }

    /// Reclaims the pages a checkpoint freed and truncates the write-ahead
    /// log, if a checkpoint was written since the last successful call.
    /// A failure leaves the space in the file; the next call tries again.
    pub fn compact(&mut self) -> Result<(), Error> {
        if self.compact_due {
            self.log.compact()?;
            self.compact_due = false;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::scratch;
    use super::*;
    use airc_crypto::{Registry, suites::Classic};

    /// A signed envelope; the journal does not look inside.
    fn envelope(seed: u8) -> airc_proto::Signed<airc_proto::Envelope> {
        use airc_crypto::SeededEntropy;
        use airc_proto::{AclOp, Body, Envelope, Genesis, MsgId};
        let registry = Registry::default();
        let suite = registry.get(Classic::ID).unwrap();
        let (secret, public) = suite.sig_keygen(&mut SeededEntropy::new(&[seed])).unwrap();
        let (_, kem) = suite.kem_keygen(&mut SeededEntropy::new(&[seed])).unwrap();
        let genesis = Genesis {
            suite: Classic::ID,
            creator: public.clone(),
            creator_kem: kem,
            creator_chain: Vec::new(),
            name: "x".to_owned(),
            nonce: [seed; 16],
            observers: Vec::new(),
            max_hops: 8,
            sub_lifetime_ms: airc_proto::limits::DEFAULT_SUB_LIFETIME_MS,
            max_subs: airc_proto::limits::DEFAULT_MAX_SUBS,
        };
        let channel = genesis.channel_id(&registry).unwrap();
        Envelope {
            auth: vec![MsgId(channel.digest().clone())],
            ..Envelope::new(channel, public, 0, None, Body::Acl(AclOp::Leave))
        }
        .seal(&secret, &registry)
        .unwrap()
    }

    /// A node holding the identity derived from `seed`.
    fn seeded_node(seed: &[u8]) -> (Node, airc_crypto::PublicKey) {
        use airc_crypto::SeededEntropy;
        let registry = Registry::default();
        let suite = registry.get(Classic::ID).unwrap();
        let (secret, _) = suite.sig_keygen(&mut SeededEntropy::new(seed)).unwrap();
        let (kem, _) = suite.kem_keygen(&mut SeededEntropy::new(seed)).unwrap();
        let mut node = Node::new(
            registry,
            airc_net::PeerId(seed.to_vec()),
            airc_proto::TransportKind::InMemory,
            Box::new(SeededEntropy::new(b"node")),
        );
        let me = node.add_identity(secret, kem, &[], 1).unwrap();
        (node, me)
    }

    #[test]
    fn journal_checkpoints_restore_the_node_that_wrote_them() {
        use airc_proto::{Content, IdemKey};
        let (_paths_temp, paths) = scratch("journal-checkpoints");
        fs::create_dir_all(&paths.dir).unwrap();
        let (mut node, me) = seeded_node(b"journal checkpoints");
        let (mut journal, _) = Journal::open(&paths).unwrap();
        let idem = |n: u64| {
            let mut key = [0u8; 16];
            key[..8].copy_from_slice(&n.to_le_bytes());
            IdemKey(key)
        };
        let channel = node
            .create_channel(&me, "journal", &[], idem(0), 1)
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
                    idem(sent),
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
                restored.restore(record);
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
        let (mut journal, held) = Journal::open(&paths).unwrap();
        assert_eq!(held.records, stored);

        // A record that does not decode is refused, not skipped.
        journal.log.append([[0xff, 0xff, 0xff].as_slice()]).unwrap();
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
}
