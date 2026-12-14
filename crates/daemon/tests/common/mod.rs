//! Daemons run in the test process on the loopback interface, without a
//! relay.
#![allow(dead_code, reason = "each test target uses a subset")]

use std::time::Duration;

use airc_api::{
    api::{Channel, Request, Status, op},
    client,
};
use airc_daemon::{Options, run, state::Keys};
use airc_net::Relays;
use airc_state::Paths;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::{sync::oneshot, task::JoinHandle, time};

/// Longest time a daemon takes to accept requests.
const STARTUP: Duration = Duration::from_secs(60);

/// The current compact capabilities in the daemon's private journal.
pub(super) fn compact_state(paths: &Paths) -> Option<Vec<u8>> {
    airc_store::read_private(&paths.journal(), b"compact-capabilities/v1").unwrap()
}

pub(super) fn compact_has_bytes(paths: &Paths, bytes: &[u8]) -> bool {
    compact_state(paths).is_some_and(|state| state.windows(bytes.len()).any(|part| part == bytes))
}

/// A daemon task. Dropping it aborts the task.
#[derive(Debug)]
pub struct Daemon {
    pub task: JoinHandle<Result<airc_daemon::Ended, airc_daemon::Error>>,
    pub paths: Paths,
}

const DEADLINE: Duration = Duration::from_secs(60);

impl Daemon {
    /// Creates keys at `paths` and starts a daemon there.
    pub(super) async fn create(paths: &Paths, advertise_name: bool) -> Self {
        Keys::create(paths, None).unwrap();
        Self::start_with(Options {
            advertise_name,
            ..options(paths)
        })
        .await
    }

    pub(super) async fn try_call(&self, request: Value) -> Result<Value, client::Error> {
        let request: Request = serde_json::from_value(request).unwrap();
        client::call(&self.paths, &request).await
    }

    pub(super) async fn call(&self, request: Value) -> Value {
        self.try_call(request).await.unwrap()
    }

    pub(super) async fn request<T: DeserializeOwned>(&self, request: Request) -> T {
        serde_json::from_value(client::call(&self.paths, &request).await.unwrap()).unwrap()
    }

    pub(super) async fn status(&self) -> Status {
        self.request(Request::Status).await
    }

    pub(super) async fn join_writer(&self, hub: &Self, channel: &str) {
        let invitation = hub
            .call(json!({
                "op": "channel_invite",
                "channel": channel,
                "role": "writer",
                "history": "full",
                "ttl_ms": 3_600_000,
                "uses": 1,
            }))
            .await;
        self.call(
            json!({ "op": "channel_join", "channel": invitation["invite"].as_str().unwrap() }),
        )
        .await;
    }

    pub(super) async fn wait_for_admission(&self, channel: &str) {
        time::timeout(DEADLINE, async {
            while self
                .try_call(json!({ "op": "message_send", "channel": channel, "text": "admitted" }))
                .await
                .is_err()
            {
                time::sleep(Duration::from_millis(100)).await;
            }
        })
        .await
        .expect("the member was not admitted");
    }

    /// Wait for this message at the hub before sending the next probe.
    pub(super) async fn deliver(&self, hub: &Self, channel: &str, text: &str, after: &mut u64) {
        self.call(json!({ "op": "message_send", "channel": channel, "text": text }))
            .await;
        time::timeout(DEADLINE, async {
            loop {
                let page = hub
                    .call(json!({
                        "op": "message_read",
                        "channel": channel,
                        "after": after,
                        "wait_ms": 10_000,
                    }))
                    .await;
                for item in page["items"].as_array().unwrap() {
                    *after = (*after).max(item["position"].as_u64().unwrap());
                    if item["text"] == text {
                        return;
                    }
                }
            }
        })
        .await
        .unwrap_or_else(|_| panic!("message {text:?} did not arrive"));
    }

    /// Starts a daemon with [`options`] for `paths`.
    pub async fn start(paths: &Paths) -> Self {
        Self::start_with(options(paths)).await
    }

    /// Starts a daemon and waits until its socket accepts requests.
    pub async fn start_with(options: Options) -> Self {
        let paths = options.paths.clone();
        let (ready, started) = oneshot::channel();
        let task = tokio::spawn(run(options, move || {
            let _ = ready.send(());
        }));
        if !matches!(time::timeout(STARTUP, started).await, Ok(Ok(()))) {
            assert!(
                !task.is_finished(),
                "daemon failed to start: {:?}",
                task.await
            );
            task.abort();
            panic!("daemon startup timed out");
        }
        Self { task, paths }
    }

    /// Creates a group with the daemon's default channel settings.
    pub async fn create_group(&self, name: &str) -> Channel {
        let channel: Channel = self
            .request(Request::ChannelCreate(op::ChannelCreate {
                name: name.into(),
                observers: Vec::new(),
                max_hops: None,
                sub_ttl_ms: None,
                max_subs: None,
                idem: None,
            }))
            .await;
        assert!(channel.member);
        channel
    }

    /// Stops the daemon through its socket and waits for shutdown.
    pub async fn stop(mut self) {
        time::timeout(Duration::from_secs(15), async {
            client::call(&self.paths, &Request::Stop).await.unwrap();
            (&mut self.task).await.unwrap().unwrap();
        })
        .await
        .unwrap();
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// The options of a daemon of `paths` with direct paths on the loopback
/// interface only and every optional behaviour off.
pub fn options(paths: &Paths) -> Options {
    Options {
        paths: paths.clone(),
        local_registry: Some(paths.dir.join(airc_api::discovery::DIRECTORY)),
        relays: Relays::Disabled,
        direct: true,
        require_hybrid: false,
        require_peer_auth: false,
        share_known_peers: false,
        discover_lan: false,
        dns_discovery: None,
        passphrase: None,
        loopback: true,
        advertise_name: false,
        peer_retry_max_secs: 60,
        restored: false,
        program_check: None,
    }
}

/// A temporary directory named with `prefix`, under `/tmp` on Unix so that
/// socket paths stay short.
pub fn directory(prefix: &str) -> TempDir {
    let mut dir = tempfile::Builder::new();
    dir.prefix(prefix);
    #[cfg(unix)]
    {
        dir.tempdir_in("/tmp").unwrap()
    }
    #[cfg(not(unix))]
    {
        dir.tempdir().unwrap()
    }
}
