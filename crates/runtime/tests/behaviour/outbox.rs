//! Send admission of the daemon's and the mailbox's `PeerOutbox`, observed
//! at the transport boundary.

use std::collections::BTreeMap;
use std::future::Future;
use std::time::Duration;

use airc_net::{Datagram, PeerId};
use airc_node::{OutboundDatagram, SendClass};
use airc_runtime::driver::{BYTES_PER_PEER, PeerOutbox, SEND_TIMEOUT};
use cucumber::arguments::names;
use cucumber::{World, given, then, when};
use tokio::sync::oneshot;
use tokio::time::{self, Instant};

const FEATURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/features/outbox");
const CLOCK_TICK: Duration = Duration::from_millis(1);
const FIXTURE_WAIT: Duration = Duration::from_secs(1);

#[derive(Debug)]
struct Send {
    release: oneshot::Sender<()>,
    started: Option<oneshot::Receiver<Instant>>,
    completed: oneshot::Receiver<()>,
}

impl Send {
    async fn observe_start(&mut self) -> Option<Instant> {
        let started = self.started.take()?;
        Some(
            time::timeout(FIXTURE_WAIT, started)
                .await
                .expect("the transport future is polled")
                .expect("the send starts before it is cancelled"),
        )
    }
}

#[derive(Debug, Default)]
struct Transport {
    admitted: Vec<u8>,
    sends: BTreeMap<u8, Send>,
}

impl Transport {
    fn send(&mut self, outbound: OutboundDatagram) -> impl Future<Output = ()> + use<> {
        let id = &outbound.datagram.bytes[0];
        let (release, resume) = oneshot::channel();
        let (confirm_start, started) = oneshot::channel();
        let (confirm_completion, completed) = oneshot::channel();
        assert!(
            self.sends
                .insert(
                    *id,
                    Send {
                        release,
                        started: Some(started),
                        completed,
                    }
                )
                .is_none(),
            "datagram {id} was already admitted"
        );
        // Ordering here is the driver's admission order, independent of how
        // the executor schedules already-admitted transport futures.
        self.admitted.push(*id);
        async move {
            let _ = confirm_start.send(Instant::now());
            if resume.await.is_ok() {
                let _ = confirm_completion.send(());
            }
        }
    }
}

#[derive(Default, World)]
struct Sending {
    outbox: Option<PeerOutbox>,
    transport: Transport,
    deadline: Option<Instant>,
}

impl std::fmt::Debug for Sending {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output
            .debug_struct("Sending")
            .field("transport", &self.transport)
            .field("deadline", &self.deadline)
            .finish_non_exhaustive()
    }
}

/// Datagram `id` of `bytes` bytes, the first of which is `id`, to its own
/// peer or to the one peer that every datagram of a scenario shares.
fn datagram(id: u8, peer: Option<u8>, bytes: usize) -> OutboundDatagram {
    let mut data = vec![0; bytes.max(1)];
    data[0] = id;
    let datagram = Datagram {
        from: PeerId(Vec::new()),
        to: PeerId(vec![peer.unwrap_or(id)]),
        bytes: data.into(),
    };
    OutboundDatagram::for_test(datagram, SendClass::Live)
}

fn ids(datagrams: &str) -> impl Iterator<Item = u8> + '_ {
    let (_, list) = datagrams.split_once(' ').unwrap();
    names(list).into_iter().map(|id| {
        id.parse()
            .unwrap_or_else(|_| panic!("invalid datagram number {id}"))
    })
}

#[given(expr = "the driver has a send limit of {int}")]
fn send_limit(s: &mut Sending, limit: usize) {
    s.outbox = Some(PeerOutbox::new(limit, BYTES_PER_PEER));
}

/// Datagrams go to a peer of their own and hold one byte, unless the step
/// names one peer for all of them, or the bytes a peer may have in flight.
#[when(
    regex = r"^the driver queues (datagram [0-9]+|datagrams [0-9]+(?:, [0-9]+)* and [0-9]+)( to one peer)?(, each of the bytes in flight per peer)?$"
)]
fn queue(s: &mut Sending, list: String, one_peer: String, full: String) {
    let peer = (!one_peer.is_empty()).then_some(0);
    let bytes = if full.is_empty() { 1 } else { BYTES_PER_PEER };
    let datagrams = ids(&list).map(|id| datagram(id, peer, bytes)).collect();
    s.outbox
        .as_mut()
        .unwrap()
        .send(datagrams, |packet| s.transport.send(packet));
}

#[when(
    regex = r"^the transport finishes sending (datagram [0-9]+|datagrams [0-9]+(?:, [0-9]+)* and [0-9]+)$"
)]
async fn complete(s: &mut Sending, datagrams: String) {
    // One at a time: the outbox wakes the driver once per ended send.
    let completions = s.outbox.as_ref().unwrap().completions();
    for id in ids(&datagrams) {
        let send = s.transport.sends.remove(&id).unwrap();
        send.release
            .send(())
            .unwrap_or_else(|()| panic!("the send of datagram {id} is active"));
        time::timeout(FIXTURE_WAIT, send.completed)
            .await
            .expect("the transport confirms completion")
            .unwrap_or_else(|_| panic!("the send of datagram {id} completed"));
        time::timeout(FIXTURE_WAIT, completions.notified())
            .await
            .expect("the outbox wakes the driver when a send ends");
    }
}

#[when("the driver checks the queue for sends it can start")]
fn fill(s: &mut Sending) {
    s.outbox
        .as_mut()
        .unwrap()
        .pump(|packet| s.transport.send(packet));
}

#[when("the driver clears the waiting datagrams")]
fn clear(s: &mut Sending) {
    s.outbox.as_mut().unwrap().clear();
}

#[then(
    regex = r"^the driver has admitted (datagram [0-9]+|datagrams [0-9]+(?:, [0-9]+)* and [0-9]+ in order)$"
)]
fn admitted(s: &mut Sending, datagrams: String) {
    let ids = ids(datagrams.trim_end_matches(" in order")).collect::<Vec<_>>();
    assert_eq!(s.transport.admitted, ids, "datagram admission order");
}

#[then(regex = r"^(datagrams are|no datagrams are) waiting$")]
fn waiting(s: &mut Sending, phrase: String) {
    assert_eq!(
        s.outbox.as_ref().unwrap().is_waiting(),
        phrase == "datagrams are"
    );
}

/// Moves the paused clock relative to the send deadline of datagram `id`,
/// which starts when the transport first polls its send.
#[when(
    regex = r"^the clock reaches (just before |halfway to )?the send deadline for datagram ([0-9]+)$"
)]
async fn clock(s: &mut Sending, point: String, id: u8) {
    let deadline = match s.deadline {
        Some(deadline) => deadline,
        None => {
            let start = s
                .transport
                .sends
                .get_mut(&id)
                .unwrap()
                .observe_start()
                .await
                .expect("the deadline starts at the first transport poll");
            start + SEND_TIMEOUT
        }
    };
    s.deadline = Some(deadline);
    let at = match point.as_str() {
        "just before " => deadline - CLOCK_TICK,
        "halfway to " => deadline - SEND_TIMEOUT / 2,
        _ => deadline,
    };
    time::sleep_until(at).await;
}

#[then(regex = r"^(no|one|[0-9]+) datagrams? (?:has|have) been dropped$")]
fn dropped(s: &mut Sending, count: String) {
    let expected = match count.as_str() {
        "no" => 0,
        "one" => 1,
        number => number.parse().unwrap(),
    };
    assert_eq!(s.outbox.as_ref().unwrap().dropped(), expected);
}

#[then(expr = "the send of datagram {int} is still in progress")]
async fn in_progress(s: &mut Sending, id: u8) {
    let send = s.transport.sends.get_mut(&id).unwrap();
    send.observe_start().await;
    assert!(
        !send.release.is_closed(),
        "datagram {id} is still in progress"
    );
}

#[then(expr = "the send of datagram {int} is cancelled")]
async fn cancelled(s: &mut Sending, id: u8) {
    // Allow one timer tick for executor scheduling, without letting the
    // paused clock advance to a later send timeout.
    let deadline = s.deadline.take().unwrap() + CLOCK_TICK;
    let completions = s.outbox.as_ref().unwrap().completions();
    time::timeout_at(deadline, completions.notified())
        .await
        .expect("the stalled send ended at its deadline");
    assert!(s.transport.sends.remove(&id).unwrap().release.is_closed());
}

cucumber::step_usage_test!(Sending, FEATURES);

#[tokio::test(start_paused = true)]
async fn scenarios() {
    cucumber::Features::<Sending>::new("AIRC_RUNTIME_SCENARIO", FEATURES)
        .run()
        .await;
}
