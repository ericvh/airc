//! Profile status and channel projections through the daemon's local socket.

use std::fmt;
use std::time::Duration;

use airc_api::{
    api::{MemberStatus, ProfileState, Request, Status, StatusText},
    client,
};
use airc_runtime::driver::now_ms;
use airc_state::Paths;
use cucumber::{World, given, then, when};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use tokio::time;

use super::{Daemon, create, directory};

const EXPIRY_MS: u64 = 3000;

#[derive(World)]
#[world(init = Self::new)]
struct ProfileSocket {
    paths: Paths,
    daemon: Option<Daemon>,
    author: String,
    channels: Vec<String>,
    status: Option<StatusText>,
    _directory: tempfile::TempDir,
}

impl fmt::Debug for ProfileSocket {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProfileSocket")
            .field("directory", &self.paths.dir)
            .field("channels", &self.channels)
            .field("status", &self.status)
            .finish_non_exhaustive()
    }
}

#[derive(Deserialize)]
struct ChannelStatuses {
    statuses: Vec<MemberStatus>,
}

impl ProfileSocket {
    fn new() -> Self {
        let directory = directory("airc-profile-");
        let paths = Paths::at(directory.path().join("daemon"));
        Self {
            paths,
            daemon: None,
            author: String::new(),
            channels: Vec::new(),
            status: None,
            _directory: directory,
        }
    }

    async fn call<T: DeserializeOwned>(&self, request: Request) -> T {
        serde_json::from_value(client::call(&self.paths, &request).await.unwrap()).unwrap()
    }

    async fn assert_status(&self, expected: Option<&StatusText>) {
        let profile: ProfileState = self.call(Request::ProfileGet).await;
        assert_eq!(profile.status.as_ref(), expected, "profile status");
        assert_eq!(profile.published, self.channels.len());
        assert_eq!(profile.pending, 0);
        for channel in &self.channels {
            let snapshot: ChannelStatuses = self
                .call(Request::StatusList {
                    channel: channel.clone(),
                })
                .await;
            if let Some(expected) = expected {
                let [status] = snapshot.statuses.as_slice() else {
                    panic!("channel {channel} returned {:?}", snapshot.statuses);
                };
                assert_eq!(status.identity, self.author, "channel {channel}");
                assert_eq!(status.owner, self.author, "channel {channel}");
                assert!(status.me, "channel {channel}");
                assert_eq!(&status.status, expected, "channel {channel}");
            } else {
                assert!(
                    snapshot.statuses.is_empty(),
                    "channel {channel} returned {:?}",
                    snapshot.statuses,
                );
            }
        }
    }
}

#[given("the daemon belongs to two channels")]
async fn channels(s: &mut ProfileSocket) {
    s.daemon = Some(create(s.paths.clone()).await);
    let status: Status = s.call(Request::Status).await;
    s.author = status.identity;
    for name in ["First channel", "Second channel"] {
        let channel = s.daemon.as_ref().unwrap().create_group(name).await;
        s.channels.push(channel.channel);
    }
    assert_ne!(s.channels[0], s.channels[1]);
}

#[when(
    regex = r#"^the participant sets the profile status to "([^"]+)" (without an expiry|with an expiry)$"#
)]
async fn publish(s: &mut ProfileSocket, text: String, expiry: String) {
    let status = StatusText {
        text,
        emoji: None,
        until_ms: (expiry == "with an expiry").then(|| now_ms() + EXPIRY_MS),
    };
    let response: ProfileState = s
        .call(Request::ProfileStatus {
            status: status.clone(),
        })
        .await;
    assert_eq!(response.status.as_ref(), Some(&status));
    s.status = Some(status);
}

#[when("the participant clears the profile status")]
async fn clear(s: &mut ProfileSocket) {
    let response: ProfileState = s
        .call(Request::ProfileStatus {
            status: StatusText::default(),
        })
        .await;
    assert!(response.status.is_none());
}

#[when("the daemon's clock reaches or passes the status expiry")]
async fn expire(s: &mut ProfileSocket) {
    let expires = s.status.as_ref().unwrap().until_ms.unwrap();
    time::timeout(Duration::from_secs(10), async {
        loop {
            let remaining = expires.saturating_sub(now_ms());
            if remaining == 0 {
                break;
            }
            time::sleep(Duration::from_millis(remaining)).await;
        }
    })
    .await
    .expect("the daemon's wall clock reached the status expiry");
}

#[when("the daemon restarts")]
async fn restart(s: &mut ProfileSocket) {
    s.daemon.take().unwrap().stop().await;
    s.daemon = Some(Daemon::start(&s.paths).await);
}

#[then("the profile and both channels show that status")]
async fn visible(s: &mut ProfileSocket) {
    s.assert_status(Some(s.status.as_ref().unwrap())).await;
}

#[then("the profile and both channels show no status")]
async fn absent(s: &mut ProfileSocket) {
    s.assert_status(None).await;
}

#[tokio::test]
async fn scenarios() {
    cucumber::Features::<ProfileSocket>::new("AIRC_DAEMON_SCENARIO", FEATURES)
        .after(|state, passed| {
            Box::pin(async move {
                if passed && let Some(daemon) = state.daemon.take() {
                    daemon.stop().await;
                }
            })
        })
        .run()
        .await;
}

const FEATURES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/features/local-requests/profile-status.feature"
);
cucumber::step_usage_test!(ProfileSocket, FEATURES);
