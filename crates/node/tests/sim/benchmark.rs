//! Release benchmark of live delivery and catch-up sync between replicas.

use std::time::Instant;

use super::*;

fn messages() -> usize {
    std::env::var("AIRC_SYNC_MESSAGES").map_or(2_000, |value| {
        value.parse().expect("positive AIRC_SYNC_MESSAGES")
    })
}

/// Three writers exchange messages that are forwarded as they are written;
/// then a fourth member admitted with full history catches up by sync.
#[test]
#[ignore = "release benchmark of live delivery and catch-up sync"]
fn benchmark_delivery_and_catch_up() {
    let count = messages();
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
    let start = Instant::now();
    let read = world.chats(&late_peer, &late, &channel).len();
    let first_read = start.elapsed();
    assert_eq!(read, count);
    let start = Instant::now();
    let unread = world.node(&late_peer).unread(&late, &channel);
    let unread_count = start.elapsed();
    let start = Instant::now();
    let items = world
        .node(&late_peer)
        .read_in(&late, &channel, None, 0, usize::MAX)
        .unwrap()
        .len();
    let read_items = start.elapsed();
    assert!(unread >= count && items >= unread);

    println!(
        "messages={count} live_us_per_message={:.1} catch_up_us_per_message={:.1} first_read_us_per_message={:.1} catch_up_rounds={rounds} unread_count_us={:.0} read_all_items_us={:.0} datagrams={}",
        live.as_secs_f64() * 1e6 / count as f64,
        catch_up.as_secs_f64() * 1e6 / count as f64,
        first_read.as_secs_f64() * 1e6 / count as f64,
        unread_count.as_secs_f64() * 1e6,
        read_items.as_secs_f64() * 1e6,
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
    use airc_node::{EditMessage, RetractMessage};
    use airc_proto::Visibility;

    let rounds: usize = std::env::var("AIRC_READ_ROUNDS")
        .map_or(50, |value| value.parse().expect("AIRC_READ_ROUNDS"));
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
        let key = world.fresh();
        if index % 8 == 7 {
            world
                .node(&a)
                .retract(
                    &alice,
                    &channel,
                    RetractMessage {
                        target: id,
                        visibility: Visibility::Shown,
                        reason: None,
                        public: true,
                    },
                    key,
                    NOW,
                )
                .unwrap();
        } else if index % 4 == 1 {
            let edit = EditMessage {
                target: id,
                text: format!("edited {index}"),
                mentions: Vec::new(),
            };
            world
                .node(&a)
                .edit(&alice, &channel, edit, key, NOW)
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
        elapsed.as_secs_f64() * 1e6 / pages as f64,
        elapsed.as_secs_f64() * 1e6 / items as f64,
    );
}

fn revision_messages() -> usize {
    std::env::var("AIRC_REVISION_MESSAGES").map_or(2_000, |value| {
        value.parse().expect("positive AIRC_REVISION_MESSAGES")
    })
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
    let count = revision_messages();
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
    use airc_node::{EditMessage, RetractMessage};
    use airc_proto::Visibility;
    use std::time::Duration;

    let (channel, parties) = shared_channel(world, &["alice", "bob"]);
    let (a, alice) = parties[0].clone();
    let (mut retract_time, mut edit_time, mut say_time) =
        (Duration::ZERO, Duration::ZERO, Duration::ZERO);
    let (mut retractions, mut edits) = (0, 0);
    let mut retract = |world: &mut World, target: MsgId| {
        let key = world.fresh();
        let begin = Instant::now();
        world
            .node(&a)
            .retract(
                &alice,
                &channel,
                RetractMessage {
                    target,
                    visibility: Visibility::Shown,
                    reason: None,
                    public: true,
                },
                key,
                NOW,
            )
            .unwrap();
        retract_time += begin.elapsed();
        retractions += 1;
    };
    let block = count / 20..count / 4;
    let mut pending = Vec::new();
    let start = Instant::now();
    for index in 0..count {
        let begin = Instant::now();
        let id = world.say(&a, &alice, &channel, &format!("message {index}"));
        say_time += begin.elapsed();
        match pattern {
            Retractions::Spread if index % 4 == 3 => retract(world, id),
            Retractions::Spread if index % 8 == 1 => {
                let key = world.fresh();
                let begin = Instant::now();
                world
                    .node(&a)
                    .edit(
                        &alice,
                        &channel,
                        EditMessage {
                            target: id,
                            text: format!("edited {index}"),
                            mentions: Vec::new(),
                        },
                        key,
                        NOW,
                    )
                    .unwrap();
                edit_time += begin.elapsed();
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
    let target = world.valid(&a, &channel).len();
    let begin = Instant::now();
    let mut rounds = 0;
    let (mut valid, mut idle) = (0, 0);
    while valid < target {
        world.round();
        rounds += 1;
        let now = world.valid(&late_peer, &channel).len();
        idle = if now == valid { idle + 1 } else { 0 };
        valid = now;
        assert!(
            idle < 20,
            "catch-up stalls at {valid} of {target} valid entries"
        );
    }
    let catch_up = begin.elapsed();
    let begin = Instant::now();
    let items = world
        .node(&late_peer)
        .read(&late, &channel, 0, usize::MAX)
        .unwrap()
        .len();
    let read = begin.elapsed();

    let journal = world.node(&late_peer).take_stored();
    let records = journal.len();
    let keys = common::Identity::named(&world.registry, world.suite, "dave");
    let mut restored = common::node(world.registry.clone(), b"dave", b"restored");
    restored
        .add_identity(keys.secret, keys.kem, &[], NOW)
        .unwrap();
    let begin = Instant::now();
    for stored in journal {
        restored.restore(stored).unwrap();
    }
    restored.restored();
    let replay = begin.elapsed();
    let begin = Instant::now();
    let replayed = restored.read(&late, &channel, 0, usize::MAX).unwrap().len();
    let replay_read = begin.elapsed();
    assert_eq!(replayed, items);

    let begin = Instant::now();
    let checkpoint = restored.checkpoint().unwrap();
    let encode = begin.elapsed();
    let row_bytes: usize = checkpoint.rows.values().map(Vec::len).sum();
    let keys = common::Identity::named(&world.registry, world.suite, "dave");
    let mut reopened = common::node(world.registry.clone(), b"dave", b"reopened");
    reopened
        .add_identity(keys.secret, keys.kem, &[], NOW)
        .unwrap();
    let begin = Instant::now();
    reopened.restore_checkpoint(&checkpoint).unwrap();
    reopened.restored();
    let reopen = begin.elapsed();
    let begin = Instant::now();
    let reread = reopened.read(&late, &channel, 0, usize::MAX).unwrap().len();
    let reopen_read = begin.elapsed();
    assert_eq!(reread, items);

    let us = |d: Duration, n: usize| d.as_secs_f64() * 1e6 / n.max(1) as f64;
    println!(
        "suite={label} pattern={pattern:?} messages={count} retractions={retractions} edits={edits} items={items} \
         say_us={:.1} retract_us={:.1} edit_us={:.1} live_us_per_message={:.1} \
         grant_local_us={:.0} grant_total_us={:.0} catch_up_us_per_entry={:.1} rounds={rounds} \
         read_us={:.0} records={records} replay_us_per_record={:.1} replay_read_us={:.0} \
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
        us(encode, 1),
        checkpoint.state.len(),
        checkpoint.rows.len(),
        us(reopen, 1),
        us(reopen_read, 1),
    );
}
