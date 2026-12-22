//! Sync pacing (ADR 0086): backlogs sized by the schedule's limits, a
//! connection driven as a daemon drives one, and what crossed it.

use super::*;
use crate::catch_up::{BYTES_PER_PEER, QUEUED_BYTES_PER_PEER, SEND_TIMEOUT_MS, SYNC_INTERVAL_MS};
use airc_node::{SendClass, SendQueues};
use airc_proto::LogWindow;
use airc_proto::limits;

/// What crossed the connections of a scenario.
#[derive(Default)]
pub(super) struct Traffic {
    /// Envelopes delivered to each node, by signed payload, with the number
    /// of copies, and those of them that responses carried.
    delivered: BTreeMap<PeerId, BTreeMap<Vec<u8>, usize>>,
    answered: BTreeMap<PeerId, BTreeMap<Vec<u8>, usize>>,
    /// Envelopes each node queued for each peer: sender, then destination.
    queued: BTreeMap<(PeerId, PeerId), usize>,
    /// Pages each node summarized: window and subscriptions.
    pages: BTreeMap<PeerId, BTreeSet<(LogWindow, BTreeSet<MsgId>)>>,
    /// Datagrams that carried envelopes other than a pushed message's and
    /// started while that message's datagram was queued to the same peer.
    passed_pushes: usize,
    /// Datagrams carrying a pushed message that started.
    pushes: usize,
}

/// The value of a limit of the sync schedule that a step names, or of a
/// whole number.
fn limit(name: &str) -> u64 {
    if let Ok(number) = name.parse() {
        return number;
    }
    let value = match name {
        "MAX_SYNC_RESPONSE" => airc_node::MAX_SYNC_RESPONSE,
        "MAX_IN_TRANSIT" => airc_node::MAX_IN_TRANSIT,
        "PAGE_RANGES" => airc_node::PAGE_RANGES,
        "PAGE_SUBSCRIPTIONS" => airc_node::PAGE_SUBSCRIPTIONS,
        "PAGES_PER_SYNC" => airc_node::PAGES_PER_SYNC,
        "IN_TRANSIT_MS" => return airc_node::IN_TRANSIT_MS,
        "SEND_TIMEOUT_MS" => return SEND_TIMEOUT_MS,
        other => panic!("no limit named {other:?}"),
    };
    u64::try_from(value).unwrap()
}

/// The number that `expression` states: whole numbers and limit names
/// joined by `×`, `÷` (whole division), `+` and `-`, as in
/// `2 × PAGES_PER_SYNC × PAGE_RANGES + 2`.
fn count(expression: &str) -> u64 {
    let (mut sum, mut sign, mut product) = (0i128, 1i128, 1i128);
    let mut divide = false;
    let mut tokens = expression.split_whitespace();
    loop {
        let operand = i128::from(limit(
            tokens
                .next()
                .unwrap_or_else(|| panic!("{expression:?} ends with an operator")),
        ));
        product = if divide {
            product / operand
        } else {
            product * operand
        };
        divide = false;
        match tokens.next() {
            Some("×") => continue,
            Some("÷") => divide = true,
            Some("+") => (sum, sign, product) = (sum + sign * product, 1, 1),
            Some("-") => (sum, sign, product) = (sum + sign * product, -1, 1),
            None => break u64::try_from(sum + sign * product).unwrap(),
            Some(other) => panic!("{other:?} in {expression:?} is not an operator"),
        }
    }
}

fn envelopes(datagram: &Datagram) -> Vec<Vec<u8>> {
    match Wire::from_bytes(&datagram.bytes) {
        Ok(Wire::Envelopes(batch)) => batch
            .iter()
            .map(|signed| signed.payload().to_vec())
            .collect(),
        _ => Vec::new(),
    }
}

#[when(regex = r"^(\w+) sends (.+) messages(?:, (\w+) receiving every other one)?$")]
fn send_count(s: &mut Scenario, author: String, number: String, receiver: String) {
    let c = s.channel();
    let author_peer = c.participants[&author].0.clone();
    let mut alternate = Vec::new();
    for index in 0..count(&number) {
        let id = c
            .send(&author, &format!("{author} {index}"), None, None)
            .unwrap();
        if index % 2 == 0 {
            alternate.extend(c.world.node(&author_peer).export(&c.id, &id));
        }
    }
    c.world.node(&author_peer).take_outbox();
    if receiver.is_empty() {
        return;
    }
    let to = c.participants[&receiver].0.clone();
    let now = c.world.now_ms;
    for batch in alternate.chunks(limits::MAX_BATCH) {
        let datagram = Datagram {
            from: author_peer.clone(),
            to: to.clone(),
            bytes: Wire::Envelopes(batch.to_vec()).to_bytes().unwrap().into(),
        };
        c.world.node(&to).handle(&datagram, now);
    }
    c.world.node(&to).take_outbox();
}

#[when(regex = r"^(\w+) creates (.+) sub-channels with a message in each$")]
fn subchannels_with_messages(s: &mut Scenario, author: String, number: String) {
    let c = s.channel();
    let (peer, key) = c.participants[&author].clone();
    for index in 0..count(&number) {
        let (node, retry, now) = c.world.fresh_request(&peer);
        let sub = node
            .create_subchannel(
                &key,
                &c.id,
                SubchannelDraft {
                    parent: None,
                    name: format!("sub{index}"),
                    description: String::new(),
                },
                retry,
                now,
            )
            .unwrap();
        let text = format!("In sub{index}");
        c.send_in(&author, &text, None, None, None, Some(&sub))
            .unwrap();
    }
    c.world.node(&peer).take_outbox();
}

#[when(regex = r"^(\w+) admits (.+) readers who stay offline$")]
fn offline_readers(s: &mut Scenario, admin: String, number: String) {
    let c = s.channel();
    let (peer, key) = c.participants[&admin].clone();
    for index in 1..=count(&number) {
        let name = format!("Reader{index}");
        let keys = Identity::named(&c.world.registry, c.world.suite, &name).keys;
        c.world
            .kems
            .insert(keys.signing.clone(), keys.encapsulation);
        c.world.grant(
            &peer,
            &key,
            &c.id,
            &keys.signing,
            Role::Reader,
            HistoryAccess::Full,
        );
        let endpoint = PeerId(name.as_bytes().to_vec());
        assert!(
            c.participants
                .insert(name, (endpoint, keys.signing))
                .is_none()
        );
    }
    c.world.node(&peer).take_outbox();
}

#[then(regex = r"^(\w+) holds an entry of more than (\d+) KiB$")]
fn large_entry(s: &mut Scenario, holder: String, kib: usize) {
    let c = s.channel();
    let peer = c.participants[&holder].0.clone();
    let largest = c
        .world
        .valid(&peer, &c.id)
        .iter()
        .filter_map(|id| c.world.node(&peer).export(&c.id, id))
        .map(|signed| signed.payload().len() + signed.signature().bytes.len())
        .max()
        .unwrap_or_default();
    assert!(
        largest > kib * 1024,
        "the largest entry has {largest} bytes"
    );
}

/// A datagram queued by a node's driver, with the order it was queued in.
struct Queued {
    order: u64,
    class: SendClass,
    datagram: Datagram,
}

/// What happens next on a connection.
enum Event {
    Round,
    Write,
    Arrive(Datagram, SendClass),
    /// A send from the first peer to the second of that many bytes ends.
    End(PeerId, PeerId, usize),
}

/// The connection of two nodes, each sending through per-peer queues as
/// the daemon's driver does: sync rounds every [`SYNC_INTERVAL_MS`] in each
/// direction, a send that ends once the receiver has read it, or at
/// [`SEND_TIMEOUT_MS`] if the receiver reads nothing, responses continued
/// as each queue drains, and the nodes ticked at each round.
struct Connection {
    ends: [PeerId; 2],
    /// Bytes per second in each direction; none is unlimited.
    rate: Option<u64>,
    /// A peer that reads nothing that is sent to it.
    deaf: Option<PeerId>,
    queues: BTreeMap<PeerId, SendQueues<Queued>>,
    free_at: BTreeMap<PeerId, u64>,
    events: BTreeMap<(u64, u64), Event>,
    sequence: u64,
    /// The order and destination of the datagram that carries the pushed
    /// message, from when it is queued until it starts.
    push: Option<(u64, PeerId)>,
    pushed: Option<Vec<u8>>,
}

impl Connection {
    fn at(&mut self, ms: u64, event: Event) {
        self.sequence += 1;
        self.events.insert((ms, self.sequence), event);
    }

    fn other(&self, peer: &PeerId) -> PeerId {
        self.ends.iter().find(|end| *end != peer).unwrap().clone()
    }

    /// Queues what each node produced and starts what its queue allows.
    fn pump(&mut self, world: &mut World, traffic: &mut Traffic) {
        let now = world.now_ms;
        for peer in self.ends.clone() {
            let other = self.other(&peer);
            let mut produced = world.node(&peer).take_outbound();
            for drained in self.queues.get_mut(&peer).unwrap().take_drained() {
                let node = world.node(&peer);
                node.responses_sent(&drained, now);
                produced.extend(node.take_outbound());
            }
            let mut items = Vec::new();
            for outbound in produced {
                if outbound.datagram.to != other {
                    continue;
                }
                self.sequence += 1;
                let carried = envelopes(&outbound.datagram);
                *traffic
                    .queued
                    .entry((peer.clone(), other.clone()))
                    .or_default() += carried.len();
                if self
                    .pushed
                    .as_ref()
                    .is_some_and(|push| carried.contains(push))
                    && self.push.is_none()
                {
                    self.push = Some((self.sequence, other.clone()));
                }
                let bytes = outbound.datagram.bytes.len();
                let queued = Queued {
                    order: self.sequence,
                    class: outbound.class,
                    datagram: outbound.datagram,
                };
                items.push((other.clone(), outbound.class, bytes, queued));
            }
            self.queues.get_mut(&peer).unwrap().push(items, now);
            while let Some(next) = self.queues.get_mut(&peer).unwrap().next(now) {
                let datagram = next.packet.datagram;
                if let Some((order, to)) = &self.push {
                    if *order == next.packet.order {
                        self.push = None;
                        self.pushed = None;
                        traffic.pushes += 1;
                    } else if *to == datagram.to && !envelopes(&datagram).is_empty() {
                        traffic.passed_pushes += 1;
                    }
                }
                let to = datagram.to.clone();
                if self.deaf.as_ref() == Some(&to) {
                    self.sequence += 1;
                    let key = (now + SEND_TIMEOUT_MS, self.sequence);
                    self.events
                        .insert(key, Event::End(peer.clone(), to, next.bytes));
                    continue;
                }
                let busy = self.free_at.entry(peer.clone()).or_insert(0);
                let took = self.rate.map_or(0, |rate| next.bytes as u64 * 1_000 / rate);
                let done = (*busy).max(now) + took;
                *busy = done;
                self.at(done, Event::Arrive(datagram, next.packet.class));
                self.at(done, Event::End(peer.clone(), to, next.bytes));
            }
        }
    }

    fn deliver(
        &mut self,
        world: &mut World,
        datagram: Datagram,
        class: SendClass,
        traffic: &mut Traffic,
    ) {
        let now = world.now_ms;
        for payload in envelopes(&datagram) {
            if class == SendClass::Bulk {
                let answered = traffic.answered.entry(datagram.to.clone()).or_default();
                *answered.entry(payload.clone()).or_default() += 1;
            }
            let copies = traffic.delivered.entry(datagram.to.clone()).or_default();
            *copies.entry(payload).or_default() += 1;
        }
        if let Ok(wire) = Wire::from_bytes(&datagram.bytes) {
            let pages = traffic.pages.entry(datagram.from.clone()).or_default();
            match wire {
                Wire::Sync { summaries, .. } => pages.extend(
                    summaries
                        .into_iter()
                        .map(|summary| (summary.window, summary.subscribed)),
                ),
                Wire::NamedSync { summaries, .. } => pages.extend(
                    summaries
                        .into_iter()
                        .map(|summary| (summary.window, summary.subscribed)),
                ),
                _ => {}
            }
        }
        let waiting = self.queues[&datagram.to].bulk_waiting(&datagram.from);
        let node = world.node(&datagram.to);
        node.set_bulk_waiting(&datagram.from, waiting);
        node.handle(&datagram, now);
    }
}

#[when(
    regex = r#"^(\w+) and (\w+) stay connected for (.+) (seconds|milliseconds)(?: at (\d+) KiB/s)?(?:, (\w+) reading nothing)?(?:, (\w+) sending "([^"]+)" after (\d+) seconds?)?$"#
)]
#[allow(clippy::too_many_arguments)]
fn stay_connected(
    s: &mut Scenario,
    first: String,
    second: String,
    duration: String,
    unit: String,
    kib: String,
    deaf: String,
    writer: String,
    text: String,
    write_after: String,
) {
    let mut traffic = std::mem::take(&mut s.traffic);
    let c = s.channel();
    let ends = [
        c.participants[&first].0.clone(),
        c.participants[&second].0.clone(),
    ];
    let start = c.world.now_ms;
    let scale = if unit == "seconds" { 1_000 } else { 1 };
    let end = start + count(&duration) * scale;
    let mut connection = Connection {
        ends: ends.clone(),
        rate: (!kib.is_empty()).then(|| kib.parse::<u64>().unwrap() * 1024),
        deaf: (!deaf.is_empty()).then(|| c.participants[&deaf].0.clone()),
        queues: ends
            .iter()
            .map(|peer| {
                let queue = SendQueues::new(BYTES_PER_PEER, QUEUED_BYTES_PER_PEER, SEND_TIMEOUT_MS);
                (peer.clone(), queue)
            })
            .collect(),
        free_at: BTreeMap::new(),
        events: BTreeMap::new(),
        sequence: 0,
        push: None,
        pushed: None,
    };
    connection.at(start, Event::Round);
    if !writer.is_empty() {
        connection.at(
            start + write_after.parse::<u64>().unwrap() * 1_000,
            Event::Write,
        );
    }
    while let Some(entry) = connection.events.first_entry() {
        let (at, _) = *entry.key();
        if at > end {
            break;
        }
        let event = entry.remove();
        c.world.advance_to(at);
        match event {
            Event::Round => {
                for (from, to) in [(&ends[0], &ends[1]), (&ends[1], &ends[0])] {
                    let node = c.world.node(from);
                    node.tick(at);
                    node.sync(to, at).unwrap();
                }
                connection.at(at + SYNC_INTERVAL_MS, Event::Round);
            }
            Event::Write => {
                let id = c.send(&writer, &text, None, None).unwrap();
                let peer = &c.participants[&writer].0;
                let pushed = c.world.nodes[peer].export(&c.id, &id).unwrap();
                connection.pushed = Some(pushed.payload().to_vec());
            }
            Event::Arrive(datagram, class) => {
                connection.deliver(&mut c.world, datagram, class, &mut traffic);
            }
            Event::End(sender, to, bytes) => {
                connection
                    .queues
                    .get_mut(&sender)
                    .unwrap()
                    .completed(&to, bytes);
            }
        }
        connection.pump(&mut c.world, &mut traffic);
    }
    // The connection ends: nothing waits for it any longer.
    for (peer, other) in [(&ends[0], &ends[1]), (&ends[1], &ends[0])] {
        c.world.node(peer).set_bulk_waiting(other, false);
    }
    c.world.advance_to(end);
    s.traffic = traffic;
}

#[then(regex = r"^(no envelope reached (\w+) twice|responses carried no envelope to (\w+) twice)$")]
fn no_repeats(s: &mut Scenario, statement: String, any: String, answered: String) {
    let receiver = if any.is_empty() { answered } else { any };
    let peer = s.channel().participants[&receiver].0.clone();
    let copies = if statement.starts_with("no envelope") {
        s.traffic.delivered.get(&peer)
    } else {
        s.traffic.answered.get(&peer)
    };
    assert!(
        copies.is_some_and(|copies| !copies.is_empty()),
        "no envelope reached {receiver}"
    );
    let repeated = copies
        .into_iter()
        .flat_map(BTreeMap::values)
        .filter(|copies| **copies > 1)
        .count();
    assert_eq!(
        repeated, 0,
        "envelopes that reached {receiver} more than once"
    );
}

#[then(regex = r"^(\w+) queued at most (.+) envelopes for (\w+)$")]
fn queued_at_most(s: &mut Scenario, sender: String, number: String, receiver: String) {
    let c = s.channel();
    let key = (
        c.participants[&sender].0.clone(),
        c.participants[&receiver].0.clone(),
    );
    let queued = s.traffic.queued.get(&key).copied().unwrap_or_default();
    let most = usize::try_from(count(&number)).unwrap();
    assert!(queued > 0, "{sender} queued nothing for {receiver}");
    assert!(
        queued <= most,
        "{sender} queued {queued} envelopes for {receiver}"
    );
}

#[then(regex = r"^(\w+) summarized more than (.+) distinct pages$")]
fn distinct_pages(s: &mut Scenario, sender: String, number: String) {
    let peer = s.channel().participants[&sender].0.clone();
    let pages = s.traffic.pages.get(&peer).map_or(0, BTreeSet::len);
    assert!(
        pages as u64 > count(&number),
        "{sender} summarized {pages} pages"
    );
}

#[then(regex = r"^(\w+) summarized the subscriptions of one window on more than one page$")]
fn subscriptions_split(s: &mut Scenario, sender: String) {
    let peer = s.channel().participants[&sender].0.clone();
    let pages = &s.traffic.pages[&peer];
    let split = pages.iter().any(|(window, subscribed)| {
        pages.iter().any(|(other, others)| {
            other == window
                && !subscribed.is_empty()
                && !others.is_empty()
                && subscribed.is_disjoint(others)
        })
    });
    assert!(
        split,
        "no window of {sender}'s summaries had its subscriptions split"
    );
}

/// Whether two windows share a position: each starts before the other
/// ends, a window without an end ending after every position.
fn overlap(one: &LogWindow, other: &LogWindow) -> bool {
    let before = |after: &Option<(PublicKey, u64)>, through: &Option<(PublicKey, u64)>| {
        through.is_none() || after < through
    };
    before(&one.after, &other.through) && before(&other.after, &one.through)
}

#[then(regex = r"^a window of (\w+)'s summaries moved$")]
fn window_moved(s: &mut Scenario, sender: String) {
    let peer = s.channel().participants[&sender].0.clone();
    let windows: BTreeSet<&LogWindow> = s.traffic.pages[&peer]
        .iter()
        .map(|(window, _)| window)
        .collect();
    let moved = windows.iter().any(|window| {
        windows
            .iter()
            .any(|other| other != window && overlap(window, other))
    });
    assert!(
        moved,
        "no window of {sender}'s summaries moved: {} windows",
        windows.len()
    );
}

#[then(regex = r"^no datagram of envelopes was sent before a pushed message queued ahead of it$")]
fn push_not_passed(s: &mut Scenario) {
    assert_eq!(
        s.traffic.pushes, 1,
        "datagrams that carried the pushed message"
    );
    assert_eq!(
        s.traffic.passed_pushes, 0,
        "datagrams that passed the pushed message"
    );
}

#[when(regex = r"^(.+) milliseconds? pass(?:es)?$")]
fn milliseconds_pass(s: &mut Scenario, duration: String) {
    let c = s.channel();
    let now = c.world.now_ms + count(&duration);
    c.world.advance_to(now);
}

#[when(regex = r"^(\w+)'s node ticks$")]
fn node_ticks(s: &mut Scenario, ticker: String) {
    let c = s.channel();
    let now = c.world.now_ms;
    let peer = c.participants[&ticker].0.clone();
    c.world.node(&peer).tick(now);
}

#[when(regex = r"^(\w+)'s responses to (\w+) leave (?:her|his|its) queue(?: (.+) times)?$")]
fn responses_leave(s: &mut Scenario, sender: String, receiver: String, times: String) {
    let c = s.channel();
    let from = c.participants[&sender].0.clone();
    let to = c.participants[&receiver].0.clone();
    let now = c.world.now_ms;
    let times = if times.is_empty() { 1 } else { count(&times) };
    for _ in 0..times {
        // What earlier drains queued is lost: only the last stays queued.
        c.world.node(&from).take_outbox();
        c.world.node(&from).responses_sent(&to, now);
    }
}

#[then(regex = r"^(\w+) (keeps|keeps no) pacing state for (\w+)$")]
fn pacing_state(s: &mut Scenario, holder: String, state: String, peer: String) {
    let c = s.channel();
    let of = c.participants[&peer].0.clone();
    let holder_peer = c.participants[&holder].0.clone();
    let keeps = c.world.node(&holder_peer).keeps_pacing_state(&of);
    assert_eq!(
        keeps,
        state == "keeps",
        "{holder} {state} pacing state for {peer}"
    );
}
