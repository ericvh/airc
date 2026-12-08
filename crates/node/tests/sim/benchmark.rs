//! Release benchmark of live delivery and catch-up sync between replicas.

use std::time::Instant;

use super::*;

fn messages() -> usize {
    std::env::var("AIRC_SYNC_MESSAGES")
        .map(|value| value.parse().expect("positive AIRC_SYNC_MESSAGES"))
        .unwrap_or(2_000)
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
