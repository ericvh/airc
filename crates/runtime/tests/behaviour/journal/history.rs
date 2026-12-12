use super::*;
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

const SEED: &[u8] = b"migration journal upgrade";
type Vote = (
    airc_proto::migration::MigrationProposal,
    airc_crypto::SecretKey,
    airc_proto::migration::MigrationVote,
);
pub(super) struct History {
    node: Node,
    channel: ChannelId,
    expected: Checkpoint,
    vote: Option<Vote>,
    tail: Option<MsgId>,
    version: u32,
    owner: Option<airc_proto::owner::OwnerId>,
}

fn send(node: &mut Node, me: &airc_crypto::PublicKey, channel: &ChannelId, n: u64) -> MsgId {
    node.send(
        me,
        channel,
        Content::text(format!("message {n}")),
        None,
        retry_key(n),
        n + 1,
    )
    .unwrap()
}
fn flush(journal: &mut Journal, node: &mut Node) {
    let records = node.take_stored();
    driver::record(journal, node, &records).unwrap();
}

#[given(expr = "journal {int} with checkpoint {int} and a later message")]
fn earlier(w: &mut Disk, version: u32, layout: u8) {
    let (mut node, me) = seeded_node(SEED);
    let channel = node
        .create_channel(&me, "prior channel", &[], retry_key(0), 1)
        .unwrap();
    if version == 21 {
        send(&mut node, &me, &channel, 1);
    }
    let vote = (layout >= 6).then(|| legacy_vote(&mut node, &channel, &me));
    node.take_stored();
    let inline = (layout <= 4).then(|| node.checkpoint_version_3().unwrap());
    let expected = if let Some(bytes) = &inline {
        Checkpoint::upgrade(bytes).unwrap()
    } else if layout == 16 {
        node.checkpoint().unwrap()
    } else {
        node.checkpoint_at_version(layout).unwrap()
    };
    assert_eq!(expected.state.first(), Some(&layout.max(4)));
    let (mut log, _) = airc_store::Log::open(&w.paths.journal()).unwrap();
    log.checkpoint(
        &expected.state,
        expected
            .rows
            .iter()
            .map(|(key, value)| airc_store::Change::Put(key, value)),
    )
    .unwrap();
    node.checkpoint_written();
    let tail = send(&mut node, &me, &channel, 2);
    let stored = node.take_stored();
    let records: Vec<_> = stored
        .iter()
        .map(|record| airc_proto::encode(record).unwrap())
        .collect();
    log.append(records.iter().map(Vec::as_slice)).unwrap();
    log.compact().unwrap();
    drop(log);
    if version == 17 {
        let db = rusqlite::Connection::open(w.paths.journal()).unwrap();
        db.execute_batch("DROP TABLE rows").unwrap();
        db.execute(
            "UPDATE checkpoint SET contents=?1 WHERE id=1",
            [inline.unwrap()],
        )
        .unwrap();
    }
    w.set_version(version);
    let (mut probe, _) = seeded_node(SEED);
    Journal::restore_owner_evidence(&w.paths, &mut probe).unwrap();
    assert_eq!(
        airc_store::inspect(&w.paths.journal()).unwrap(),
        Some(version)
    );
    w.history = Some(Box::new(History {
        node,
        channel,
        expected,
        vote,
        tail: Some(tail),
        version,
        owner: None,
    }));
}

#[then("the original checkpoint and one later message survive")]
fn survives(w: &mut Disk) {
    let contents = w.contents.as_ref().unwrap();
    let checkpoint = contents.checkpoint.as_ref().unwrap();
    let mut restored = w.restored(SEED);
    let h = w.history.as_mut().unwrap();
    assert_eq!(checkpoint.state, h.expected.state);
    assert_eq!(checkpoint.rows, h.expected.rows);
    assert_eq!(contents.records.len(), 1);
    let (_, me) = seeded_node(SEED);
    let mut expected = h.node.read(&me, &h.channel, 0, usize::MAX).unwrap();
    if h.version <= 20 {
        expected[0].arrived_ms = None;
    }
    let actual = restored.read(&me, &h.channel, 0, usize::MAX).unwrap();
    assert!(actual.iter().any(|item| Some(&item.id) == h.tail.as_ref()));
    assert_eq!(actual, expected);
    h.node = restored;
}

#[then("the envelopes have versions 17, 21 and 21")]
fn versions(w: &mut Disk) {
    let h = w.history.as_mut().unwrap();
    let (_, me) = seeded_node(SEED);
    let items = h.node.read(&me, &h.channel, 0, 8).unwrap();
    assert_eq!(
        items
            .iter()
            .map(|item| item.envelope.version)
            .collect::<Vec<_>>(),
        [17, 21, 21]
    );
}

#[then("the old vote repeats and a competing vote is refused")]
fn locked(w: &mut Disk) {
    let h = w.history.as_mut().unwrap();
    let (proposal, secret, vote) = h.vote.as_ref().expect("old vote");
    assert_eq!(&h.node.endorse_migration(proposal, secret).unwrap(), vote);
    let mut competing = proposal.clone();
    competing.roster = competing.history.clone();
    assert!(h.node.prepare_migration_vote(&competing, secret).is_err());
}

#[when("I checkpoint the restored node")]
fn write(w: &mut Disk) {
    w.journal
        .as_mut()
        .unwrap()
        .checkpoint(&mut w.history.as_mut().unwrap().node)
        .unwrap();
}

#[then("the journal holds a current checkpoint")]
fn layout(w: &mut Disk) {
    let checkpoint = w.contents.as_ref().unwrap().checkpoint.as_ref().unwrap();
    assert_eq!(checkpoint.state.first(), Some(&16));
}

#[when("I pin an owner and learn its recovery after a checkpoint")]
fn recovery(w: &mut Disk) {
    use airc_crypto::Digest;
    use airc_proto::owner::{OwnerId, OwnerRecord, OwnerRecordId};
    let pin = OwnerId(OwnerRecordId(Digest::new(
        Classic::ID,
        include_bytes!("../../../../node/tests/fixtures/owner-v1/enrollment.digest").to_vec(),
    )));
    let enroll = OwnerRecord::from_bytes(include_bytes!(
        "../../../../node/tests/fixtures/owner-v1/enrollment.postcard"
    ))
    .unwrap();
    let recovery = OwnerRecord::from_bytes(include_bytes!(
        "../../../../node/tests/fixtures/owner-v1/recovery.postcard"
    ))
    .unwrap();
    let h = w.history.as_mut().unwrap();
    let journal = w.journal.as_mut().unwrap();
    assert!(
        h.node
            .pin_owner(pin.clone(), std::slice::from_ref(&enroll))
            .unwrap()
    );
    flush(journal, &mut h.node);
    journal.checkpoint(&mut h.node).unwrap();
    assert!(
        h.node
            .learn_owner_history(&pin, &[enroll, recovery])
            .unwrap()
    );
    flush(journal, &mut h.node);
    h.owner = Some(pin);
}
#[then("the recovered owner and replica survive restart")]
fn recovered(w: &mut Disk) {
    let restored = w.restored(SEED);
    let h = w.history.as_ref().unwrap();
    let pin = h.owner.as_ref().unwrap();
    assert!(
        matches!(restored.owner_contact(pin),airc_node::OwnerResolution::Active(history) if history.authority().len()==2)
    );
    assert_eq!(restored.owner_contact(pin), h.node.owner_contact(pin));
    assert_eq!(restored.checkpoint().unwrap(), h.node.checkpoint().unwrap());
}

#[given("a driver recording a new group")]
fn group(w: &mut Disk) {
    let (mut node, me) = seeded_node(SEED);
    let channel = node
        .create_channel(&me, "journal", &[], retry_key(0), 1)
        .unwrap();
    let (mut journal, _) = Journal::open(&w.paths).unwrap();
    flush(&mut journal, &mut node);
    let expected = node.checkpoint().unwrap();
    w.journal = Some(journal);
    w.history = Some(Box::new(History {
        node,
        channel,
        expected,
        vote: None,
        tail: None,
        version: airc_store::VERSION,
        owner: None,
    }));
}

#[when(
    expr = "the driver records {int} messages beyond the minimum interval per round for {int} rounds with a restart after each"
)]
fn restart_rounds(w: &mut Disk, extra: u64, rounds: u64) {
    let number = airc_runtime::fixtures::CHECKPOINT_INTERVAL as u64 + extra;
    let (_, me) = seeded_node(SEED);
    for round in 0..rounds {
        let h = w.history.as_mut().unwrap();
        for n in 1..=number {
            let seq = round * number + n;
            send(&mut h.node, &me, &h.channel, seq);
            flush(w.journal.as_mut().unwrap(), &mut h.node);
        }
        w.journal.as_mut().unwrap().compact().unwrap();
        open(w);
        let contents = w.contents.as_ref().unwrap();
        assert!(contents.checkpoint.is_some() && !contents.records.is_empty());
        let mut node = w.restored(SEED);
        let h = w.history.as_mut().unwrap();
        let position = (round + 1) * number / 2;
        h.node.ack(&me, &h.channel, position);
        node.ack(&me, &h.channel, position);
        assert_eq!(node.checkpoint().unwrap(), h.node.checkpoint().unwrap());
        assert_eq!(
            node.read(&me, &h.channel, 0, usize::MAX).unwrap(),
            h.node.read(&me, &h.channel, 0, usize::MAX).unwrap()
        );
        h.node = node;
    }
}
#[then("the database stays below three times the held bytes and the WAL within one MiB")]
fn bounded(w: &mut Disk) {
    let node = &w.history.as_ref().unwrap().node;
    let held: usize = node.checkpoint().unwrap().rows.values().map(Vec::len).sum();
    let size = |name: &str| fs::metadata(w.paths.dir.join(name)).map_or(0, |m| m.len());
    assert!(size("journal.db") < 3 * held as u64);
    assert!(size("journal.db-wal") <= 1 << 20);
}

#[when(expr = "the driver sets the retention cutoff to {int}")]
fn retention(w: &mut Disk, ms: u64) {
    let h = w.history.as_mut().unwrap();
    h.node
        .set_retention(&h.channel, Some(ms), retry_key(2))
        .unwrap();
    flush(w.journal.as_mut().unwrap(), &mut h.node);
}
#[then(expr = "the restored retention cutoff is {int}")]
fn policy(w: &mut Disk, ms: u64) {
    assert_eq!(
        w.restored(SEED)
            .retention(&w.history.as_ref().unwrap().channel)
            .unwrap()
            .since_ms,
        Some(ms)
    );
}
#[when(
    regex = r"^the driver records up to one before the (minimum|proportional) checkpoint interval$"
)]
fn before_due(w: &mut Disk, kind: String) {
    use airc_runtime::fixtures::{CHECKPOINT_FRACTION, CHECKPOINT_INTERVAL};
    let h = w.history.as_mut().unwrap();
    let journal = w.journal.as_mut().unwrap();
    let (_, me) = seeded_node(SEED);
    if kind == "proportional" {
        for n in 1..=(CHECKPOINT_INTERVAL * CHECKPOINT_FRACTION) as u64 {
            send(&mut h.node, &me, &h.channel, n);
        }
        flush(journal, &mut h.node);
    }
    journal.checkpoint(&mut h.node).unwrap();
    journal.compact().unwrap();
    // Each chat adds a held entry as well as a tail record.
    let held = h.node.held_entries();
    let mut n = CHECKPOINT_INTERVAL;
    while n < (held + n) / CHECKPOINT_FRACTION {
        n += 1;
    }
    assert_eq!(n > CHECKPOINT_INTERVAL, kind == "proportional");
    for seq in 1..n {
        send(&mut h.node, &me, &h.channel, (held + seq) as u64);
    }
    let records = h.node.take_stored();
    assert_eq!(records.len(), n - 1);
    driver::record(journal, &mut h.node, &records).unwrap();
    w.records = records;
}

#[then("all messages since the checkpoint remain in the tail")]
fn tail(w: &mut Disk) {
    let (_, held) = Journal::open(&w.paths).unwrap();
    assert!(!w.records.is_empty());
    assert_eq!(held.records, w.records);
}
#[when("the driver records one more chat")]
fn next(w: &mut Disk) {
    let h = w.history.as_mut().unwrap();
    let seq = h.node.held_entries() as u64 + 1;
    send(&mut h.node, &seeded_node(SEED).1, &h.channel, seq);
    // This event crosses the interval. The checkpoint alone must persist
    // it, even when an unnecessary intermediate append would fail.
    rusqlite::Connection::open(w.paths.journal())
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER refuse_append BEFORE INSERT ON records
             BEGIN SELECT RAISE(ABORT, 'unexpected tail append'); END",
        )
        .unwrap();
    flush(w.journal.as_mut().unwrap(), &mut h.node);
    let (_, contents) = Journal::open(&w.paths).unwrap();
    let (mut reopened, _) = seeded_node(SEED);
    contents.restore(&mut reopened).unwrap();
    assert_eq!(reopened.held(&h.channel), h.node.held(&h.channel));
}

#[when("SQLite refuses to clear the tail on the next chat")]
fn refuse_checkpoint(w: &mut Disk) {
    w.contents = Some(Journal::open(&w.paths).unwrap().1);
    // Fail after writing the checkpoint state and rows, before commit.
    rusqlite::Connection::open(w.paths.journal())
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER refuse_checkpoint BEFORE DELETE ON records
             BEGIN SELECT RAISE(ABORT, 'refused checkpoint'); END",
        )
        .unwrap();
    let h = w.history.as_mut().unwrap();
    let seq = h.node.held_entries() as u64 + 1;
    send(&mut h.node, &seeded_node(SEED).1, &h.channel, seq);
    let stored = h.node.take_stored();
    w.failure = driver::record(w.journal.as_mut().unwrap(), &mut h.node, &stored).err();
}

#[then("the driver reports the checkpoint failure")]
fn checkpoint_failure(w: &mut Disk) {
    assert!(
        matches!(&w.failure, Some(Error::Store(error)) if error.to_string().contains("refused checkpoint"))
    );
}

#[then("reopening recovers the preceding checkpoint and tail")]
fn recovered_after_refusal(w: &mut Disk) {
    drop(w.journal.take());
    let before = w.contents.take().unwrap();
    let (_, after) = Journal::open(&w.paths).unwrap();
    assert_eq!(after.checkpoint, before.checkpoint);
    assert_eq!(after.records, before.records);
}

#[when("a reader blocks compaction of a new checkpoint")]
fn blocked(w: &mut Disk) {
    let reader = rusqlite::Connection::open(w.paths.journal()).unwrap();
    reader
        .execute_batch("BEGIN; SELECT record FROM records;")
        .unwrap();
    let journal = w.journal.as_mut().unwrap();
    journal
        .checkpoint(&mut w.history.as_mut().unwrap().node)
        .unwrap();
    journal.compact_if_due();
    // Join the worker while the read transaction still pins the WAL.
    assert!(
        matches!(journal.compact(), Err(Error::Store(error)) if matches!(error.downcast_ref::<airc_store::Error>(),Some(airc_store::Error::Busy(_))))
    );
    assert!(
        fs::metadata(w.paths.dir.join("journal.db-wal"))
            .unwrap()
            .len()
            > 0
    );
    reader.execute_batch("ROLLBACK").unwrap();
}
#[then("background compaction eventually truncates the WAL after the reader leaves")]
fn retried(w: &mut Disk) {
    use std::time::{Duration, Instant};
    let until = Instant::now() + Duration::from_secs(15);
    let journal = w.journal.as_mut().unwrap();
    let path = w.paths.dir.join("journal.db-wal");
    while fs::metadata(&path).unwrap().len() != 0 {
        assert!(Instant::now() < until, "WAL still pinned after release");
        journal.compact_if_due();
        std::thread::sleep(Duration::from_millis(50));
    }
    journal.compact().unwrap();
}

#[when(expr = "the driver records two chats with a retention cutoff of {int} between them")]
fn mixed_retention(w: &mut Disk, ms: u64) {
    let h = w.history.as_mut().unwrap();
    let me = seeded_node(SEED).1;
    send(&mut h.node, &me, &h.channel, ms + 1);
    h.node
        .set_retention(&h.channel, Some(ms), retry_key(2))
        .unwrap();
    send(&mut h.node, &me, &h.channel, ms + 2);
    let records = h.node.take_stored();
    // A send may also emit local records. The cutoff must be inside the batch.
    let cutoff = records
        .iter()
        .position(|r| matches!(r, Stored::Retention { .. }))
        .unwrap();
    assert!(cutoff > 0 && cutoff + 1 < records.len());
    driver::record(w.journal.as_mut().unwrap(), &mut h.node, &records).unwrap();
}

#[then("both chats after the cutoff survive in order")]
fn mixed_history(w: &mut Disk) {
    let mut restored = w.restored(SEED);
    let h = w.history.as_mut().unwrap();
    let me = seeded_node(SEED).1;
    let chats = |node: &mut Node| {
        node.read(&me, &h.channel, 0, usize::MAX)
            .unwrap()
            .into_iter()
            .filter(|item| matches!(item.body, airc_proto::Body::Chat { .. }))
            .collect::<Vec<_>>()
    };
    let expected = chats(&mut h.node);
    assert_eq!(expected.len(), 2);
    assert_eq!(chats(&mut restored), expected);
}
