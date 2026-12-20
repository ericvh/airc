//! Ingress: the datagrams read from connections that wait for the
//! application, and the order in which `Transport::recv` hands them over.
//!
//! Each endpoint is a flow with at most one datagram waiting per open
//! connection. A connection reads its next stream only once its datagram
//! is taken, so a flow that is not served slows its sender down.
//!
//! Flows are served by start-time fair queueing over their cost: the bytes
//! of each datagram, counted as the time they take at the node-wide byte
//! rate, and the work the application reports for the endpoint with
//! [`Ingress::charge`]. Endpoints the application named (added by address,
//! or dialed) and other endpoints are two classes that share the service
//! equally while both have datagrams waiting. A flow whose work allowance
//! is used up waits until it refills, and every datagram waits for the
//! node-wide byte allowance.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::sync::Notify;

use super::Verdict;
use crate::{Datagram, Limits, MAX_DATAGRAM_BYTES, PeerId};

const NANOS_PER_SECOND: u128 = 1_000_000_000;

/// The ingress was closed: no datagram is taken any more.
#[derive(Debug)]
pub(super) struct Closed;

/// Datagrams waiting for the application, by endpoint.
pub(super) struct Ingress {
    state: Mutex<State>,
    /// Woken when a datagram is queued or the ingress closes.
    queued: Notify,
}

pub(super) struct Queued {
    pub(super) datagram: Datagram,
    /// Proof state of the connection that read this datagram. It can
    /// finish authenticating while the datagram waits in its flow.
    pub(super) verdict: Arc<Mutex<Verdict>>,
}

/// An allowance that refills at a rate up to a burst, and that a charge
/// can take below zero.
#[derive(Clone, Copy, Debug)]
struct Allowance {
    /// Units available; negative while in debt.
    units: i128,
    /// Units regained per second.
    rate: u128,
    /// Most units held.
    burst: i128,
    /// Time up to which the refill is counted.
    refilled: Instant,
}

impl Allowance {
    fn new(rate: u128, burst: u128, now: Instant) -> Self {
        let burst = i128::try_from(burst).unwrap_or(i128::MAX);
        Self {
            units: burst,
            rate,
            burst,
            refilled: now,
        }
    }

    /// Adds what was earned up to `now`. Time that has not yet earned a
    /// whole unit is kept for the next refill.
    fn refill(&mut self, now: Instant) {
        if self.units >= self.burst || self.rate == 0 {
            self.units = self.units.min(self.burst);
            self.refilled = self.refilled.max(now);
            return;
        }
        let elapsed = now.saturating_duration_since(self.refilled).as_nanos();
        let earned = elapsed.saturating_mul(self.rate) / NANOS_PER_SECOND;
        if earned == 0 {
            return;
        }
        let earned = i128::try_from(earned).unwrap_or(i128::MAX);
        let units = self.units.saturating_add(earned);
        if units >= self.burst {
            self.units = self.burst;
            self.refilled = now;
        } else {
            self.units = units;
            let spent = earned.unsigned_abs() * NANOS_PER_SECOND / self.rate;
            self.refilled += duration(spent);
        }
    }

    /// When the allowance is above `floor` again, if it is not now.
    fn above(&self, floor: i128, now: Instant) -> Option<Instant> {
        if self.units > floor {
            return None;
        }
        if self.rate == 0 {
            // Never refills: a far time, rechecked when anything changes.
            return Some(now + Duration::from_secs(3600));
        }
        let missing = (floor - self.units).unsigned_abs() + 1;
        let wait = (missing * NANOS_PER_SECOND).div_ceil(self.rate);
        Some(self.refilled.max(now) + duration(wait))
    }

    /// Spends `units`. The debt goes no lower than one burst, so one costly
    /// charge holds the allowance back for at most two bursts' time.
    fn take(&mut self, units: u128) {
        let units = i128::try_from(units).unwrap_or(i128::MAX);
        self.units = self.units.saturating_sub(units).max(-self.burst);
    }
}

fn duration(nanos: u128) -> Duration {
    Duration::from_nanos(u64::try_from(nanos).unwrap_or(u64::MAX))
}

/// Endpoints without a connection whose unpaid work debt is kept, at most.
/// A debt is paid within two work bursts, so a sweep frees places.
const MAX_DEBTS: usize = 4096;

/// Where a flow with datagrams waits.
#[derive(Clone, Copy, Debug)]
enum Place {
    /// Among the flows its class may serve, by its start tag.
    Eligible(usize, u128),
    /// For its work allowance, until then.
    Waiting(Instant),
}

struct Flow {
    queue: VecDeque<Queued>,
    /// Connections with the endpoint whose reads feed this flow.
    connections: usize,
    /// How many of them are with an endpoint the application named. A
    /// connection's class is fixed when it opens.
    named: usize,
    /// Start tag: the cost served to the flow, as the virtual time of its
    /// class when it last began to wait.
    tag: u128,
    /// Work allowance, in nanoseconds of reported work.
    work: Allowance,
    /// Woken when a datagram of the flow is taken.
    space: Arc<Notify>,
    /// Where the flow waits while it has datagrams.
    place: Option<Place>,
}

impl Flow {
    fn class(&self) -> usize {
        usize::from(self.named > 0)
    }
}

#[derive(Default)]
struct Schedule {
    /// Flows with datagrams and work allowance, by class and start tag.
    eligible: [BTreeSet<(u128, PeerId)>; 2],
    /// Flows with datagrams that wait for work allowance, by when.
    waiting: BTreeSet<(Instant, PeerId)>,
}

impl Schedule {
    /// Only nonempty flows have a place. Their front datagram identifies
    /// the peer, so callers can reuse the flow they already looked up.
    fn update(&mut self, flow: &mut Flow, now: Instant) {
        let Some(front) = flow.queue.front() else {
            debug_assert!(flow.place.is_none());
            return;
        };
        let peer = &front.datagram.from;
        match flow.place {
            Some(Place::Eligible(class, tag)) => {
                self.eligible[class].remove(&(tag, peer.clone()));
            }
            Some(Place::Waiting(at)) => {
                self.waiting.remove(&(at, peer.clone()));
            }
            None => {}
        }
        flow.work.refill(now);
        match flow.work.above(0, now) {
            None => {
                let class = flow.class();
                flow.place = Some(Place::Eligible(class, flow.tag));
                self.eligible[class].insert((flow.tag, peer.clone()));
            }
            Some(at) => {
                flow.place = Some(Place::Waiting(at));
                self.waiting.insert((at, peer.clone()));
            }
        }
    }
}

struct State {
    limits: Limits,
    /// Flows of endpoints with a connection or a waiting datagram.
    flows: HashMap<PeerId, Flow>,
    schedule: Schedule,
    /// Work debt of endpoints whose flow ended, until paid. A new
    /// connection of the endpoint takes it back.
    debts: HashMap<PeerId, Allowance>,
    /// Cost served to each class: endpoints not named, then named.
    served: [u128; 2],
    /// Virtual time of each class: the start tag of its flow served last.
    virtual_time: [u128; 2],
    /// Node-wide byte allowance.
    bytes: Allowance,
    closed: bool,
}

/// What [`State::take`] found.
enum Take {
    Datagram(Queued),
    /// Nothing waits.
    Empty,
    /// Datagrams wait for an allowance until then.
    Until(Instant),
    Closed,
}

/// Nanoseconds at the node-wide byte rate. The stream read limit bounds
/// the product for one frame. Accumulated service still uses 128 bits.
fn byte_cost(bytes: usize, rate: u64) -> u128 {
    const { assert!(MAX_DATAGRAM_BYTES as u128 * NANOS_PER_SECOND <= u64::MAX as u128) }
    debug_assert!(bytes <= MAX_DATAGRAM_BYTES);
    u128::from(bytes as u64 * NANOS_PER_SECOND as u64 / rate.max(1))
}

impl State {
    fn work_allowance(&self, now: Instant) -> Allowance {
        Allowance::new(
            self.limits.work_per_second.as_nanos(),
            self.limits.work_burst.as_nanos(),
            now,
        )
    }

    /// Forgets `peer`'s flow once it has no connection and no datagram,
    /// keeping an unpaid work debt apart.
    fn prune(&mut self, peer: &PeerId, now: Instant) {
        if !self
            .flows
            .get(peer)
            .is_some_and(|flow| flow.connections == 0 && flow.queue.is_empty())
        {
            return;
        }
        let Some(mut flow) = self.flows.remove(peer) else {
            return;
        };
        flow.work.refill(now);
        if flow.work.units >= 0 {
            return;
        }
        if self.debts.len() >= MAX_DEBTS {
            self.debts.retain(|_, debt| {
                debt.refill(now);
                debt.units < 0
            });
        }
        if self.debts.len() < MAX_DEBTS {
            self.debts.insert(peer.clone(), flow.work);
        }
    }

    /// Counts a connection with `peer`.
    fn open(&mut self, peer: &PeerId, named: bool, now: Instant) {
        if !self.flows.contains_key(peer) {
            let work = self
                .debts
                .remove(peer)
                .unwrap_or_else(|| self.work_allowance(now));
            self.flows.insert(
                peer.clone(),
                Flow {
                    queue: VecDeque::new(),
                    connections: 0,
                    named: 0,
                    tag: 0,
                    work,
                    space: Arc::new(Notify::new()),
                    place: None,
                },
            );
        }
        let flow = self.flows.get_mut(peer).expect("inserted");
        flow.connections += 1;
        flow.named += usize::from(named);
        self.schedule.update(flow, now);
    }

    /// Uncounts a connection with `peer`.
    fn close_connection(&mut self, peer: &PeerId, named: bool, now: Instant) {
        if let Some(flow) = self.flows.get_mut(peer) {
            flow.connections = flow.connections.saturating_sub(1);
            if named {
                flow.named = flow.named.saturating_sub(1);
            }
            // The flow's class may have changed.
            self.schedule.update(flow, now);
        }
        self.prune(peer, now);
    }

    /// The notification to wait on if `peer`'s flow holds a datagram for
    /// each of its connections.
    fn full(&self, peer: &PeerId) -> Option<Arc<Notify>> {
        let flow = self
            .flows
            .get(peer)
            .expect("an open connection keeps its flow");
        (flow.queue.len() >= flow.connections.max(1)).then(|| Arc::clone(&flow.space))
    }

    fn enqueue(&mut self, queued: Queued, now: Instant) {
        let virtual_time = self.virtual_time;
        let flow = self
            .flows
            .get_mut(&queued.datagram.from)
            .expect("an open connection keeps its flow");
        if flow.queue.is_empty() {
            // A flow that begins to wait starts at its class's virtual
            // time: idle time is not saved up.
            flow.tag = flow.tag.max(virtual_time[flow.class()]);
        }
        // A single connection can queue one datagram. Avoid reserving a
        // batch of slots on the first arrival or any slots before it.
        if flow.queue.capacity() == 0 {
            flow.queue.reserve_exact(1);
        }
        flow.queue.push_back(queued);
        self.schedule.update(flow, now);
    }

    fn take(&mut self, now: Instant) -> Take {
        if self.closed {
            return Take::Closed;
        }
        while self
            .schedule
            .waiting
            .first()
            .is_some_and(|(at, _)| *at <= now)
        {
            let (_, peer) = self.schedule.waiting.pop_first().expect("due");
            let flow = self.flows.get_mut(&peer).expect("waiting flow");
            flow.place = None;
            self.schedule.update(flow, now);
        }
        let eligible = &self.schedule.eligible;
        let class = match (!eligible[0].is_empty(), !eligible[1].is_empty()) {
            (true, true) => usize::from(self.served[1] < self.served[0]),
            (true, false) => 0,
            (false, true) => 1,
            (false, false) => {
                return self
                    .schedule
                    .waiting
                    .first()
                    .map_or(Take::Empty, |(at, _)| Take::Until(*at));
            }
        };
        self.bytes.refill(now);
        if let Some(at) = self.bytes.above(-1, now) {
            return Take::Until(at);
        }
        let (_, peer) = self.schedule.eligible[class].pop_first().expect("chosen");
        let flow = self.flows.get_mut(&peer).expect("an eligible flow exists");
        flow.place = None;
        let queued = flow
            .queue
            .pop_front()
            .expect("an eligible flow has a datagram");
        let size = queued.datagram.bytes.len();
        let cost = byte_cost(size, self.limits.node_bytes_per_second);
        self.virtual_time[class] = flow.tag;
        flow.tag = flow.tag.saturating_add(cost);
        flow.space.notify_one();
        self.bytes.take(size as u128);
        self.served[class] = self.served[class].saturating_add(cost);
        // A class with nothing it may serve banks no service for later,
        // also while its flows wait for work allowance.
        let other = 1 - class;
        if self.schedule.eligible[other].is_empty() {
            self.served[other] = self.served[other].max(self.served[class]);
            self.virtual_time[other] = self.virtual_time[other].max(self.virtual_time[class]);
        }
        if !flow.queue.is_empty() {
            self.schedule.update(flow, now);
        } else if flow.connections == 0 {
            self.prune(&peer, now);
        }
        Take::Datagram(queued)
    }

    fn charge(&mut self, peer: &PeerId, work: Duration, now: Instant) {
        let nanos = work.as_nanos();
        let Some(flow) = self.flows.get_mut(peer) else {
            // The flow ended: a kept debt grows.
            if let Some(debt) = self.debts.get_mut(peer) {
                debt.refill(now);
                debt.take(nanos);
            }
            return;
        };
        flow.work.refill(now);
        flow.work.take(nanos);
        flow.tag = flow.tag.saturating_add(nanos);
        let class = flow.class();
        self.served[class] = self.served[class].saturating_add(nanos);
        if !flow.queue.is_empty() {
            self.schedule.update(flow, now);
        }
    }
}

/// A connection's place in its endpoint's flow, from [`Ingress::open`]
/// until dropped.
pub(super) struct Opened {
    ingress: Arc<Ingress>,
    peer: PeerId,
    named: bool,
}

impl Drop for Opened {
    fn drop(&mut self) {
        let mut state = self.ingress.state.lock().expect("lock");
        state.close_connection(&self.peer, self.named, Instant::now());
    }
}

impl Ingress {
    pub(super) fn new(limits: Limits) -> Arc<Self> {
        let now = Instant::now();
        Arc::new(Self {
            state: Mutex::new(State {
                limits,
                flows: HashMap::new(),
                schedule: Schedule::default(),
                debts: HashMap::new(),
                served: [0; 2],
                virtual_time: [0; 2],
                bytes: Allowance::new(
                    u128::from(limits.node_bytes_per_second),
                    u128::from(limits.node_burst_bytes),
                    now,
                ),
                closed: false,
            }),
            queued: Notify::new(),
        })
    }

    /// Counts a connection with `peer` in its flow; `named` when the
    /// application had named the endpoint when the connection opened.
    pub(super) fn open(self: &Arc<Self>, peer: &PeerId, named: bool) -> Opened {
        self.state
            .lock()
            .expect("lock")
            .open(peer, named, Instant::now());
        Opened {
            ingress: Arc::clone(self),
            peer: peer.clone(),
            named,
        }
    }

    /// Queues `datagram`, from a connection [`Self::open`] counted, once
    /// its flow has room: one datagram per open connection.
    pub(super) async fn push(&self, queued: Queued) -> Result<(), Closed> {
        loop {
            let space = {
                let mut state = self.state.lock().expect("lock");
                if state.closed {
                    return Err(Closed);
                }
                match state.full(&queued.datagram.from) {
                    Some(space) => space,
                    None => {
                        state.enqueue(queued, Instant::now());
                        drop(state);
                        self.queued.notify_one();
                        return Ok(());
                    }
                }
            };
            space.notified().await;
        }
    }

    /// The next datagram in fair order, once the allowances admit it.
    /// `None` once closed.
    pub(super) async fn recv(&self) -> Option<Queued> {
        loop {
            let take = self.state.lock().expect("lock").take(Instant::now());
            match take {
                Take::Datagram(datagram) => return Some(datagram),
                Take::Closed => return None,
                Take::Empty => self.queued.notified().await,
                Take::Until(at) => {
                    tokio::select! {
                        () = self.queued.notified() => {}
                        () = tokio::time::sleep_until(at.into()) => {}
                    }
                }
            }
        }
    }

    /// Counts `work` the application did for a datagram of `peer`: it
    /// spends the endpoint's work allowance and moves its flow back in
    /// the fair order.
    pub(super) fn charge(&self, peer: &PeerId, work: Duration) {
        self.state
            .lock()
            .expect("lock")
            .charge(peer, work, Instant::now());
    }

    /// Stops taking and queueing datagrams; those waiting are dropped.
    pub(super) fn close(&self) {
        let mut state = self.state.lock().expect("lock");
        state.closed = true;
        state.schedule = Schedule::default();
        for flow in state.flows.values_mut() {
            flow.place = None;
            flow.queue.clear();
            flow.space.notify_waiters();
        }
        drop(state);
        self.queued.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_cost_matches_wide_arithmetic_at_the_stream_limit() {
        for rate in [0, 1, 3, Limits::default().node_bytes_per_second, u64::MAX] {
            for bytes in [0, 1, 512, MAX_DATAGRAM_BYTES - 1, MAX_DATAGRAM_BYTES] {
                let expected = bytes as u128 * NANOS_PER_SECOND / u128::from(rate.max(1));
                assert_eq!(byte_cost(bytes, rate), expected);
            }
        }
    }

    fn datagram(from: u8, size: usize) -> Datagram {
        Datagram {
            from: PeerId(vec![from]),
            to: PeerId(vec![0]),
            bytes: vec![from; size].into(),
        }
    }

    fn limits() -> Limits {
        Limits {
            node_bytes_per_second: 1 << 30,
            node_burst_bytes: 1 << 30,
            ..Limits::default()
        }
    }

    /// Takes what is ready now, without waiting for an allowance.
    fn ready(ingress: &Ingress, now: Instant) -> Option<Datagram> {
        match ingress.state.lock().unwrap().take(now) {
            Take::Datagram(queued) => Some(queued.datagram),
            _ => None,
        }
    }

    fn queued(datagram: Datagram) -> Queued {
        Queued {
            datagram,
            verdict: Arc::new(Mutex::new(Verdict::Absent)),
        }
    }

    fn queue(ingress: &Ingress, datagram: Datagram) {
        ingress
            .state
            .lock()
            .unwrap()
            .enqueue(queued(datagram), Instant::now());
    }

    #[test]
    #[ignore = "release benchmark of receive scheduling without QUIC"]
    fn benchmark_ingress() {
        let ingress = Ingress::new(Limits::default());
        let mut state = ingress.state.lock().unwrap();
        let mut now = Instant::now();
        let peers: Vec<_> = (1..=16).map(|i| PeerId(vec![i; 32])).collect();
        for peer in &peers {
            state.open(peer, true, now);
        }
        let mut frame = queued(Datagram {
            from: peers[0].clone(),
            to: PeerId(vec![0; 32]),
            bytes: vec![7; 512].into(),
        });
        let frames = 1_000_000;
        let start = Instant::now();
        for peer in peers.iter().cycle().take(frames) {
            frame.datagram.from.clone_from(peer);
            now += Duration::from_micros(64);
            assert!(state.full(peer).is_none());
            state.enqueue(frame, now);
            let Take::Datagram(received) = state.take(now) else {
                panic!("frame should be ready");
            };
            frame = std::hint::black_box(received);
            assert_eq!(&frame.datagram.from, peer);
            state.charge(peer, Duration::from_micros(10), now);
        }
        println!("frames={frames} elapsed_us={}", start.elapsed().as_micros());
    }

    #[test]
    fn a_queued_flow_changes_class_without_leaving_a_second_place() {
        let ingress = Ingress::new(limits());
        let peer = PeerId(vec![1]);
        let _open = ingress.open(&peer, false);
        queue(&ingress, datagram(1, 512));
        let places = || {
            let state = ingress.state.lock().unwrap();
            state.schedule.eligible.each_ref().map(BTreeSet::len)
        };
        let named = ingress.open(&peer, true);
        assert_eq!(places(), [0, 1]);
        drop(named);
        assert_eq!(places(), [1, 0]);
        assert_eq!(ready(&ingress, Instant::now()).unwrap().from, peer);
        assert!(ready(&ingress, Instant::now()).is_none());
    }

    #[test]
    fn a_small_flow_is_served_between_the_datagrams_of_a_large_one() {
        let ingress = Ingress::new(limits());
        let _large = ingress.open(&PeerId(vec![1]), false);
        let _small = ingress.open(&PeerId(vec![2]), false);
        let now = Instant::now();
        queue(&ingress, datagram(1, 1 << 20));
        queue(&ingress, datagram(1, 1 << 20));
        let mut order = vec![ready(&ingress, now).unwrap().from.0[0]];
        // Each large datagram costs ten thousand small ones: the small
        // flow is served as soon as it waits, ahead of the large one.
        for _ in 0..2 {
            queue(&ingress, datagram(2, 100));
            order.push(ready(&ingress, now).unwrap().from.0[0]);
        }
        order.push(ready(&ingress, now).unwrap().from.0[0]);
        assert_eq!(order, [1, 2, 2, 1]);
        assert!(ready(&ingress, now).is_none());
        let rate = limits().node_bytes_per_second;
        assert!(byte_cost(1 << 20, rate) > 10_000 * byte_cost(100, rate));
    }

    #[test]
    fn named_endpoints_get_half_the_service_against_many_others() {
        let ingress = Ingress::new(limits());
        let others: Vec<_> = (10..40)
            .map(|peer| ingress.open(&PeerId(vec![peer]), false))
            .collect();
        let _member = ingress.open(&PeerId(vec![1]), true);
        let now = Instant::now();
        let mut member = 0;
        for _ in 0..200 {
            for peer in 10..40u8 {
                let state = ingress.state.lock().unwrap();
                let empty = state.flows[&PeerId(vec![peer])].queue.is_empty();
                drop(state);
                if empty {
                    queue(&ingress, datagram(peer, 1000));
                }
            }
            let state = ingress.state.lock().unwrap();
            let empty = state.flows[&PeerId(vec![1])].queue.is_empty();
            drop(state);
            if empty {
                queue(&ingress, datagram(1, 1000));
            }
            if ready(&ingress, now).unwrap().from == PeerId(vec![1]) {
                member += 1;
            }
        }
        assert_eq!(member, 100);
        drop(others);
    }

    #[test]
    fn charged_work_holds_a_flow_back_until_its_allowance_refills() {
        let ingress = Ingress::new(Limits {
            work_per_second: Duration::from_millis(100),
            work_burst: Duration::from_millis(300),
            ..limits()
        });
        let _flow = ingress.open(&PeerId(vec![1]), false);
        let now = Instant::now();
        queue(&ingress, datagram(1, 10));
        assert!(ready(&ingress, now).is_some());
        ingress.charge(&PeerId(vec![1]), Duration::from_millis(500));
        queue(&ingress, datagram(1, 10));
        // 200 ms of debt and then some: refilled after just over two
        // seconds at 100 ms per second.
        let state = &mut *ingress.state.lock().unwrap();
        match state.take(now + Duration::from_millis(1)) {
            Take::Until(at) => {
                let wait = at.duration_since(now);
                assert!(
                    wait > Duration::from_secs(2) && wait < Duration::from_millis(2_100),
                    "{wait:?}"
                );
                assert!(matches!(state.take(at), Take::Datagram(_)));
            }
            _ => panic!("the flow is held back"),
        }
    }

    /// When the flow of `peer` may be served again, if it waits.
    fn held_until(ingress: &Ingress, peer: u8, now: Instant) -> Option<Duration> {
        let state = &mut *ingress.state.lock().unwrap();
        match state.take(now) {
            Take::Until(at) => Some(at.duration_since(now)),
            Take::Datagram(queued) => {
                assert_eq!(queued.datagram.from, PeerId(vec![peer]));
                None
            }
            _ => panic!("nothing waits"),
        }
    }

    #[test]
    fn a_costly_datagram_leaves_a_debt_of_at_most_one_burst() {
        let ingress = Ingress::new(Limits {
            work_per_second: Duration::from_millis(500),
            work_burst: Duration::from_secs(4),
            ..limits()
        });
        let _flow = ingress.open(&PeerId(vec![1]), false);
        let now = Instant::now();
        ingress.charge(&PeerId(vec![1]), Duration::from_secs(600));
        queue(&ingress, datagram(1, 10));
        // A debt of 4 s at 500 ms per second: 8 s, not 1,200 s.
        let wait = held_until(&ingress, 1, now).unwrap();
        assert!(
            wait > Duration::from_secs(8) && wait < Duration::from_millis(8_100),
            "{wait:?}"
        );
    }

    #[test]
    fn flows_stay_bounded_while_endpoint_keys_cycle() {
        let ingress = Ingress::new(limits());
        for key in 0..20_000u32 {
            let peer = PeerId(key.to_be_bytes().to_vec());
            let opened = ingress.open(&peer, false);
            queue(
                &ingress,
                Datagram {
                    from: peer.clone(),
                    to: PeerId(vec![0]),
                    bytes: vec![0; 10].into(),
                },
            );
            // Half close before their datagram is taken, half after.
            if key % 2 == 0 {
                drop(opened);
                assert!(ready(&ingress, Instant::now()).is_some());
            } else {
                assert!(ready(&ingress, Instant::now()).is_some());
                drop(opened);
            }
            // Every other one is charged after it closed, deep into debt.
            ingress.charge(&peer, Duration::from_secs(60));
            let state = ingress.state.lock().unwrap();
            assert!(state.flows.is_empty(), "flow of {key} kept");
            assert!(state.schedule.eligible.iter().all(BTreeSet::is_empty));
            assert!(state.schedule.waiting.is_empty());
            assert!(state.debts.len() <= MAX_DEBTS);
        }
    }

    #[test]
    fn a_debt_outlives_the_connection() {
        let ingress = Ingress::new(Limits {
            work_per_second: Duration::from_millis(100),
            work_burst: Duration::from_millis(100),
            ..limits()
        });
        let peer = PeerId(vec![1]);
        let opened = ingress.open(&peer, false);
        ingress.charge(&peer, Duration::from_millis(50));
        drop(opened);
        // An allowance not in debt is forgotten with the flow.
        assert!(ingress.state.lock().unwrap().debts.is_empty());
        let opened = ingress.open(&peer, false);
        ingress.charge(&peer, Duration::from_millis(150));
        drop(opened);
        assert!(ingress.state.lock().unwrap().debts.contains_key(&peer));
        // Reconnecting does not clear the debt.
        let _opened = ingress.open(&peer, false);
        queue(&ingress, datagram(1, 10));
        assert!(held_until(&ingress, 1, Instant::now()).is_some());
        assert!(ingress.state.lock().unwrap().debts.is_empty());
    }

    #[test]
    fn a_class_waiting_for_allowance_banks_no_service() {
        let ingress = Ingress::new(Limits {
            work_per_second: Duration::from_millis(100),
            work_burst: Duration::from_millis(100),
            // 10,000 bytes cost 10 ms of service.
            node_bytes_per_second: 1_000_000,
            node_burst_bytes: 1 << 30,
            ..Limits::default()
        });
        let named = PeerId(vec![1]);
        let other = PeerId(vec![2]);
        let _named = ingress.open(&named, true);
        let _other = ingress.open(&other, false);
        let start = Instant::now();
        ingress.charge(&named, Duration::from_millis(200));
        queue(&ingress, datagram(1, 10_000));
        // The named flow waits a second for allowance while the other
        // class is served for a second.
        let mut now = start;
        for _ in 0..100 {
            queue(&ingress, datagram(2, 10_000));
            assert_eq!(ready(&ingress, now).unwrap().from, other);
            now += Duration::from_millis(1);
        }
        // Once the named flow may be served, the classes alternate: the
        // service given meanwhile is not owed to the named class.
        let now = start + Duration::from_secs(2);
        let mut order = Vec::new();
        for _ in 0..6 {
            for (peer, byte) in [(&named, 1), (&other, 2)] {
                let state = ingress.state.lock().unwrap();
                let empty = state.flows[peer].queue.is_empty();
                drop(state);
                if empty {
                    queue(&ingress, datagram(byte, 10_000));
                }
            }
            order.push(ready(&ingress, now).unwrap().from.0[0]);
        }
        let named_served = order.iter().filter(|&&peer| peer == 1).count();
        assert!((2..=4).contains(&named_served), "{order:?}");
    }

    #[test]
    fn the_node_wide_byte_allowance_paces_every_flow() {
        let ingress = Ingress::new(Limits {
            node_bytes_per_second: 1_000,
            node_burst_bytes: 1_000,
            ..Limits::default()
        });
        let _a = ingress.open(&PeerId(vec![1]), false);
        let _b = ingress.open(&PeerId(vec![2]), true);
        let now = Instant::now();
        queue(&ingress, datagram(1, 900));
        queue(&ingress, datagram(2, 900));
        assert!(ready(&ingress, now).is_some());
        assert!(ready(&ingress, now).is_some());
        queue(&ingress, datagram(1, 900));
        // 800 bytes of debt: the next datagram waits 0.8 s.
        match ingress.state.lock().unwrap().take(now) {
            Take::Until(at) => {
                let wait = at.duration_since(now);
                assert!(
                    wait >= Duration::from_millis(800) && wait < Duration::from_millis(810),
                    "{wait:?}"
                );
            }
            _ => panic!("the datagram waits for the allowance"),
        }
    }

    #[tokio::test]
    async fn a_connection_queues_one_datagram_and_waits_for_room() {
        let ingress = Ingress::new(limits());
        let peer = PeerId(vec![1]);
        let _opened = ingress.open(&peer, false);
        let capacity = || ingress.state.lock().unwrap().flows[&peer].queue.capacity();
        assert_eq!(capacity(), 0);
        ingress.push(queued(datagram(1, 1))).await.unwrap();
        assert_eq!(capacity(), VecDeque::<Queued>::with_capacity(1).capacity());
        let second = tokio::spawn({
            let ingress = Arc::clone(&ingress);
            async move { ingress.push(queued(datagram(1, 2))).await }
        });
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(!second.is_finished());
        assert_eq!(ingress.recv().await.unwrap().datagram.bytes.len(), 1);
        second.await.unwrap().unwrap();
        assert_eq!(ingress.recv().await.unwrap().datagram.bytes.len(), 2);
        ingress.close();
        assert!(ingress.recv().await.is_none());
        assert!(ingress.push(queued(datagram(1, 3))).await.is_err());
    }

    #[tokio::test]
    async fn queued_datagrams_keep_their_own_connections_verdict() {
        let ingress = Ingress::new(limits());
        let peer = PeerId(vec![1]);
        let _first = ingress.open(&peer, false);
        let _second = ingress.open(&peer, false);
        let pending = Arc::new(Mutex::new(Verdict::Pending));
        ingress
            .push(Queued {
                datagram: datagram(1, 1),
                verdict: Arc::clone(&pending),
            })
            .await
            .unwrap();
        ingress.push(queued(datagram(1, 2))).await.unwrap();
        let key = airc_crypto::PublicKey::new(airc_crypto::SuiteId(3), vec![1, 2, 3]);
        *pending.lock().unwrap() = Verdict::Verified(key.clone());

        let first = ingress.recv().await.unwrap();
        let second = ingress.recv().await.unwrap();
        assert_eq!(first.datagram.bytes.len(), 1);
        assert!(
            matches!(&*first.verdict.lock().unwrap(), Verdict::Verified(proof) if proof == &key)
        );
        assert_eq!(second.datagram.bytes.len(), 2);
        assert!(matches!(*second.verdict.lock().unwrap(), Verdict::Absent));
    }
}
