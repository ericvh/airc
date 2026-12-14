//! Send admission observed at the transport boundary.

use std::collections::BTreeMap;
use std::future::Future;
use std::time::Duration;

use airc_net::{Datagram, PeerId};
use airc_runtime::driver::{Outbox, SEND_TIMEOUT};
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
    fn send(&mut self, datagram: Datagram) -> impl Future<Output = ()> + use<> {
        let [id] = datagram.bytes.as_ref() else {
            panic!("expected a one-byte datagram");
        };
        assert_eq!(datagram.to, PeerId(vec![*id]));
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
    outbox: Option<Outbox>,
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

fn datagram(id: u8) -> Datagram {
    Datagram {
        from: PeerId(Vec::new()),
        to: PeerId(vec![id]),
        bytes: vec![id].into(),
    }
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
    s.outbox = Some(Outbox::new(limit));
}

#[when(regex = r"^the driver queues (datagram [0-9]+|datagrams [0-9]+(?:, [0-9]+)* and [0-9]+)$")]
fn queue(s: &mut Sending, list: String) {
    s.outbox
        .as_mut()
        .unwrap()
        .send(ids(&list).map(datagram), |packet| s.transport.send(packet));
}

#[when(
    regex = r"^the transport finishes sending (datagram [0-9]+|datagrams [0-9]+(?:, [0-9]+)* and [0-9]+)$"
)]
async fn complete(s: &mut Sending, datagrams: String) {
    let mut completed = Vec::new();
    for id in ids(&datagrams) {
        let send = s.transport.sends.remove(&id).unwrap();
        send.release
            .send(())
            .unwrap_or_else(|()| panic!("the send of datagram {id} is active"));
        completed.push((id, send.completed));
    }
    let outbox = s.outbox.as_mut().unwrap();
    for (id, acknowledgement) in completed {
        time::timeout(FIXTURE_WAIT, acknowledgement)
            .await
            .expect("the transport confirms completion")
            .unwrap_or_else(|_| panic!("the send of datagram {id} completed"));
        time::timeout(FIXTURE_WAIT, outbox.finished())
            .await
            .expect("the driver observes the completed send");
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

#[when(expr = "the clock reaches just before the deadline for datagram {int}")]
async fn before_deadline(s: &mut Sending, id: u8) {
    let start = s
        .transport
        .sends
        .get_mut(&id)
        .unwrap()
        .observe_start()
        .await
        .expect("the deadline starts at the first transport poll");
    let deadline = start + SEND_TIMEOUT;
    time::sleep_until(deadline - CLOCK_TICK).await;
    s.deadline = Some(deadline);
}

#[when("the clock reaches the send deadline")]
async fn at_deadline(s: &mut Sending) {
    time::sleep_until(s.deadline.unwrap()).await;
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
    time::timeout_at(deadline, s.outbox.as_mut().unwrap().finished())
        .await
        .expect("the stalled send finished at its deadline");
    assert!(s.transport.sends.remove(&id).unwrap().release.is_closed());
}

cucumber::step_usage_test!(Sending, FEATURES);

#[tokio::test(start_paused = true)]
async fn scenarios() {
    cucumber::Features::<Sending>::new("AIRC_RUNTIME_SCENARIO", FEATURES)
        .run()
        .await;
}
