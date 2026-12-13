//! Profile status and channel projections through the daemon's local socket.

use std::time::Duration;

use airc_api::api::{MemberStatus, ProfileState, Request, StatusText, op};
use airc_runtime::driver::now_ms;
use cucumber::{World, given, then, when};
use serde::Deserialize;
use tokio::time;

use super::{Daemon, Local};

const EXPIRY_MS: u64 = 3000;

#[derive(Debug, Default, World)]
struct ProfileSocket {
    author: String,
    channels: Vec<String>,
    status: Option<StatusText>,
    local: Local,
}

#[derive(Deserialize)]
struct ChannelStatuses {
    statuses: Vec<MemberStatus>,
}

impl ProfileSocket {
    async fn assert_status(&self, expected: Option<&StatusText>) {
        let profile: ProfileState = self.local.running().request(Request::ProfileGet).await;
        assert_eq!(profile.status.as_ref(), expected, "profile status");
        assert_eq!(profile.published, self.channels.len());
        assert_eq!(profile.pending, 0);
        for channel in &self.channels {
            let snapshot: ChannelStatuses = self
                .local
                .running()
                .request(Request::StatusList(op::StatusList {
                    channel: channel.clone(),
                }))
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

#[given(regex = r"^the primary identity belongs to the groups (\w+) and (\w+)$")]
async fn channels(s: &mut ProfileSocket, first: String, second: String) {
    s.channels = s
        .local
        .two_groups(first, second)
        .await
        .into_values()
        .collect();
    s.author = s.local.running().status().await.identity;
}

#[when(
    regex = r#"^the participant sets the profile status to "([^"]*)" (without an expiry|with an expiry)$"#
)]
async fn publish(s: &mut ProfileSocket, text: String, expiry: String) {
    let status = StatusText {
        text,
        emoji: None,
        until_ms: (expiry == "with an expiry").then(|| now_ms() + EXPIRY_MS),
    };
    let clear = status == StatusText::default();
    let response: ProfileState = s
        .local
        .running()
        .request(Request::ProfileStatus(op::ProfileStatus {
            status: status.clone(),
        }))
        .await;
    s.status = (!clear).then_some(status);
    assert_eq!(response.status, s.status);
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
    let daemon = s.local.daemon.take().unwrap();
    let paths = daemon.paths.clone();
    daemon.stop().await;
    s.local.daemon = Some(Daemon::start(&paths).await);
}

#[then(regex = r"^the profile and both channels show (that|no) status$")]
async fn visible(s: &mut ProfileSocket, expected: String) {
    let status = (expected == "that").then(|| s.status.as_ref().unwrap());
    s.assert_status(status).await;
}

#[tokio::test]
async fn scenarios() {
    cucumber::Features::<ProfileSocket>::new("AIRC_DAEMON_SCENARIO", FEATURES)
        .after(|state, passed| {
            Box::pin(async move {
                state.local.finish(passed).await;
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
