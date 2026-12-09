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

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::sync::Notify;

use crate::{Datagram, Limits, PeerId};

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

    fn take(&mut self, units: u128) {
        let units = i128::try_from(units).unwrap_or(i128::MAX);
        self.units = self.units.saturating_sub(units);
    }
}

fn duration(nanos: u128) -> Duration {
    Duration::from_nanos(u64::try_from(nanos).unwrap_or(u64::MAX))
}

struct Flow {
    queue: VecDeque<Datagram>,
    /// Connections with the endpoint whose reads feed this flow.
    connections: usize,
    /// How many of them are with an endpoint the application named.
    named: usize,
    /// Start tag: the cost served to the flow, as the virtual time of its
    /// class when it last began to wait.
    tag: u128,
    /// Work allowance, in nanoseconds of reported work.
    work: Allowance,
    /// Woken when a datagram of the flow is taken.
    space: Arc<Notify>,
}

impl Flow {
    fn class(&self) -> usize {
        usize::from(self.named > 0)
    }
}

struct State {
    limits: Limits,
    flows: HashMap<PeerId, Flow>,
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
    Datagram(Datagram),
    /// Nothing waits.
    Empty,
    /// Datagrams wait for an allowance until then.
    Until(Instant),
    Closed,
}

impl State {
    /// The cost of `bytes`: nanoseconds at the node-wide byte rate.
    fn byte_cost(&self, bytes: usize) -> u128 {
        let rate = u128::from(self.limits.node_bytes_per_second.max(1));
        (bytes as u128) * NANOS_PER_SECOND / rate
    }

    fn take(&mut self, now: Instant) -> Take {
        if self.closed {
            return Take::Closed;
        }
        // The eligible flow with the lowest tag in each class, and the
        // earliest time a waiting flow regains work allowance.
        let mut best: [Option<(&PeerId, u128)>; 2] = [None, None];
        let mut backlog = [false; 2];
        let mut until: Option<Instant> = None;
        for (peer, flow) in &mut self.flows {
            if flow.queue.is_empty() {
                continue;
            }
            let class = flow.class();
            backlog[class] = true;
            flow.work.refill(now);
            if let Some(at) = flow.work.above(0, now) {
                until = Some(until.map_or(at, |until| until.min(at)));
                continue;
            }
            if best[class].is_none_or(|(_, tag)| flow.tag < tag) {
                best[class] = Some((peer, flow.tag));
            }
        }
        let class = match best {
            [Some(_), Some(_)] => usize::from(self.served[1] < self.served[0]),
            [Some(_), None] => 0,
            [None, Some(_)] => 1,
            [None, None] => return until.map_or(Take::Empty, Take::Until),
        };
        self.bytes.refill(now);
        if let Some(at) = self.bytes.above(-1, now) {
            return Take::Until(at);
        }
        let peer = best[class].expect("chosen class has a flow").0.clone();
        let size = self.flows[&peer].queue.front().map_or(0, |d| d.bytes.len());
        let cost = self.byte_cost(size);
        let flow = self.flows.get_mut(&peer).expect("flow found");
        let datagram = flow.queue.pop_front().expect("flow has a datagram");
        self.virtual_time[class] = flow.tag;
        flow.tag = flow.tag.saturating_add(cost);
        flow.space.notify_one();
        self.bytes.take(size as u128);
        self.served[class] = self.served[class].saturating_add(cost);
        // A class without datagrams banks no service for later.
        let other = 1 - class;
        if !backlog[other] {
            self.served[other] = self.served[other].max(self.served[class]);
            self.virtual_time[other] = self.virtual_time[other].max(self.virtual_time[class]);
        }
        Take::Datagram(datagram)
    }

    /// Forgets a flow that has no connection, no datagram, and its whole
    /// work allowance: it holds nothing a new flow would not.
    fn prune(&mut self, peer: &PeerId, now: Instant) {
        if let Some(flow) = self.flows.get_mut(peer) {
            flow.work.refill(now);
            if flow.connections == 0 && flow.queue.is_empty() && flow.work.units >= flow.work.burst
            {
                self.flows.remove(peer);
            }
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
        if let Some(flow) = state.flows.get_mut(&self.peer) {
            flow.connections = flow.connections.saturating_sub(1);
            if self.named {
                flow.named = flow.named.saturating_sub(1);
            }
        }
        state.prune(&self.peer, Instant::now());
    }
}

impl Ingress {
    pub(super) fn new(limits: Limits) -> Arc<Self> {
        let now = Instant::now();
        Arc::new(Self {
            state: Mutex::new(State {
                limits,
                flows: HashMap::new(),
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
    /// application named the endpoint.
    pub(super) fn open(self: &Arc<Self>, peer: &PeerId, named: bool) -> Opened {
        let mut state = self.state.lock().expect("lock");
        let limits = state.limits;
        let flow = state.flows.entry(peer.clone()).or_insert_with(|| Flow {
            queue: VecDeque::new(),
            connections: 0,
            named: 0,
            tag: 0,
            work: Allowance::new(
                limits.work_per_second.as_nanos(),
                limits.work_burst.as_nanos(),
                Instant::now(),
            ),
            space: Arc::new(Notify::new()),
        });
        flow.connections += 1;
        flow.named += usize::from(named);
        Opened {
            ingress: Arc::clone(self),
            peer: peer.clone(),
            named,
        }
    }

    /// Queues `datagram`, from a connection [`Self::open`] counted, once
    /// its flow has room: one datagram per open connection.
    pub(super) async fn push(&self, datagram: Datagram) -> Result<(), Closed> {
        loop {
            let space = {
                let mut guard = self.state.lock().expect("lock");
                let state = &mut *guard;
                if state.closed {
                    return Err(Closed);
                }
                let flow = state
                    .flows
                    .get_mut(&datagram.from)
                    .expect("an open connection keeps its flow");
                if flow.queue.len() < flow.connections.max(1) {
                    if flow.queue.is_empty() {
                        // A flow that begins to wait starts at its class's
                        // virtual time: idle time is not saved up.
                        flow.tag = flow.tag.max(state.virtual_time[flow.class()]);
                    }
                    flow.queue.push_back(datagram);
                    drop(guard);
                    self.queued.notify_one();
                    return Ok(());
                }
                Arc::clone(&flow.space)
            };
            space.notified().await;
        }
    }

    /// The next datagram in fair order, once the allowances admit it.
    /// `None` once closed.
    pub(super) async fn recv(&self) -> Option<Datagram> {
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
        let mut guard = self.state.lock().expect("lock");
        let state = &mut *guard;
        let nanos = work.as_nanos();
        if let Some(flow) = state.flows.get_mut(peer) {
            flow.work.refill(Instant::now());
            flow.work.take(nanos);
            flow.tag = flow.tag.saturating_add(nanos);
            let class = flow.class();
            state.served[class] = state.served[class].saturating_add(nanos);
        }
    }

    /// Stops taking and queueing datagrams; those waiting are dropped.
    pub(super) fn close(&self) {
        let mut state = self.state.lock().expect("lock");
        state.closed = true;
        for flow in state.flows.values_mut() {
            flow.queue.clear();
            flow.space.notify_waiters();
        }
        drop(state);
        self.queued.notify_one();
    }

    /// The byte cost of a datagram of `bytes`, for tests.
    #[cfg(test)]
    fn cost(&self, bytes: usize) -> u128 {
        self.state.lock().expect("lock").byte_cost(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn datagram(from: u8, size: usize) -> Datagram {
        Datagram {
            from: PeerId(vec![from]),
            to: PeerId(vec![0]),
            bytes: vec![from; size],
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
            Take::Datagram(datagram) => Some(datagram),
            _ => None,
        }
    }

    fn queue(ingress: &Ingress, datagram: Datagram) {
        let mut state = ingress.state.lock().unwrap();
        let virtual_time = state.virtual_time;
        let flow = state.flows.get_mut(&datagram.from).unwrap();
        if flow.queue.is_empty() {
            flow.tag = flow.tag.max(virtual_time[flow.class()]);
        }
        flow.queue.push_back(datagram);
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
        assert!(ingress.cost(1 << 20) > 10_000 * ingress.cost(100));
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
            work_burst: Duration::from_millis(100),
            ..limits()
        });
        let _flow = ingress.open(&PeerId(vec![1]), false);
        let now = Instant::now();
        queue(&ingress, datagram(1, 10));
        assert!(ready(&ingress, now).is_some());
        ingress.charge(&PeerId(vec![1]), Duration::from_millis(300));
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
        let _opened = ingress.open(&PeerId(vec![1]), false);
        ingress.push(datagram(1, 1)).await.unwrap();
        let second = tokio::spawn({
            let ingress = Arc::clone(&ingress);
            async move { ingress.push(datagram(1, 2)).await }
        });
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(!second.is_finished());
        assert_eq!(ingress.recv().await.unwrap().bytes.len(), 1);
        second.await.unwrap().unwrap();
        assert_eq!(ingress.recv().await.unwrap().bytes.len(), 2);
        ingress.close();
        assert!(ingress.recv().await.is_none());
        assert!(ingress.push(datagram(1, 3)).await.is_err());
    }
}
