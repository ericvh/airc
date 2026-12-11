//! Daemons run in the test process on the loopback interface, without a
//! relay.
#![allow(dead_code, reason = "each test target uses a subset")]

use std::time::Duration;

use airc_api::{
    api::{Channel, Request},
    client,
};
use airc_daemon::{Options, run};
use airc_net::Relays;
use airc_state::Paths;
use tempfile::TempDir;
use tokio::{sync::oneshot, task::JoinHandle, time};

/// Longest time a daemon takes to accept requests.
const STARTUP: Duration = Duration::from_secs(60);

/// A daemon task. Dropping it aborts the task.
pub struct Daemon {
    pub task: JoinHandle<Result<airc_daemon::Ended, airc_daemon::Error>>,
    pub paths: Paths,
}

impl Daemon {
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
        let response = client::call(
            &self.paths,
            &Request::ChannelCreate {
                name: name.into(),
                observers: Vec::new(),
                max_hops: None,
                sub_ttl_ms: None,
                max_subs: None,
                idem: None,
            },
        )
        .await
        .unwrap();
        let channel: Channel = serde_json::from_value(response).unwrap();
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
