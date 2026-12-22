//! ADR 0084, first workload: how much of a recent conversation a returning
//! member reads during a 30-second connection over a byte-rate link.
//!
//! The simulated link carries each direction as one ordered pipe of
//! `AIRC_CATCH_UP_RATE` bytes per second with `AIRC_CATCH_UP_LATENCY_MS` of
//! one-way latency. Each side starts a sync round on connection and every
//! two seconds after it, as a daemon does with a peer that is not quiet.
//! Datagrams still queued at the cutoff are lost with the connection. Node
//! processing takes no simulated time.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use airc_node::{AttachmentUpload, SendQueues};
use common::bench::setting;

use super::mailbox::mailbox_with_registry;
use super::*;

/// Milliseconds between sync rounds a daemon starts with an active peer:
/// `SYNC_EVERY` ticks of 500 ms.
pub(crate) const SYNC_INTERVAL_MS: u64 = 2_000;

/// Bytes in flight to one peer and datagrams waiting for it, as the
/// daemon's `PeerOutbox` allows them (ADR 0086).
pub(crate) const BYTES_PER_PEER: usize = 64 * 1024;
pub(crate) const QUEUED_BYTES_PER_PEER: usize = 8 * 1024 * 1024;
pub(crate) const SEND_TIMEOUT_MS: u64 = 30_000;

/// The connection a returning member has with its source.
#[derive(Clone, Copy)]
struct Link {
    /// Bytes per second in each direction.
    rate: u64,
    latency_ms: u64,
    window_ms: u64,
    /// Whether sends go through per-peer queues. Without them every
    /// datagram enters the link at once, as before ADR 0086.
    queued: bool,
    /// When a writer at the source sends a new message, if one does.
    inject_ms: Option<u64>,
}

/// What the returning member could read when the connection ended.
#[derive(Debug)]
struct Window {
    /// Simulated milliseconds from route availability to the first recent
    /// message the member could read, if any.
    first_readable_ms: Option<u64>,
    /// Milliseconds from the injected message to the member reading it.
    live_readable_ms: Option<u64>,
    /// Recent fixture messages readable at the cutoff.
    readable: usize,
    /// Bytes delivered in each direction: to the member, from the member.
    bytes_in: u64,
    bytes_out: u64,
    /// Datagrams delivered to the member.
    datagrams_in: u64,
    /// Envelopes delivered to the member, and those it had not been
    /// delivered before in this window.
    envelopes_in: u64,
    unique_in: u64,
    /// Valid entries the member gained during the window.
    stored: usize,
    /// Datagrams lost at the cutoff, still queued or in flight.
    lost: usize,
    /// Datagrams the send queues dropped: replaced, over a bound, or expired.
    dropped: u64,
}

/// A returning member, its source, and the fixture they share.
struct Fixture {
    world: World,
    channel: ChannelId,
    member: (PeerId, PublicKey),
    source: PeerId,
    /// Chat messages written under the epoch the member missed.
    recent: BTreeSet<MsgId>,
    /// Attachments the member missed: message and file length.
    attachments: Vec<(MsgId, usize)>,
    /// The member's node while it is away.
    away: Option<Node>,
    /// A writer on the source's node, when the source is a member.
    writer: Option<(PeerId, PublicKey)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Member,
    Mailbox,
}

impl Source {
    fn name(self) -> &'static str {
        match self {
            Self::Member => "member",
            Self::Mailbox => "mailbox",
        }
    }
}

/// Seeds a hybrid channel. Bob holds the start of the conversation, then is
/// away while Alice and Carol write `old` messages and `files` attachments
/// of `file_bytes`, Alice removes Dave, which starts a new epoch, and the
/// remaining members write `recent` messages under it.
fn fixture(source: Source, old: usize, files: usize, file_bytes: usize, recent: usize) -> Fixture {
    let mut world = World::hybrid(84);
    let (a, alice) = world.add("alice");
    let (b, bob) = world.add("bob");
    let (c, carol) = world.add("carol");
    let (_, dave) = world.add("dave");
    let (m, node) = mailbox_with_registry("mailbox", world.registry.clone());
    world.nodes.insert(m.clone(), node);
    let key = world.fresh();
    let channel = world
        .node(&a)
        .create_channel(&alice, "catch-up", &[], key, NOW)
        .unwrap();
    for peer in [&b, &c, &m] {
        world.node(peer).join(&channel);
    }
    for subject in [&bob, &carol, &dave] {
        world.grant(
            &a,
            &alice,
            &channel,
            subject,
            Role::Writer,
            HistoryAccess::Full,
        );
    }
    let key = world.fresh();
    world
        .node(&a)
        .set_mailbox(&alice, &channel, &m, true, key, NOW)
        .unwrap();
    world.settle();
    for index in 0..8 {
        world.say(&b, &bob, &channel, &format!("before {index}"));
    }
    world.settle();

    let away = world.nodes.remove(&b).unwrap();
    let writers = [(a.clone(), alice.clone()), (c.clone(), carol.clone())];
    let mut attachments = Vec::new();
    let every = old.checked_div(files).unwrap_or(usize::MAX).max(1);
    for index in 0..old {
        let (peer, me) = &writers[index % writers.len()];
        world.say(
            peer,
            me,
            &channel,
            &format!("older {index} {}", "o".repeat(index % 160)),
        );
        if index % every == every - 1 && attachments.len() < files {
            let bytes: Vec<u8> = (0..file_bytes)
                .map(|i| {
                    (i as u8)
                        .wrapping_mul(31)
                        .wrapping_add(attachments.len() as u8)
                })
                .collect();
            let key = world.fresh();
            let message = world
                .node(peer)
                .attach(
                    me,
                    &channel,
                    AttachmentUpload {
                        sub: None,
                        reply_to: None,
                        content: Content::text(format!("file {}", attachments.len())),
                        bytes: &bytes,
                        media_type: "application/octet-stream".into(),
                        name: None,
                        idem: key,
                    },
                    NOW,
                )
                .unwrap();
            attachments.push((message, bytes.len()));
        }
        world.run();
    }
    let key = world.fresh();
    world
        .node(&a)
        .revoke(&alice, &channel, &dave, key, NOW)
        .unwrap();
    world.run();
    let mut ids = BTreeSet::new();
    for index in 0..recent {
        let (peer, me) = &writers[index % writers.len()];
        ids.insert(world.say(peer, me, &channel, &format!("recent {index}")));
        world.run();
    }
    world.settle();
    let writer = (source == Source::Member).then(|| (a.clone(), alice.clone()));
    let source = match source {
        Source::Member => a.clone(),
        Source::Mailbox => m.clone(),
    };
    Fixture {
        world,
        channel,
        member: (b, bob),
        source,
        recent: ids,
        attachments,
        away: Some(away),
        writer,
    }
}

impl Fixture {
    /// Recent fixture messages the member can read.
    fn readable(&mut self) -> usize {
        let (peer, me) = &self.member;
        let items = self
            .world
            .nodes
            .get_mut(peer)
            .unwrap()
            .read(me, &self.channel, 0, usize::MAX)
            .unwrap_or_default();
        items
            .iter()
            .filter(|item| self.recent.contains(&item.id) && matches!(item.body, Body::Chat { .. }))
            .count()
    }

    /// Connects the member to the source alone for `window_ms` over a link
    /// of `rate` bytes per second with `latency_ms` one-way latency.
    fn connect(&mut self, link: Link) -> Window {
        let member = self.member.0.clone();
        let source = self.source.clone();
        if let Some(node) = self.away.take() {
            self.world.nodes.insert(member.clone(), node);
        }
        let start = self.world.now_ms;
        // Events in time order: a datagram's arrival, or the end of its send.
        let mut events: BinaryHeap<Reverse<(u64, u64)>> = BinaryHeap::new();
        let mut arriving: BTreeMap<u64, Datagram> = BTreeMap::new();
        // Sends that end at an event: sender, destination and size.
        let mut sent: BTreeMap<u64, (PeerId, PeerId, usize)> = BTreeMap::new();
        let mut free_at: BTreeMap<PeerId, u64> = BTreeMap::new();
        let mut queues: BTreeMap<PeerId, SendQueues<Datagram>> = [&member, &source]
            .into_iter()
            .map(|peer| {
                let per_peer = if link.queued {
                    BYTES_PER_PEER
                } else {
                    usize::MAX
                };
                let queued = if link.queued {
                    QUEUED_BYTES_PER_PEER
                } else {
                    usize::MAX
                };
                (
                    peer.clone(),
                    SendQueues::new(per_peer, queued, SEND_TIMEOUT_MS),
                )
            })
            .collect();
        let mut sequence = 0;
        let mut window = Window {
            first_readable_ms: None,
            live_readable_ms: None,
            readable: 0,
            bytes_in: 0,
            bytes_out: 0,
            datagrams_in: 0,
            envelopes_in: 0,
            unique_in: 0,
            stored: 0,
            lost: 0,
            dropped: 0,
        };
        let held = self.world.valid(&member, &self.channel).len();
        let mut delivered = BTreeSet::new();
        let mut next_sync = 0;
        let mut live = None;
        let mut injected = false;
        loop {
            let next_event = events.peek().map(|Reverse((at, _))| *at);
            let inject_due = !injected && link.inject_ms.is_some_and(|ms| ms <= next_sync);
            let timer = if inject_due {
                link.inject_ms.unwrap()
            } else {
                next_sync
            };
            let timer_due = next_event.is_none_or(|at| timer <= at);
            let at = if timer_due {
                timer
            } else {
                next_event.unwrap()
            };
            if at > link.window_ms {
                break;
            }
            self.world.now_ms = start + at;
            let now = self.world.now_ms;
            if timer_due && inject_due {
                injected = true;
                if let Some((peer, me)) = self.writer.clone() {
                    live = Some(self.world.say(&peer, &me, &self.channel, "live"));
                }
            } else if timer_due {
                self.world.node(&member).sync(&source, now).unwrap();
                self.world.node(&source).sync(&member, now).unwrap();
                next_sync += SYNC_INTERVAL_MS;
            } else {
                let Reverse((_, id)) = events.pop().unwrap();
                if let Some((sender, destination, bytes)) = sent.remove(&id) {
                    queues
                        .get_mut(&sender)
                        .unwrap()
                        .completed(&destination, bytes);
                } else {
                    let datagram = arriving.remove(&id).unwrap();
                    let to_member = datagram.to == member;
                    if to_member {
                        window.bytes_in += datagram.bytes.len() as u64;
                        window.datagrams_in += 1;
                        if let Ok(Wire::Envelopes(batch)) = Wire::from_bytes(&datagram.bytes) {
                            for signed in &batch {
                                window.envelopes_in += 1;
                                if delivered.insert(signed.payload().to_vec()) {
                                    window.unique_in += 1;
                                }
                            }
                        }
                    } else {
                        window.bytes_out += datagram.bytes.len() as u64;
                    }
                    let waiting = queues[&datagram.to].bulk_waiting(&datagram.from);
                    let node = self.world.node(&datagram.to.clone());
                    node.set_bulk_waiting(&datagram.from, waiting);
                    node.handle(&datagram, now);
                    if to_member && window.first_readable_ms.is_none() && self.readable() > 0 {
                        window.first_readable_ms = Some(at);
                    }
                    if to_member
                        && window.live_readable_ms.is_none()
                        && live.as_ref().is_some_and(|id| self.can_read(id))
                    {
                        window.live_readable_ms = Some(at - link.inject_ms.unwrap());
                    }
                }
            }
            // Only the two ends of the link are reachable. Each queues what
            // its node produced, then sends what its queue allows.
            for peer in [&member, &source] {
                let other = if *peer == member { &source } else { &member };
                let produced: Vec<_> = self
                    .world
                    .node(peer)
                    .take_outbound()
                    .into_iter()
                    .filter(|outbound| outbound.datagram.to == *other)
                    .map(|outbound| {
                        let bytes = outbound.datagram.bytes.len();
                        (other.clone(), outbound.class, bytes, outbound.datagram)
                    })
                    .collect();
                let queue = queues.get_mut(peer).unwrap();
                queue.push(produced, at);
                // A driver continues responses once earlier ones have left.
                let mut produced = Vec::new();
                for drained in queue.take_drained() {
                    let node = self.world.node(peer);
                    node.responses_sent(&drained, now);
                    produced.extend(node.take_outbound().into_iter().filter_map(|outbound| {
                        (outbound.datagram.to == *other).then(|| {
                            let bytes = outbound.datagram.bytes.len();
                            (other.clone(), outbound.class, bytes, outbound.datagram)
                        })
                    }));
                }
                queue.push(produced, at);
                while let Some(next) = queue.next(at) {
                    let datagram = next.packet;
                    let busy = free_at.entry(peer.clone()).or_insert(0);
                    let done = (*busy).max(at) + datagram.bytes.len() as u64 * 1_000 / link.rate;
                    *busy = done;
                    sequence += 1;
                    sent.insert(sequence, (peer.clone(), other.clone(), next.bytes));
                    events.push(Reverse((done, sequence)));
                    sequence += 1;
                    events.push(Reverse((done + link.latency_ms, sequence)));
                    arriving.insert(sequence, datagram);
                }
            }
        }
        // The connection ends: nothing waits for it any longer.
        self.world.node(&member).set_bulk_waiting(&source, false);
        self.world.node(&source).set_bulk_waiting(&member, false);
        window.lost = arriving.len() + queues.values().map(SendQueues::waiting).sum::<usize>();
        window.dropped = queues.values().map(SendQueues::dropped).sum();
        window.readable = self.readable();
        window.stored = self.world.valid(&member, &self.channel).len() - held;
        self.world.now_ms = start + link.window_ms;
        window
    }

    /// Whether the member can read message `id`.
    fn can_read(&mut self, id: &MsgId) -> bool {
        let (peer, me) = &self.member;
        self.world
            .nodes
            .get_mut(peer)
            .unwrap()
            .read(me, &self.channel, 0, usize::MAX)
            .unwrap_or_default()
            .iter()
            .any(|item| item.id == *id && matches!(item.body, Body::Chat { .. }))
    }

    /// Reconnects without a byte budget until the member holds every valid
    /// entry the source holds, then checks every missed attachment. Returns
    /// the rounds taken.
    fn converge(&mut self) -> usize {
        let (member, me) = self.member.clone();
        let others: Vec<PeerId> = self
            .world
            .nodes
            .keys()
            .filter(|peer| **peer != member && **peer != self.source)
            .cloned()
            .collect();
        let parked: Vec<(PeerId, Node)> = others
            .into_iter()
            .map(|peer| {
                let node = self.world.nodes.remove(&peer).unwrap();
                (peer, node)
            })
            .collect();
        let source = self.source.clone();
        // Rounds 2 s apart, as the daemon's, so that quotas refill.
        self.world.round_ms = 2_000;
        let rounds = self.world.catch_up(&source, &member, &self.channel);
        self.world.round_ms = 0;
        let items = self
            .world
            .node(&member)
            .read(&me, &self.channel, 0, usize::MAX)
            .unwrap();
        for (message, length) in &self.attachments {
            let item = items.iter().find(|item| item.id == *message).unwrap();
            let hash = &item.body.content().unwrap().attachments[0].hash;
            let file = self
                .world
                .node(&member)
                .attachment(&me, &self.channel, message, hash)
                .unwrap();
            assert_eq!(file.bytes.len(), *length);
        }
        assert_eq!(self.readable(), self.recent.len());
        self.world.nodes.extend(parked);
        rounds
    }
}

/// The first workload of ADR 0084 with a member and with a keyless mailbox
/// as the only reachable source. Prints one line per source.
#[test]
#[ignore = "release benchmark of catch-up during a short connection"]
fn benchmark_catch_up_in_a_short_connection() {
    let old = setting("AIRC_CATCH_UP_OLD", 1_200);
    let files = setting("AIRC_CATCH_UP_FILES", 4);
    let file_bytes = setting("AIRC_CATCH_UP_FILE_BYTES", 1 << 20);
    let recent = setting("AIRC_CATCH_UP_RECENT", 120);
    let rate = setting("AIRC_CATCH_UP_RATE", 128 * 1024);
    let latency = setting("AIRC_CATCH_UP_LATENCY_MS", 40);
    let window_ms = setting("AIRC_CATCH_UP_WINDOW_MS", 30_000);
    let inject_ms = setting("AIRC_CATCH_UP_INJECT_MS", 5_000);
    let queued = setting("AIRC_CATCH_UP_QUEUES", 1) != 0;
    let link = Link {
        rate,
        latency_ms: latency,
        window_ms,
        queued,
        inject_ms: Some(inject_ms),
    };
    for source in [Source::Member, Source::Mailbox] {
        let mut fixture = fixture(source, old, files, file_bytes, recent);
        let window = fixture.connect(link);
        let rounds = fixture.converge();
        let shown = |ms: Option<u64>| ms.map_or_else(|| "none".to_owned(), |ms| ms.to_string());
        println!(
            "catch_up source={} queues={queued} old={old} files={files} file_bytes={file_bytes} \
             recent={recent} rate={rate} latency_ms={latency} window_ms={window_ms} \
             first_readable_ms={} live_readable_ms={} readable={}/{recent} stored={} \
             envelopes_in={} unique_in={} bytes_in={} bytes_out={} datagrams_in={} lost={} \
             dropped={} converge_rounds={rounds}",
            source.name(),
            shown(window.first_readable_ms),
            shown(window.live_readable_ms),
            window.readable,
            window.stored,
            window.envelopes_in,
            window.unique_in,
            window.bytes_in,
            window.bytes_out,
            window.datagrams_in,
            window.lost,
            window.dropped,
        );
    }
}
