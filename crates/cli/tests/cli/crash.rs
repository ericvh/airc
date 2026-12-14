//! Stop the loopback daemon at a journal boundary without running destructors.

use std::process::Command;

use airc_daemon::{Options, run_with_browser};
use airc_net::Relays;
use airc_state::Paths;
use tracing_subscriber::layer::{Context, Layer, SubscriberExt as _};
use tracing_subscriber::registry::Registry;

use crate::common::Party;

const STOP_AT: &str = "AIRC_TEST_CRASH_AT";
const STATE_DIR: &str = "AIRC_TEST_CRASH_STATE_DIR";
const RELAY: &str = "AIRC_TEST_CRASH_RELAY";
const WEB_PORT: &str = "AIRC_TEST_CRASH_WEB_PORT";
const WEB_ORIGIN: &str = "AIRC_TEST_CRASH_WEB_ORIGIN";
pub(super) const STOPPED: i32 = 86;

pub(super) fn start(party: &mut Party, event: &str, relay: Option<&str>) {
    party.start_daemon_command(command(party, event, relay));
}

pub(super) fn start_browser(party: &mut Party, event: &str, port: u16, origin: &str) {
    let mut child = command(party, event, None);
    child
        .env(WEB_PORT, port.to_string())
        .env(WEB_ORIGIN, origin);
    party.start_daemon_command(child);
}

fn command(party: &Party, event: &str, relay: Option<&str>) -> Command {
    let mut child = Command::new(std::env::current_exe().unwrap());
    child
        .args([
            "--ignored",
            "--nocapture",
            "--exact",
            "cases::crash::daemon_stops_at_the_requested_journal_boundary",
        ])
        .env(STATE_DIR, &party.dir)
        .env(STOP_AT, event);
    child
        .env_remove(RELAY)
        .env_remove(WEB_PORT)
        .env_remove(WEB_ORIGIN);
    if let Some(url) = relay {
        child.env(RELAY, url);
    }
    child
}

struct StopOn(String);

impl Layer<Registry> for StopOn {
    fn on_event(&self, event: &tracing::Event<'_>, _: Context<'_, Registry>) {
        if event.metadata().name() == self.0 {
            // Skip the normal daemon shutdown and every Rust destructor.
            std::process::exit(STOPPED);
        }
    }
}

#[tokio::test]
#[ignore = "launched by journal recovery tests"]
async fn daemon_stops_at_the_requested_journal_boundary() {
    let Ok(event) = std::env::var(STOP_AT) else {
        return;
    };
    let paths = Paths::at(std::env::var_os(STATE_DIR).unwrap());
    let relay = std::env::var(RELAY).ok();
    let direct = relay.is_none();
    tracing::subscriber::set_global_default(Registry::default().with(StopOn(event))).unwrap();
    let browser = std::env::var(WEB_PORT)
        .ok()
        .map(|port| (port.parse().unwrap(), std::env::var(WEB_ORIGIN).unwrap()));
    run_with_browser(
        Options {
            paths,
            local_registry: None,
            relays: relay.map_or(Relays::Disabled, |url| Relays::Custom(vec![url])),
            direct,
            require_hybrid: false,
            require_peer_auth: false,
            share_known_peers: false,
            discover_lan: false,
            dns_discovery: None,
            passphrase: None,
            loopback: direct,
            advertise_name: false,
            peer_retry_max_secs: 60,
            restored: false,
            program_check: None,
        },
        browser,
        || eprintln!("airc: daemon running for journal recovery"),
    )
    .await
    .unwrap();
    panic!("the daemon stopped without reaching the journal boundary");
}
