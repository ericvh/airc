//! Local requests and datagram handling on loopback daemons (ADR 0038).

#[path = "local_requests/authority.rs"]
mod authority;
mod common;
#[path = "local_requests/lifecycle.rs"]
mod lifecycle;
#[path = "local_requests/profile.rs"]
mod profile;
#[path = "local_requests/wait.rs"]
mod wait;
#[path = "local_requests/wire.rs"]
mod wire;

use std::time::{Duration, Instant};

use airc_api::api::{Sub, Written};
use airc_state::Paths;
use common::{Daemon, directory};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;
use tokio::time;

const MESSAGES: usize = 30;

#[derive(Debug)]
struct Local {
    daemon: Option<Daemon>,
    directory: tempfile::TempDir,
}

impl Default for Local {
    fn default() -> Self {
        Self {
            daemon: None,
            directory: directory("airc-local-"),
        }
    }
}

impl Local {
    async fn start(&mut self) {
        assert!(self.daemon.is_none());
        let paths = Paths::at(self.directory.path().join("daemon"));
        self.daemon = Some(Daemon::create(&paths, false).await);
    }

    fn running(&self) -> &Daemon {
        self.daemon.as_ref().expect("start the local daemon")
    }

    async fn finish(&mut self, passed: bool) {
        if passed && let Some(daemon) = self.daemon.take() {
            daemon.stop().await;
        }
    }

    async fn two_groups(
        &mut self,
        first: String,
        second: String,
    ) -> std::collections::BTreeMap<String, String> {
        assert_ne!(first, second);
        self.start().await;
        let one = self.running().create_group(&first).await.channel;
        let two = self.running().create_group(&second).await.channel;
        assert_ne!(one, two);
        [(first, one), (second, two)].into()
    }

    async fn primary<T: DeserializeOwned>(&self, request: Value) -> T {
        serde_json::from_value(self.running().call(request).await).unwrap()
    }

    async fn admit(&self, channel: &str, role: &str) -> Sub {
        let helper: Sub = self
            .primary(json!({"op":"sub_create","channel":channel,"role":role}))
            .await;
        assert!(helper.member);
        assert_eq!(helper.channel, channel);
        helper
    }

    async fn send(
        &self,
        channel: &str,
        sub: Option<&str>,
        text: &str,
        mentions: &[String],
    ) -> Written {
        let written: Written = self
            .primary(json!({
                "op":"message_send", "channel":channel, "sub":sub, "text":text, "mentions":mentions
            }))
            .await;
        assert_eq!(written.channel, channel);
        written
    }
}

/// How long `messages` messages sent one at a time by `member` take to be
/// readable at `hub`, in all.
async fn delivery(hub: &Daemon, member: &Daemon, channel: &str, phase: &str) -> Duration {
    let mut after = 0;
    let start = Instant::now();
    for number in 0..MESSAGES {
        let text = format!("{phase} {number}");
        member.deliver(hub, channel, &text, &mut after).await;
    }
    start.elapsed()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_client_that_reads_no_answer_holds_back_no_datagram() {
    let root = directory("airc-requests-");
    let hub = Daemon::create(&Paths::at(root.path().join("hub")), false).await;
    let member = Daemon::create(&Paths::at(root.path().join("member")), false).await;
    let channel = hub.create_group("reads").await.channel;
    member.join_writer(&hub, &channel).await;
    member.wait_for_admission(&channel).await;
    let baseline = delivery(&hub, &member, &channel, "baseline").await;

    // A client sends requests whose answers fill its socket and never
    // reads them: its connection waits to write an answer from then on.
    // The daemon reads no further request while an answer waits, so the
    // requests are written from a task of their own.
    let mut unread = airc_api::local::connect(&hub.paths).await.unwrap();
    let request = format!(
        "{}\n",
        json!({ "op": "message_read", "channel": channel, "after": 0, "limit": 100 })
    );
    let writer = tokio::spawn(async move {
        for _ in 0..64 {
            if unread.write_all(request.as_bytes()).await.is_err() {
                break;
            }
        }
        unread
    });
    time::sleep(Duration::from_millis(500)).await;
    let blocked = delivery(&hub, &member, &channel, "unread").await;

    // Each datagram held back for the 20 ms of ADR 0038 would add at least
    // 600 ms over 30 messages.
    assert!(
        blocked < baseline + Duration::from_millis(300),
        "{blocked:?} against {baseline:?}"
    );
    writer.abort();
}

#[tokio::test]
async fn a_failed_dial_queues_no_sync_and_a_corrected_address_syncs() {
    use airc_api::{
        api::{DaemonActivity, DaemonEventKind, Request, op},
        text,
    };

    let root = directory("airc-dial-");
    let hub = Daemon::create(&Paths::at(root.path().join("hub")), false).await;
    let peer = Daemon::create(&Paths::at(root.path().join("peer")), false).await;
    hub.create_group("sync").await;
    let address = peer.status().await.addr;
    let mut unavailable = text::parse_peer_addr(&address).unwrap();
    unavailable.direct.clear();
    unavailable.relays.clear();
    hub.call(json!({"op":"peer_add", "addr":text::peer_addr(&unavailable)}))
        .await;
    time::timeout(Duration::from_secs(10), async {
        loop {
            let list = hub.call(json!({"op":"peer_list"})).await;
            if list["peers"][0]["failing_since_ms"].is_number() {
                break;
            }
            time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("dial failure");
    let activity: DaemonActivity = hub
        .request(Request::DaemonActivity(op::DaemonActivity {
            after: None,
            participants: None,
        }))
        .await;
    assert!(
        !activity
            .events
            .iter()
            .any(|e| matches!(&e.event, DaemonEventKind::Sending(_)))
    );
    // Freeze both daemons before correcting the address so neither can
    // initiate periodic sync. A blocking task prevents Tokio from advancing
    // the paused clock while loopback I/O is pending.
    let expected = text::peer(&unavailable.peer);
    time::pause();
    let frozen = time::Instant::now();
    let (release, hold) = std::sync::mpsc::channel::<()>();
    let watchdog = tokio::task::spawn_blocking(move || hold.recv_timeout(Duration::from_secs(10)));
    tokio::select! {
        _ = watchdog => panic!("no sync on admission before periodic maintenance"),
        () = async {
            hub.call(json!({"op":"peer_add", "addr":address})).await;
            loop {
                let activity: DaemonActivity =
                    hub.request(Request::DaemonActivity(op::DaemonActivity { after: None, participants: None })).await;
                if activity.events.iter().any(|e| {
                    matches!(&e.event, DaemonEventKind::Sending(p)
                        if p.frame == "sync" && p.peer == expected)
                }) {
                    break;
                }
                tokio::task::yield_now().await;
            }
        } => {}
    }
    assert_eq!(time::Instant::now(), frozen);
    time::resume();
    drop(release);
    assert_eq!(hub.status().await.connected, 1);
}
