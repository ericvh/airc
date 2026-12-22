//! One daemon embedded in this process and the calls made to it.

use std::path::Path;
use std::sync::OnceLock;
use std::time::Duration;

use airc_api::api::{Error, Request, Response};
use airc_api::{client, local};
use airc_crypto::suites::{Classic, Hybrid, PostQuantum};
use airc_daemon::Options;
use airc_keys::Keys;
use airc_net::Relays;
use airc_state::Paths;
use airc_state::settings::{Daemon, SettingsFile};
use secrecy::SecretString;
use tokio::runtime::Runtime;
use tokio::sync::{Mutex, oneshot};
use tokio::task::JoinHandle;

/// How long a stopping daemon may take to close its peer connections. iOS
/// suspends the application a few seconds after it leaves the screen.
const STOP_WAIT: Duration = Duration::from_secs(4);

/// The runtime every daemon and call of this process runs on.
pub fn runtime() -> &'static Runtime {
    static RUNTIME: OnceLock<Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .thread_name("airc")
            .build()
            .expect("the runtime starts")
    })
}

/// Whether `dir` holds an identity.
pub fn has_identity(dir: &Path) -> bool {
    Paths::at(dir).keys().exists()
}

/// Creates an identity in `dir`, its secret keys sealed under `passphrase`.
/// `suite` is `classic`, `post_quantum`, or `hybrid`.
pub fn create_identity(dir: &Path, suite: &str, passphrase: &SecretString) -> Result<(), Error> {
    let suite = match suite {
        "classic" => Classic::ID,
        "post_quantum" => PostQuantum::ID,
        "hybrid" => Hybrid::ID,
        _ => return Err(Error::argument("suite")),
    };
    Keys::create_with_suite(&Paths::at(dir), suite, Some(passphrase))
        .map(drop)
        .map_err(|error| Error::new(error.code(), error.to_string()))
}

/// A daemon running in this process.
pub struct Node {
    connector: local::Connector,
    daemon: Mutex<Option<JoinHandle<()>>>,
}

impl Node {
    /// Starts the daemon of `dir` and returns once it answers requests.
    /// `loopback` keeps it off the network, for tests and previews.
    pub async fn start(
        dir: &Path,
        passphrase: SecretString,
        loopback: bool,
    ) -> Result<Self, Error> {
        let paths = Paths::at(dir);
        if !paths.keys().exists() {
            return Err(Error::new("not_initialized", "there is no identity yet"));
        }
        let settings = Daemon::open(&paths).map_err(Error::from)?;
        let options = Options {
            local_registry: Some(dir.join("registry")),
            relays: if loopback {
                Relays::Disabled
            } else {
                settings.relays
            },
            direct: loopback || settings.direct,
            require_hybrid: false,
            require_peer_auth: false,
            share_known_peers: settings.share_known_peers,
            discover_lan: !loopback && settings.discover_lan,
            dns_discovery: settings.dns_discovery.filter(|_| !loopback),
            passphrase: Some(passphrase),
            loopback,
            advertise_name: settings.advertise_name,
            peer_retry_max_secs: settings.peer_retry_max_secs,
            restored: false,
            program_check: None,
            paths,
        };
        let (listener, connector) = local::embedded(&options.paths).map_err(|error| {
            if error.kind() == std::io::ErrorKind::AddrInUse {
                Error::retryable("daemon_already_running", "AiRC is still closing")
            } else {
                Error::internal(error)
            }
        })?;
        let (ready, started) = oneshot::channel();
        let (failed, failure) = oneshot::channel();
        let daemon = runtime().spawn(async move {
            let ended = airc_daemon::run_embedded(options, listener, || {
                let _ = ready.send(());
            });
            if let Err(error) = ended.await {
                let _ = failed.send(error.api());
            }
        });
        if started.await.is_err() {
            return Err(failure
                .await
                .unwrap_or_else(|_| Error::new("daemon_failed", "AiRC could not start")));
        }
        Ok(Self {
            connector,
            daemon: Mutex::new(Some(daemon)),
        })
    }

    /// Answers one request of the local API, given and returned as JSON.
    pub async fn call(&self, request: &str) -> Response {
        self.answer(request).await.into()
    }

    async fn answer(&self, request: &str) -> Result<serde_json::Value, Error> {
        let request: Request = serde_json::from_str(request)
            .map_err(|error| Error::new("invalid_request", error.to_string()))?;
        self.request(&request).await
    }

    async fn request(&self, request: &Request) -> Result<serde_json::Value, Error> {
        let stopped = || Error::retryable("not_running", "AiRC is not running");
        let stream = self.connector.connect().await.map_err(|_| stopped())?;
        client::call_on(stream, request)
            .await
            .map_err(|error| match error {
                client::Error::Api(error) => error,
                client::Error::Io(_) => stopped(),
                error => Error::internal(error),
            })
    }

    /// Stops the daemon after it recorded its state and closed its
    /// connections. A repeated stop returns at once.
    pub async fn stop(&self) {
        let Some(mut daemon) = self.daemon.lock().await.take() else {
            return;
        };
        let _ = self.request(&Request::Stop).await;
        if tokio::time::timeout(STOP_WAIT, &mut daemon).await.is_err() {
            daemon.abort();
            let _ = daemon.await;
        }
    }
}
