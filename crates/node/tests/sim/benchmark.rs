//! Release benchmarks of live delivery, catch-up sync, reading, and
//! revisions between replicas.

use std::time::{Duration, Instant};

use airc_node::RetractMessage;
use airc_proto::Visibility;
use common::bench::{micros_per, setting, timed};

use super::*;

/// Rows held in memory, as a daemon's journal holds them.
struct RowMap(BTreeMap<Vec<u8>, Vec<u8>>);

impl airc_node::SavedRows for RowMap {
    fn row(&self, key: &[u8]) -> Option<Vec<u8>> {
        self.0.get(key).cloned()
    }
}

/// Retracts `target` as `me` on `peer`, shown, without a reason.
fn retract_shown(
    world: &mut World,
    peer: &PeerId,
    me: &PublicKey,
    channel: &ChannelId,
    target: MsgId,
) {
    let key = world.fresh();
    let retraction = RetractMessage {
        target,
        visibility: Visibility::Shown,
        reason: None,
        public: true,
    };
    world
        .node(peer)
        .retract(me, channel, retraction, key, NOW)
        .unwrap();
}

/// Three writers exchange messages that are forwarded as they are written;
/// then a fourth member admitted with full history catches up by sync.
#[test]
#[ignore = "release benchmark of live delivery and catch-up sync"]
fn benchmark_delivery_and_catch_up() {
    let count = setting("AIRC_SYNC_MESSAGES", 2_000);
    let mut world = World::new(7);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob", "carol"]);

    let start = Instant::now();
    for index in 0..count {
        let (peer, me) = parties[index % parties.len()].clone();
        world.say(
            &peer,
            &me,
            &channel,
            &format!("message {index} {}", "x".repeat(index % 200)),
        );
        world.run();
    }
    let live = start.elapsed();
    world.settle();

    let (late_peer, late) = world.add("dave");
    let (creator_peer, creator) = parties[0].clone();
    world.grant(
        &creator_peer,
        &creator,
        &channel,
        &late,
        Role::Reader,
        HistoryAccess::Full,
    );
    world.node(&late_peer).join(&channel);
    let target = world.valid(&creator_peer, &channel).len();
    let start = Instant::now();
    let mut rounds = 0;
    while world.valid(&late_peer, &channel).len() < target {
        world.round();
        rounds += 1;
        assert!(rounds < 10_000, "catch-up does not converge");
    }
    let catch_up = start.elapsed();
    let (read, first_read) = timed(|| world.chats(&late_peer, &late, &channel).len());
    assert_eq!(read, count);
    let (unread, unread_count) = timed(|| world.node(&late_peer).unread(&late, &channel));
    let (items, read_items) = timed(|| {
        world
            .node(&late_peer)
            .read_in(&late, &channel, None, 0, usize::MAX)
            .unwrap()
            .len()
    });
    assert!(unread >= count && items >= unread);

    println!(
        "messages={count} live_us_per_message={:.1} catch_up_us_per_message={:.1} first_read_us_per_message={:.1} catch_up_rounds={rounds} unread_count_us={:.0} read_all_items_us={:.0} datagrams={}",
        micros_per(live, count),
        micros_per(catch_up, count),
        micros_per(first_read, count),
        micros_per(unread_count, 1),
        micros_per(read_items, 1),
        world.sent.len(),
    );
}

/// Pages of 80 read newest first by a member that did not write them, from
/// 800 messages of which a quarter are edited and an eighth retracted, as
/// the daemon's read benchmark writes them. `AIRC_READ_ROUNDS` sets how
/// many times the whole history is paged.
#[test]
#[ignore = "release benchmark of reading pages with edits and retractions"]
fn benchmark_read_pages() {
    let rounds: usize = setting("AIRC_READ_ROUNDS", 50);
    let mut world = World::new(13);
    let (channel, parties) = shared_channel(&mut world, &["alice", "bob"]);
    let (a, alice) = parties[0].clone();
    let (b, bob) = parties[1].clone();
    for index in 0..800 {
        let id = world.say(
            &a,
            &alice,
            &channel,
            &format!("message {index} {}", "x".repeat(40)),
        );
        if index % 8 == 7 {
            retract_shown(&mut world, &a, &alice, &channel, id);
        } else if index % 4 == 1 {
            let text = format!("edited {index}");
            super::revisions::edit(&mut world, &a, &alice, &channel, &id, &text, Vec::new())
                .unwrap();
        }
    }
    world.settle();
    let mut pages = 0;
    let mut items = 0;
    let start = Instant::now();
    for _ in 0..rounds {
        let mut before = None;
        loop {
            let page = world
                .node(&b)
                .read_before(&bob, &channel, None, before, 80)
                .unwrap();
            let Some(last) = page.last() else { break };
            before = Some(last.position);
            items += page.len();
            pages += 1;
        }
    }
    let elapsed = start.elapsed();
    println!(
        "messages=800 pages={pages} items={items} page_us={:.0} item_us={:.2}",
        micros_per(elapsed, pages),
        micros_per(elapsed, items),
    );
}

/// How the benchmark's writer retracts.
#[derive(Clone, Copy, Debug)]
enum Retractions {
    /// Every fourth message as it is sent; every eighth of the rest is
    /// edited.
    Spread,
    /// The messages from a twentieth to a quarter of the count, together
    /// after seven twentieths are sent: at the default count, a run of 400
    /// positions, longer than a sync batch (256).
    Block,
}

/// One writer sends messages and retracts some of them; then an ACL
/// operation, catch-up sync of a new member with no ingest quota, journal
/// replay of its records, and a checkpoint of its replica. Runs each
/// [`Retractions`] pattern with the classic suite and with the hybrid
/// suite; `AIRC_SUITE` selects a suite and `AIRC_RETRACTIONS` (`spread` or
/// `block`) a pattern.
#[test]
#[ignore = "release benchmark of retractions, edits, recheck, replay, and checkpoints"]
fn benchmark_retractions() {
    let count = setting("AIRC_REVISION_MESSAGES", 2_000);
    let suite = std::env::var("AIRC_SUITE").ok();
    let pattern = std::env::var("AIRC_RETRACTIONS").ok();
    type NewWorld = fn(u64) -> World;
    let worlds: [(&str, NewWorld); 2] = [("classic", World::new), ("hybrid", World::hybrid)];
    for (label, world) in worlds {
        if suite.as_deref().is_some_and(|only| only != label) {
            continue;
        }
        for retractions in [Retractions::Spread, Retractions::Block] {
            let name = format!("{retractions:?}").to_lowercase();
            if pattern.as_deref().is_some_and(|only| only != name) {
                continue;
            }
            retractions_in(label, retractions, &mut world(11), count);
        }
    }
}

fn retractions_in(label: &str, pattern: Retractions, world: &mut World, count: usize) {
    let (channel, parties) = shared_channel(world, &["alice", "bob"]);
    let (a, alice) = parties[0].clone();
    let (mut retract_time, mut edit_time, mut say_time) =
        (Duration::ZERO, Duration::ZERO, Duration::ZERO);
    let (mut retractions, mut edits) = (0, 0);
    let mut retract = |world: &mut World, target: MsgId| {
        let ((), elapsed) = timed(|| retract_shown(world, &a, &alice, &channel, target));
        retract_time += elapsed;
        retractions += 1;
    };
    let block = count / 20..count / 4;
    let mut pending = Vec::new();
    let start = Instant::now();
    for index in 0..count {
        let (id, elapsed) = timed(|| world.say(&a, &alice, &channel, &format!("message {index}")));
        say_time += elapsed;
        match pattern {
            Retractions::Spread if index % 4 == 3 => retract(world, id),
            Retractions::Spread if index % 8 == 1 => {
                let text = format!("edited {index}");
                let (edited, elapsed) = timed(|| {
                    super::revisions::edit(world, &a, &alice, &channel, &id, &text, Vec::new())
                });
                edited.unwrap();
                edit_time += elapsed;
                edits += 1;
            }
            Retractions::Spread => {}
            Retractions::Block => {
                if block.contains(&index) {
                    pending.push(id);
                }
                if index == count * 7 / 20 {
                    for target in std::mem::take(&mut pending) {
                        retract(world, target);
                    }
                }
            }
        }
        world.run();
    }
    let live = start.elapsed();
    world.settle();

    let (late_peer, late) = world.add("dave");
    let begin = Instant::now();
    world.grant(
        &a,
        &alice,
        &channel,
        &late,
        Role::Reader,
        HistoryAccess::Full,
    );
    let grant_local = begin.elapsed();
    world.run();
    let grant_total = begin.elapsed();

    world.node(&late_peer).join(&channel);
    // The simulation's clock stands still, so the default quota, refilled
    // over time, would admit only its burst.
    world.node(&late_peer).set_quota(None);
    let valid = world.valid(&a, &channel);
    let target = valid.len();
    let (rounds, catch_up) = timed(|| world.catch_up_to(&valid, &late_peer, &channel));
    let (items, read) = timed(|| {
        world
            .node(&late_peer)
            .read(&late, &channel, 0, usize::MAX)
            .unwrap()
            .len()
    });

    let (journal, ids) = world.node(&late_peer).take_stored_with_ids();
    let records = journal.len();
    // As a daemon writes them: each entry as its rows, with a record that
    // names them (ADR 0089).
    let mut rows = BTreeMap::new();
    let mut ids_left = ids.iter();
    let saved: Vec<Stored> = journal
        .iter()
        .map(|record| match record.envelope() {
            Some(_) => {
                let (channel, id) = ids_left.next().unwrap();
                rows.extend(
                    world
                        .node(&late_peer)
                        .stored_rows(record, channel, id)
                        .unwrap()
                        .unwrap(),
                );
                Stored::SavedEnvelope(id.clone())
            }
            None => record.clone(),
        })
        .collect();
    let (mut restored, _) = world.detached_node("dave", "dave", "restored");
    let ((), replay) = timed(|| {
        for stored in journal {
            restored.restore(stored).unwrap();
        }
        restored.restored();
    });
    let (replayed, replay_read) =
        timed(|| restored.read(&late, &channel, 0, usize::MAX).unwrap().len());
    assert_eq!(replayed, items);
    let (mut from_rows, _) = world.detached_node("dave", "dave", "from rows");
    from_rows.read_saved_rows(std::sync::Arc::new(RowMap(rows)));
    let ((), replay_rows) = timed(|| {
        for stored in saved {
            from_rows.restore(stored).unwrap();
        }
        from_rows.restored();
    });
    assert_eq!(
        from_rows
            .read(&late, &channel, 0, usize::MAX)
            .unwrap()
            .len(),
        items
    );

    let (checkpoint, encode) = timed(|| restored.checkpoint().unwrap());
    let row_bytes: usize = checkpoint.rows.values().map(Vec::len).sum();
    let (mut reopened, _) = world.detached_node("dave", "dave", "reopened");
    let ((), reopen) = timed(|| {
        reopened.restore_checkpoint(&checkpoint).unwrap();
        reopened.restored();
    });
    let (reread, reopen_read) =
        timed(|| reopened.read(&late, &channel, 0, usize::MAX).unwrap().len());
    assert_eq!(reread, items);

    let us = micros_per;
    println!(
        "suite={label} pattern={pattern:?} messages={count} retractions={retractions} edits={edits} items={items} \
         say_us={:.1} retract_us={:.1} edit_us={:.1} live_us_per_message={:.1} \
         grant_local_us={:.0} grant_total_us={:.0} catch_up_us_per_entry={:.1} rounds={rounds} \
         read_us={:.0} records={records} replay_us_per_record={:.1} replay_read_us={:.0} \
         replay_rows_us_per_record={:.1} \
         checkpoint_encode_us={:.0} checkpoint_state_bytes={} checkpoint_rows={} \
         checkpoint_row_bytes={row_bytes} reopen_us={:.0} reopen_read_us={:.0}",
        us(say_time, count),
        us(retract_time, retractions),
        us(edit_time, edits),
        us(live, count),
        us(grant_local, 1),
        us(grant_total, 1),
        us(catch_up, target),
        us(read, 1),
        us(replay, records),
        us(replay_read, 1),
        us(replay_rows, records),
        us(encode, 1),
        checkpoint.state.len(),
        checkpoint.rows.len(),
        us(reopen, 1),
        us(reopen_read, 1),
    );
}
