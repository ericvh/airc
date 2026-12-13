//! Incremental checkpoints: a store that keeps the latest state and applies
//! the changed rows holds what a full checkpoint holds, and a node restored
//! from it is the node that wrote it.

use super::*;
use airc_node::Checkpoint;
use std::sync::Arc;

/// Keeps the latest state and applies row changes, as `airc-store` does,
/// and lets the nodes it saves read their saved rows back, as a driver
/// does: they keep no saved signed envelope in memory.
#[derive(Default)]
pub(super) struct Saved {
    state: Vec<u8>,
    rows: Arc<std::sync::Mutex<BTreeMap<Vec<u8>, Vec<u8>>>>,
    unreadable: Arc<std::sync::atomic::AtomicBool>,
}

/// The rows of a [`Saved`], read by key; while `unreadable` is set, every
/// read fails, as a store that cannot be read does.
struct SharedRows(
    Arc<std::sync::Mutex<BTreeMap<Vec<u8>, Vec<u8>>>>,
    Arc<std::sync::atomic::AtomicBool>,
);

impl airc_node::SavedRows for SharedRows {
    fn row(&self, key: &[u8]) -> Option<Vec<u8>> {
        self.read(key).ok().flatten()
    }

    fn read(&self, key: &[u8]) -> Result<Option<Vec<u8>>, airc_node::RowUnreadable> {
        if self.1.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(airc_node::RowUnreadable);
        }
        Ok(self.0.lock().unwrap().get(key).cloned())
    }
}

impl Saved {
    /// Writes the node's changes and returns how many rows they put.
    pub(super) fn write(&mut self, node: &mut Node) -> usize {
        node.read_saved_rows(self.reader());
        let changes = node.checkpoint_changes().unwrap();
        let mut rows = self.rows.lock().unwrap();
        for key in &changes.removed {
            rows.remove(key);
        }
        let put = changes
            .rows
            .keys()
            .filter(|key| Checkpoint::is_entry_row(key))
            .count();
        rows.extend(changes.rows);
        drop(rows);
        self.state = changes.state;
        node.checkpoint_written();
        put
    }

    pub(super) fn reader(&self) -> Arc<dyn airc_node::SavedRows> {
        Arc::new(SharedRows(
            Arc::clone(&self.rows),
            Arc::clone(&self.unreadable),
        ))
    }

    pub(super) fn checkpoint(&self) -> Checkpoint {
        Checkpoint {
            state: self.state.clone(),
            rows: self.rows.lock().unwrap().clone(),
            removed: BTreeSet::new(),
        }
    }

    fn len(&self) -> usize {
        self.rows.lock().unwrap().len()
    }
}

/// Writes the node's changes, checks the store against a full checkpoint,
/// restarts the node from the store, and checks that the restarted node
/// encodes the same checkpoint and reads the same history.
fn save_and_restart(
    world: &mut World,
    saved: &mut Saved,
    peer: &PeerId,
    name: &str,
    channels: &[ChannelId],
) -> usize {
    let me = key(name).1;
    let put = saved.write(world.node(peer));
    assert_eq!(
        world.node(peer).signed_envelopes_in_memory(),
        0,
        "saved entries keep their signed envelopes in memory"
    );
    let full = world.node(peer).checkpoint().unwrap();
    assert!(
        saved.checkpoint() == full,
        "the store differs from a full checkpoint"
    );
    // Version 3 keeps the same state and entries but has no arrival times.
    let earlier = world.node(peer).checkpoint_version_3().unwrap();
    let upgraded = Checkpoint::upgrade(&earlier).unwrap();
    assert_eq!(upgraded.state.first(), Some(&4));
    assert!(upgraded.rows.keys().eq(full.rows.keys()));
    assert!(Checkpoint::upgrade(&full.state).is_err());

    let restart = |checkpoint| {
        let mut node = Node::new(
            Registry::default(),
            peer.clone(),
            TransportKind::InMemory,
            Box::new(SeededEntropy::new(
                format!("restart {}", saved.len()).as_bytes(),
            )),
        );
        node.add_identity(key(name).0, kem(name).0, &[], NOW)
            .unwrap();
        node.read_saved_rows(saved.reader());
        node.restore_checkpoint(checkpoint).unwrap();
        node.restored();
        node
    };
    let mut legacy = restart(&upgraded);
    // Version 8 holds the ACL ancestry, which version 9 derives on restore.
    let previous = world.node(peer).checkpoint_at_version(8).unwrap();
    assert_eq!(previous.state.first(), Some(&8));
    assert!(previous.state.len() > full.state.len());
    assert!(
        restart(&previous).checkpoint().unwrap() == full,
        "a node restored from version 8 encodes another checkpoint"
    );
    let mut restarted = restart(&saved.checkpoint());
    assert_eq!(
        restarted.signed_envelopes_in_memory(),
        0,
        "restored entries keep their signed envelopes in memory"
    );
    assert!(
        restarted.checkpoint().unwrap() == full,
        "the restarted node encodes another checkpoint"
    );
    assert!(
        restarted.checkpoint_changes().unwrap().rows.is_empty(),
        "restored entries count as saved"
    );
    for channel in channels {
        let mut before = world.node(peer).read(&me, channel, 0, usize::MAX).unwrap();
        let after = restarted.read(&me, channel, 0, usize::MAX).unwrap();
        assert_eq!(
            format!("{after:?}"),
            format!("{before:?}"),
            "history read after the restart differs"
        );
        assert_eq!(
            restarted.cursor(&me, channel),
            world.node(peer).cursor(&me, channel)
        );
        assert_eq!(restarted.held(channel), world.node(peer).held(channel));
        for item in &mut before {
            item.arrived_ms = None;
        }
        assert_eq!(legacy.read(&me, channel, 0, usize::MAX).unwrap(), before);
    }
    world.nodes.insert(peer.clone(), restarted);
    put
}

#[test]
fn incremental_checkpoints_lose_nothing_across_restarts() {
    let mut world = World::new(911);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob", "carol"]);
    let (b, bob) = parties[1].clone();
    let mut saved = Saved::default();
    let first = save_and_restart(
        &mut world,
        &mut saved,
        &b,
        "bob",
        std::slice::from_ref(&channel),
    );
    assert_eq!(first, world.node(&b).held(&channel));
    assert_eq!(
        save_and_restart(
            &mut world,
            &mut saved,
            &b,
            "bob",
            std::slice::from_ref(&channel)
        ),
        0,
        "nothing changed, nothing is written"
    );

    for round in 0..4 {
        for n in 0..40 {
            let (peer, me) = parties[n % 3].clone();
            world.say(&peer, &me, &channel, &format!("round {round} message {n}"));
        }
        let (a, alice) = parties[0].clone();
        let (direct, _) = world
            .node(&a)
            .dm(
                &alice,
                &bob,
                Some(&kem("bob").1),
                Content::text(format!("direct {round}")),
                idem(900 + round),
                NOW,
            )
            .unwrap();
        world.settle();
        let held = world.node(&b).read(&bob, &channel, 0, usize::MAX).unwrap();
        let position = held[held.len() / 2].position;
        world.node(&b).ack(&bob, &channel, position);
        let before = world.node(&b).held(&channel) + world.node(&b).held(&direct);
        let put = save_and_restart(
            &mut world,
            &mut saved,
            &b,
            "bob",
            &[channel.clone(), direct],
        );
        assert!(put <= before, "only new entries are written");
        assert!(put >= 41, "every new entry is written");
    }
    assert_eq!(world.chats(&b, &bob, &channel).len(), 160);
}

#[test]
fn incremental_checkpoints_keep_pruned_and_refetched_entries() {
    let mut world = World::new(912);
    let (a, alice) = world.add("alice");
    let (b, bob) = world.add("bob");
    let early = 1_000;
    let recent = early + 21 * 24 * 60 * 60 * 1_000;
    let channel = world
        .node(&a)
        .create_channel(&alice, "weeks", &[], idem(1), early)
        .unwrap();
    let mut old: Vec<MsgId> = Vec::new();
    for n in 0..20 {
        old.push(
            world
                .node(&a)
                .send(
                    &alice,
                    &channel,
                    Content::text(format!("old {n}")),
                    (n == 1).then(|| old[0].clone()),
                    idem(100 + n),
                    early + 1 + n,
                )
                .unwrap(),
        );
    }
    world
        .node(&a)
        .grant(
            &alice,
            &channel,
            MemberAdmission {
                subject: &bob,
                kem_key: &kem("bob").1,
                chain: &[],
                role: Role::Writer,
                history: HistoryAccess::Full,
            },
            idem(2),
            recent,
        )
        .unwrap();
    let recent_reply = world
        .node(&a)
        .send(
            &alice,
            &channel,
            Content::text("new"),
            Some(old[1].clone()),
            idem(3),
            recent + 1,
        )
        .unwrap();
    world.node(&b).join(&channel);
    world.settle();
    assert_eq!(world.chats(&b, &bob, &channel).len(), 21);
    let mut saved = Saved::default();
    save_and_restart(
        &mut world,
        &mut saved,
        &b,
        "bob",
        std::slice::from_ref(&channel),
    );
    let rows_before = saved.rows.lock().unwrap().clone();

    // Retention removes the content of the old entries: their rows change.
    world
        .node(&b)
        .set_retention(&channel, Some(recent), idem(4))
        .unwrap();
    assert!(world.node(&b).export(&channel, &old[0]).is_none());
    let put = save_and_restart(
        &mut world,
        &mut saved,
        &b,
        "bob",
        std::slice::from_ref(&channel),
    );
    assert_eq!(put, old.len());
    let changed = saved
        .rows
        .lock()
        .unwrap()
        .iter()
        .filter(|(key, value)| rows_before.get(*key) != Some(*value))
        .count();
    assert_eq!(changed, old.len());
    assert!(
        saved
            .rows
            .lock()
            .unwrap()
            .values()
            .map(Vec::len)
            .sum::<usize>()
            < rows_before.values().map(Vec::len).sum()
    );
    assert_eq!(world.chats(&b, &bob, &channel), ["new"]);
    world.node(&b).prepare_addressing();

    let held = world.node(&b).held(&channel);
    // Lifting the cutoff fetches the content again: the rows change back.
    world
        .node(&b)
        .set_retention(&channel, None, idem(5))
        .unwrap();
    world.settle();
    assert!(world.node(&b).export(&channel, &old[0]).is_some());
    assert!(
        world
            .node(&b)
            .arrived_from_since(&channel, &old[0], &alice, 0)
    );
    assert!(
        !world
            .node(&b)
            .arrived_from_since(&channel, &old[0], &alice, held)
    );
    assert_eq!(
        world
            .node(&b)
            .thread_watch(&bob, &channel, &recent_reply)
            .unwrap()
            .unwrap()
            .root,
        old[0]
    );
    save_and_restart(
        &mut world,
        &mut saved,
        &b,
        "bob",
        std::slice::from_ref(&channel),
    );
    assert!(
        *saved.rows.lock().unwrap() == rows_before,
        "the refetched rows differ"
    );
    for id in &old {
        assert!(world.node(&b).export(&channel, id).is_some());
    }
    assert_eq!(world.chats(&b, &bob, &channel).len(), 21);
}

/// A batch written as a signed run is saved with the run's signature in
/// one row, and a restart restores its entries from the rows: each entry
/// still verifies alone (ADR 0090).
#[test]
fn a_signed_run_restores_from_one_row_of_its_signature() {
    let mut world = World::hybrid(90);
    let (peer, me) = world.add("alice");
    let channel = world
        .node(&peer)
        .create_channel(&me, "runs", &[], idem(1), NOW)
        .unwrap();
    let messages = (0..5u64)
        .map(|n| {
            let body = Body::Chat {
                content: Content::text(format!("run {n}")),
                reply_to: None,
            };
            (body, Some(idem(10 + n)))
        })
        .collect();
    let ids = world
        .node(&peer)
        .author_run(&me, &channel, messages, NOW)
        .unwrap();
    let mut saved = Saved::default();
    saved.write(world.node(&peer));
    let rows = saved.checkpoint().rows;
    // The author's key and the run's signature, each once.
    assert_eq!(
        rows.keys()
            .filter(|key| !Checkpoint::is_entry_row(key))
            .count(),
        2
    );
    let signature = airc_proto::RunProof::decode(
        world
            .node(&peer)
            .export(&channel, &ids[0])
            .unwrap()
            .signature(),
    )
    .unwrap()
    .signature;
    for id in &ids {
        let row = &rows[&airc_proto::encode(id).unwrap()];
        assert!(row.len() < signature.bytes.len(), "{} bytes", row.len());
    }
    // Deleting the channel deletes every row a checkpoint wrote for it.
    let removed: BTreeSet<Vec<u8>> = world.node(&peer).row_keys(&channel).into_iter().collect();
    assert!(rows.keys().all(|key| removed.contains(key)));

    let (mut restarted, _) = world.detached_node("alice", "alice", "restart");
    restarted.read_saved_rows(saved.reader());
    restarted.restore_checkpoint(&saved.checkpoint()).unwrap();
    restarted.restored();
    for id in &ids {
        let signed = restarted.export(&channel, id).unwrap();
        assert_eq!(&Envelope::open(&signed, &world.registry).unwrap().id, id);
    }
    assert_eq!(
        restarted.read(&me, &channel, 0, usize::MAX).unwrap(),
        world
            .node(&peer)
            .read(&me, &channel, 0, usize::MAX)
            .unwrap()
    );
}

/// A retraction while the store cannot be read keeps the target's signed
/// header: the body is discarded at a later recheck, not the header with
/// it (review of ADR 0089).
#[test]
fn a_retraction_while_rows_cannot_be_read_keeps_the_signed_header() {
    let mut world = World::new(91);
    let (channel, parties) = shared_channel(&mut world, &["alice"]);
    let (peer, alice) = parties[0].clone();
    let target = world.say(&peer, &alice, &channel, "to retract");
    let mut saved = Saved::default();
    saved.write(world.node(&peer));
    saved
        .unreadable
        .store(true, std::sync::atomic::Ordering::Relaxed);
    let key = world.fresh();
    let now = world.now_ms;
    world
        .node(&peer)
        .retract(
            &alice,
            &channel,
            airc_node::RetractMessage {
                target: target.clone(),
                visibility: airc_proto::Visibility::Shown,
                reason: None,
                public: false,
            },
            key,
            now,
        )
        .unwrap();
    saved
        .unreadable
        .store(false, std::sync::atomic::Ordering::Relaxed);
    world.say(&peer, &alice, &channel, "later");
    saved.write(world.node(&peer));
    let header = world.node(&peer).export(&channel, &target).unwrap();
    let opened = Envelope::open(&header, &world.registry).unwrap();
    assert_eq!(opened.id, target);
    assert!(
        opened
            .envelope
            .body
            .sealed()
            .is_some_and(|sealed| sealed.ciphertext.is_empty())
    );
}
