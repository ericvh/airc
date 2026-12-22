//! Journal files as a power cut during a deletion could leave them.
//!
//! The copies are built from the bytes of the live database and its
//! write-ahead log, cut at offsets computed from the log's frame layout.
//! The loops over frames and pages are generated inputs, so they stay
//! here; the feature names each kind of cut.
use super::*;
use airc_proto::{AclOp, Body, Envelope};
use airc_runtime::LifecycleReceiptOutcome;
use std::collections::HashSet;
use std::path::Path;

/// SQLite's write-ahead log header and frame header lengths.
const LOG_HEADER: usize = 32;
const FRAME_HEADER: usize = 24;
const SEED: &[u8] = b"power loss";
const NOW_MS: u64 = 3;
/// Messages of about one database page each in the deleted group.
const PAGES_OF_HISTORY: u64 = 16;

pub(super) struct Capture {
    node: Node,
    me: airc_crypto::PublicKey,
    deleted: ChannelId,
    live: ChannelId,
    message: MsgId,
    live_message: MsgId,
    proof: Vec<u8>,
    /// Every 16-byte sequence of the deleted message's ciphertext and of the
    /// genesis key wrap.
    fragments: HashSet<Vec<u8>>,
    reader: Option<rusqlite::Connection>,
    database_before: Vec<u8>,
    log_before: Vec<u8>,
    database_after: Vec<u8>,
    log_after: Vec<u8>,
    copies: Vec<JournalCopy>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Group {
    Open,
    Deleted { pending: bool },
}

struct JournalCopy {
    label: String,
    paths: Paths,
    journal: Option<Journal>,
    node: Option<Node>,
    /// What [`Journal::inspect_closures`] reads, without replay.
    inspected_deleted: bool,
    group: Option<Group>,
}

fn wal(dir: &Path) -> std::path::PathBuf {
    dir.join("journal.db-wal")
}

fn read_or_empty(path: &Path) -> Vec<u8> {
    match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => vec![],
        Err(error) => panic!("{error}"),
    }
}

impl Capture {
    fn holds_deleted_bytes(&self, paths: &Paths) -> bool {
        [paths.journal(), wal(&paths.dir)].iter().any(|path| {
            read_or_empty(path)
                .windows(16)
                .any(|window| self.fragments.contains(window))
        })
    }
}

/// The page size in the log header and the end offset of each whole frame.
fn frame_ends(log: &[u8]) -> (usize, Vec<usize>) {
    assert!(log.len() >= LOG_HEADER, "the log has a header");
    let page = u32::from_be_bytes(log[8..12].try_into().unwrap()) as usize;
    let frame = FRAME_HEADER + page;
    let ends = (1..=(log.len() - LOG_HEADER) / frame)
        .map(|n| LOG_HEADER + n * frame)
        .collect();
    (page, ends)
}

/// The logs a power cut can leave while SQLite writes `log`.
fn cuts(log: &[u8], cut: &str) -> Vec<(String, Vec<u8>)> {
    if log.len() < LOG_HEADER {
        return vec![("whole".into(), log.to_vec())];
    }
    let (page, ends) = frame_ends(log);
    let frame = FRAME_HEADER + page;
    let starts = ends.iter().map(|end| end - frame);
    match cut {
        "the end" => vec![("whole".into(), log.to_vec())],
        "each frame boundary" => std::iter::once(LOG_HEADER)
            .chain(ends.iter().copied())
            .map(|end| (format!("cut at {end}"), log[..end].to_vec()))
            .collect(),
        "each point inside a frame" => starts
            .flat_map(|start| [start + FRAME_HEADER / 2, start + FRAME_HEADER + page / 2])
            .map(|end| (format!("cut at {end}"), log[..end].to_vec()))
            .collect(),
        "each frame zeroed with later frames kept" => starts
            .map(|start| {
                let mut torn = log.to_vec();
                torn[start + FRAME_HEADER..start + frame].fill(0);
                (format!("page zeroed at {start}"), torn)
            })
            .collect(),
        "each point inside the header" => (0..LOG_HEADER)
            .step_by(8)
            .map(|end| (format!("cut at {end}"), log[..end].to_vec()))
            .collect(),
        other => panic!("unknown cut {other}"),
    }
}

/// The database files a checkpoint can leave before it syncs: the first
/// pages copied from the compacted database, the rest as before.
fn partly_compacted(before: &[u8], after: &[u8], page: usize) -> Vec<(String, Vec<u8>)> {
    (0..=after.len().div_ceil(page))
        .map(|pages| {
            let copied = (pages * page).min(after.len());
            let mut bytes = after[..copied].to_vec();
            bytes.extend_from_slice(before.get(copied..).unwrap_or_default());
            (format!("{pages} pages copied"), bytes)
        })
        .collect()
}

fn capture(w: &mut Disk) -> &mut Capture {
    w.power.as_mut().unwrap()
}

#[given("a journal holding a message in a group to delete and in an unrelated group")]
fn journal_with_groups(w: &mut Disk) {
    let (mut node, me) = seeded_node(SEED);
    let deleted = node
        .create_channel(&me, "Deleted group", &[], retry_key(1), 1)
        .unwrap();
    let (secret, _) = Registry::default()
        .get(Classic::ID)
        .unwrap()
        .sig_keygen(&mut airc_crypto::SeededEntropy::new(SEED))
        .unwrap();
    let proof = airc_runtime::fixtures::deletion_proof(&node, &deleted, &secret);
    let genesis = node
        .pending_records()
        .iter()
        .find_map(Stored::envelope)
        .unwrap();
    let Body::Acl(AclOp::Create(_, keys)) = Envelope::open(genesis, node.registry())
        .unwrap()
        .envelope
        .body
    else {
        panic!("expected the genesis")
    };
    let wrap = keys.wraps[0].ciphertext.clone();
    let live = node
        .create_channel(&me, "Unrelated group", &[], retry_key(2), 1)
        .unwrap();
    let message = node
        .send(
            &me,
            &deleted,
            Content::text("deleted report"),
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
    // Fill pages that the purge frees, so that compaction moves pages and
    // shortens the database.
    for n in 0..PAGES_OF_HISTORY {
        node.send(
            &me,
            &deleted,
            Content::text(format!("{n:04} {}", "deleted history ".repeat(256))),
            None,
            retry_key(5 + n),
            2,
        )
        .unwrap();
    }
    let signed = node.export(&deleted, &message).unwrap();
    let ciphertext = Envelope::open(&signed, node.registry())
        .unwrap()
        .envelope
        .body
        .sealed()
        .unwrap()
        .ciphertext
        .clone();
    assert!(ciphertext.len() >= 16 && wrap.len() >= 16);
    let fragments = [&ciphertext, &wrap]
        .iter()
        .flat_map(|bytes| bytes.windows(16).map(<[u8]>::to_vec))
        .collect();

    let (mut journal, _) = Journal::open(&w.paths).unwrap();
    let stored = node.take_stored();
    driver::record(&mut journal, &mut node, &stored).unwrap();
    journal.checkpoint(&mut node).unwrap();
    journal.compact().unwrap();
    assert!(read_or_empty(&wal(&w.paths.dir)).is_empty());
    w.journal = Some(journal);
    w.power = Some(Box::new(Capture {
        node,
        me,
        deleted,
        live,
        message,
        live_message,
        proof,
        fragments,
        reader: None,
        database_before: vec![],
        log_before: vec![],
        database_after: vec![],
        log_after: vec![],
        copies: vec![],
    }));
}

#[when("the owner deletes the group through the driver while a reader holds the database")]
fn delete_held(w: &mut Disk) {
    let paths = w.paths.clone();
    let mut journal = w.journal.take().unwrap();
    let c = capture(w);
    let reader = rusqlite::Connection::open_with_flags(
        paths.journal(),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    reader.execute_batch("BEGIN").unwrap();
    let _: i64 = reader
        .query_row("SELECT count(*) FROM rows", [], |row| row.get(0))
        .unwrap();
    c.database_before = fs::read(paths.journal()).unwrap();
    assert_eq!(
        journal
            .record_lifecycle_receipt(&mut c.node, &c.deleted, &c.proof)
            .unwrap(),
        LifecycleReceiptOutcome::Authorized
    );
    driver::record(&mut journal, &mut c.node, &[]).unwrap();
    // Wait for the compaction the driver started; the reader blocks it.
    let _ = journal.compact();
    assert_eq!(fs::read(paths.journal()).unwrap(), c.database_before);
    c.log_before = fs::read(wal(&paths.dir)).unwrap();
    assert!(frame_ends(&c.log_before).1.len() > 1);
    c.reader = Some(reader);
    w.journal = Some(journal);
}

#[when("the reader leaves and I finish compaction")]
fn compact_released(w: &mut Disk) {
    let paths = w.paths.clone();
    let mut journal = w.journal.take().unwrap();
    let c = capture(w);
    drop(c.reader.take());
    journal.compact().unwrap();
    c.database_after = fs::read(paths.journal()).unwrap();
    c.log_after = read_or_empty(&wal(&paths.dir));
    assert!(c.database_after.len() < c.database_before.len());
    w.journal = Some(journal);
}

#[given(regex = r"^copies of the database (.+) with the log (.+) cut at (.+)$")]
fn copies(w: &mut Disk, database: String, log: String, cut: String) {
    let root = w.paths.dir.join("copies");
    let c = capture(w);
    let (page, _) = frame_ends(&c.log_before);
    let databases = match database.as_str() {
        "before deletion" => vec![("before".to_owned(), c.database_before.clone())],
        "after compaction" => vec![("after".to_owned(), c.database_after.clone())],
        "partly compacted" => partly_compacted(&c.database_before, &c.database_after, page),
        other => panic!("unknown database {other}"),
    };
    let log = match log.as_str() {
        "before compaction" => &c.log_before,
        "after compaction" => &c.log_after,
        other => panic!("unknown log {other}"),
    };
    let logs = cuts(log, &cut);
    for (database, bytes) in &databases {
        for (log, wal_bytes) in &logs {
            let label = format!("database {database}, log {log}");
            let paths = Paths::at(root.join(c.copies.len().to_string()));
            fs::create_dir_all(&paths.dir).unwrap();
            fs::write(paths.journal(), bytes).unwrap();
            fs::write(wal(&paths.dir), wal_bytes).unwrap();
            c.copies.push(JournalCopy {
                label,
                paths,
                journal: None,
                node: None,
                inspected_deleted: false,
                group: None,
            });
        }
    }
    assert!(!c.copies.is_empty());
}

#[when("I reopen each copy")]
fn reopen(w: &mut Disk) {
    let c = capture(w);
    for copy in &mut c.copies {
        drop(copy.journal.take());
        copy.inspected_deleted = Journal::inspect_closures(&copy.paths)
            .unwrap_or_else(|error| panic!("{}: inspection failed: {error}", copy.label))
            .deleted
            .contains(&c.deleted);
        let (journal, contents) = Journal::open(&copy.paths)
            .unwrap_or_else(|error| panic!("{}: open failed: {error}", copy.label));
        let (mut node, _) = seeded_node(SEED);
        contents
            .restore(&mut node)
            .unwrap_or_else(|error| panic!("{}: replay failed: {error:?}", copy.label));
        copy.group = Some(match node.lifecycle_proof(&c.deleted) {
            None => Group::Open,
            Some(proof) => {
                assert_eq!(proof, c.proof.as_slice(), "{}", copy.label);
                Group::Deleted {
                    pending: node.has_retired_history() || journal.history_purge_pending(),
                }
            }
        });
        copy.journal = Some(journal);
        copy.node = Some(node);
    }
}

#[then("every copy keeps the unrelated group")]
fn unrelated(w: &mut Disk) {
    let c = capture(w);
    for copy in &mut c.copies {
        let node = copy.node.as_mut().unwrap();
        assert!(
            matches!(
                node.history_entry(&c.me, &c.live, &c.live_message, NOW_MS),
                Ok(Some(_))
            ),
            "{}",
            copy.label
        );
    }
}

#[then("every copy that inspection reports deleted holds the tombstone")]
fn inspected(w: &mut Disk) {
    let c = capture(w);
    for copy in c.copies.iter().filter(|copy| copy.inspected_deleted) {
        assert!(
            matches!(copy.group, Some(Group::Deleted { .. })),
            "{}",
            copy.label
        );
    }
}

fn count(quantity: &str, matching: usize, of: usize) {
    match quantity {
        "no" => assert_eq!(matching, 0),
        "all" => assert_eq!(matching, of),
        "some" => assert!(0 < matching && matching < of, "{matching} of {of}"),
        other => panic!("unknown quantity {other}"),
    }
}

#[then(regex = r"^the group is open in (no|some|all) copies and deleted in (no|some|all) copies$")]
fn groups(w: &mut Disk, open: String, deleted: String) {
    let c = capture(w);
    let total = c.copies.len();
    let open_copies = c
        .copies
        .iter()
        .filter(|copy| copy.group == Some(Group::Open))
        .count();
    count(&open, open_copies, total);
    count(&deleted, total - open_copies, total);
}

#[then(
    regex = r"^cleanup is pending in (no|some|all) deleted copies and complete in (no|some|all)$"
)]
fn cleanup(w: &mut Disk, pending: String, complete: String) {
    let c = capture(w);
    let states = c.copies.iter().filter_map(|copy| match copy.group {
        Some(Group::Deleted { pending }) => Some(pending),
        _ => None,
    });
    let deleted = states.clone().count();
    let pending_copies = states.filter(|pending| *pending).count();
    count(&pending, pending_copies, deleted);
    count(&complete, deleted - pending_copies, deleted);
}

fn retry(c: &mut Capture, copy: &mut JournalCopy) {
    assert_eq!(
        copy.journal
            .as_mut()
            .unwrap()
            .record_lifecycle_receipt(copy.node.as_mut().unwrap(), &c.deleted, &c.proof)
            .unwrap(),
        LifecycleReceiptOutcome::Authorized,
        "{}",
        copy.label
    );
}

#[then("every open copy reads the message and accepts the same proof again")]
fn open_copies(w: &mut Disk) {
    let c = capture(w);
    let mut copies = std::mem::take(&mut c.copies);
    for copy in copies
        .iter_mut()
        .filter(|copy| copy.group == Some(Group::Open))
    {
        let node = copy.node.as_mut().unwrap();
        assert!(
            matches!(
                node.history_entry(&c.me, &c.deleted, &c.message, NOW_MS),
                Ok(Some(_))
            ),
            "{}",
            copy.label
        );
        retry(c, copy);
    }
    c.copies = copies;
}

#[then("every deleted copy refuses reads of the group and accepts the same proof again")]
fn deleted_copies(w: &mut Disk) {
    let c = capture(w);
    let mut copies = std::mem::take(&mut c.copies);
    for copy in copies
        .iter_mut()
        .filter(|copy| matches!(copy.group, Some(Group::Deleted { .. })))
    {
        let node = copy.node.as_mut().unwrap();
        assert_eq!(
            node.history_entry(&c.me, &c.deleted, &c.message, NOW_MS)
                .map(|_| ()),
            Err(airc_node::Error::DeletedChannel),
            "{}",
            copy.label
        );
        assert!(
            node.export(&c.deleted, &c.message).is_none(),
            "{}",
            copy.label
        );
        retry(c, copy);
    }
    c.copies = copies;
}

#[then("no copy with cleanup complete holds a 16-byte sequence of the deleted ciphertext")]
fn complete_erased(w: &mut Disk) {
    let c = capture(w);
    for copy in &c.copies {
        if copy.group == Some(Group::Deleted { pending: false }) {
            assert!(!c.holds_deleted_bytes(&copy.paths), "{}", copy.label);
        }
    }
}

#[when("I resume cleanup in each copy")]
fn resume(w: &mut Disk) {
    let c = capture(w);
    for copy in &mut c.copies {
        let journal = copy.journal.as_mut().unwrap();
        let node = copy.node.as_mut().unwrap();
        driver::record(journal, node, &[]).unwrap();
        journal
            .compact()
            .unwrap_or_else(|error| panic!("{}: {error}", copy.label));
        assert!(!node.has_retired_history(), "{}", copy.label);
        assert!(!journal.history_purge_pending(), "{}", copy.label);
    }
}

#[then("no copy holds a 16-byte sequence of the deleted ciphertext")]
fn all_erased(w: &mut Disk) {
    let c = capture(w);
    for copy in &c.copies {
        assert!(!c.holds_deleted_bytes(&copy.paths), "{}", copy.label);
    }
}
