//! Local requests and datagram handling on loopback daemons (ADR 0038).

#[path = "local_requests/authority.rs"]
mod authority;
mod common;
#[path = "local_requests/profile.rs"]
mod profile;
#[path = "local_requests/wait.rs"]
mod wait;
#[path = "local_requests/wire.rs"]
mod wire;

use std::time::{Duration, Instant};

use airc_api::{api::Request, client};
use airc_daemon::state::Keys;
use airc_state::Paths;
use common::{Daemon, directory};
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;
use tokio::time;

const DEADLINE: Duration = Duration::from_secs(60);
const MESSAGES: usize = 30;

async fn call(daemon: &Daemon, request: Value) -> Result<Value, client::Error> {
    let request: Request = serde_json::from_value(request).unwrap();
    client::call(&daemon.paths, &request).await
}

async fn create(paths: Paths) -> Daemon {
    Keys::create(&paths, None).unwrap();
    Daemon::start(&paths).await
}

/// How long `messages` messages sent one at a time by `member` take to be
/// readable at `hub`, in all.
async fn delivery(hub: &Daemon, member: &Daemon, channel: &str, phase: &str) -> Duration {
    let mut after = 0;
    let start = Instant::now();
    for number in 0..MESSAGES {
        let text = format!("{phase} {number}");
        call(
            member,
            json!({ "op": "message_send", "channel": channel, "text": text }),
        )
        .await
        .unwrap();
        time::timeout(DEADLINE, async {
            loop {
                let page = call(
                    hub,
                    json!({ "op": "message_read", "channel": channel, "after": after, "wait_ms": 10_000 }),
                )
                .await
                .unwrap();
                for item in page["items"].as_array().unwrap() {
                    after = after.max(item["position"].as_u64().unwrap());
                    if item["text"] == text.as_str() {
                        return;
                    }
                }
            }
        })
        .await
        .unwrap_or_else(|_| panic!("{phase}: message {number} did not arrive"));
    }
    start.elapsed()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_client_that_reads_no_answer_holds_back_no_datagram() {
    let root = directory("airc-requests-");
    let hub = create(Paths::at(root.path().join("hub"))).await;
    let member = create(Paths::at(root.path().join("member"))).await;
    let channel = call(&hub, json!({ "op": "channel_create", "name": "reads" }))
        .await
        .unwrap()["channel"]
        .as_str()
        .unwrap()
        .to_owned();
    let invitation = call(
        &hub,
        json!({
            "op": "channel_invite",
            "channel": channel,
            "role": "writer",
            "history": "full",
            "ttl_ms": 3_600_000,
            "uses": 1,
        }),
    )
    .await
    .unwrap();
    call(
        &member,
        json!({ "op": "channel_join", "channel": invitation["invite"] }),
    )
    .await
    .unwrap();
    time::timeout(DEADLINE, async {
        while call(
            &member,
            json!({ "op": "message_send", "channel": channel, "text": "admitted" }),
        )
        .await
        .is_err()
        {
            time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("the member was not admitted");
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
