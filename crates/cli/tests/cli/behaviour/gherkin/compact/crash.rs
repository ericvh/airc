//! The real daemon stops at a journal boundary, before returning a compact grant.

use std::process::Command;

use airc_daemon::{Options, run};
use airc_net::Relays;
use tracing_subscriber::layer::{Context, Layer, SubscriberExt as _};
use tracing_subscriber::registry::Registry;

use super::*;

const STOP_AT: &str = "AIRC_TEST_COMPACT_CRASH_AT";
const ISSUER_DIR: &str = "AIRC_TEST_COMPACT_ISSUER_DIR";
const RELAY_URL: &str = "AIRC_TEST_COMPACT_RELAY";
const STOPPED: i32 = 86;
const COMMITTING: &str = "compact_grant_committing";
const COMMITTED: &str = "compact_grant_committed";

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
#[ignore = "launched by the compact grant recovery tests"]
async fn issuer_stops_at_the_requested_journal_boundary() {
    let Ok(event) = std::env::var(STOP_AT) else {
        return;
    };
    assert!(matches!(event.as_str(), COMMITTING | COMMITTED));
    let paths = Paths::at(std::env::var_os(ISSUER_DIR).unwrap());
    let relay = std::env::var(RELAY_URL).ok();
    let direct = relay.is_none();
    tracing::subscriber::set_global_default(Registry::default().with(StopOn(event))).unwrap();
    run(
        Options {
            paths,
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
            restored: false,
            program_check: None,
        },
        || eprintln!("airc: daemon running for compact grant recovery"),
    )
    .await
    .unwrap();
    panic!("the issuer stopped without reaching the journal boundary");
}

#[test]
fn a_compact_grant_interrupted_before_commit_uses_one_admission_on_retry() {
    recovery(COMMITTING, false);
}

#[test]
fn a_committed_compact_grant_with_a_lost_reply_reuses_the_same_admission() {
    recovery(COMMITTED, true);
}

fn recovery(event: &str, committed: bool) {
    let mut s = Scenario::default();
    let relay = std::env::var(RELAY_URL).ok();
    let start = |party: &mut Party| match relay.as_deref() {
        Some(relay) => party.start_daemon(&["--relay-only", "--relay", relay]),
        None => party.start(),
    };
    let mut issuer = Party::new_with_suite("compact-issuer", Hybrid::ID);
    let mut child = Command::new(std::env::current_exe().unwrap());
    child
        .args([
            "--ignored",
            "--nocapture",
            "--exact",
            "cases::behaviour::gherkin::compact::crash::issuer_stops_at_the_requested_journal_boundary",
        ])
        .env(ISSUER_DIR, &issuer.dir)
        .env(STOP_AT, event);
    issuer.start_daemon_command(child);
    s.compact.parties.insert("Alice".to_owned(), issuer);
    for holder in ["Bob", "Carol", "Dave"] {
        let mut party = Party::new_with_suite(holder, Hybrid::ID);
        start(&mut party);
        s.compact.parties.insert(holder.to_owned(), party);
    }
    group(&mut s);
    let issuer = &s.compact.parties["Alice"];
    let offer = issuer.json(&[
        "channel",
        "invite",
        &s.compact.channel,
        "--compact",
        "--uses",
        "2",
    ]);
    s.compact.invitation = text(&offer, "invite");
    if relay.is_some() {
        let token = airc_api::text::compact::parse_invitation(&s.compact.invitation).unwrap();
        let address = text(&issuer.json(&["daemon", "status"]), "addr");
        let advertised = airc_api::text::parse_peer_addr(&address).unwrap();
        assert_eq!(advertised.relays.len(), 1);
        assert!(token.capability.direct.is_empty());
        assert_eq!(token.capability.relays, advertised.relays);
        eprintln!(
            "relay-only invitation length is {}",
            s.compact.invitation.len()
        );
    }
    let before = redemption_records(&database(issuer));

    let (reply, status) = join_invitation(&s, "Bob");
    assert_eq!(
        (reply["error"]["code"].as_str(), status),
        (Some("compact_exchange"), 1)
    );
    assert!(holds_retry_secret(
        &s.compact.parties["Bob"],
        &s.compact.invitation
    ));
    let issuer = s.compact.parties.get_mut("Alice").unwrap();
    assert_eq!(issuer.daemon_exit().code(), Some(STOPPED));
    let stopped = redemption_records(&database(issuer));
    assert_eq!(stopped.0, before.0 + i64::from(committed));
    assert!((stopped.1 != before.1) == committed);

    start(issuer);
    let address = text(&issuer.json(&["daemon", "status"]), "addr");
    for holder in ["Bob", "Carol", "Dave"] {
        s.compact.parties[holder].json(&["peer", "add", &address]);
    }
    // The holder still has a pending invitation and retries after seeing the new route.
    no_retry_secret(&mut s);
    membership(&mut s, "Bob".to_owned());
    let one_grant = redemption_records(&database(&s.compact.parties["Alice"]));
    assert_eq!(one_grant.0, before.0 + 1);
    if committed {
        assert!(
            one_grant.1 == stopped.1,
            "the retry changed the committed invitation"
        );
    }
    redeem(&mut s, "Bob".to_owned());
    let repeated = redemption_records(&database(&s.compact.parties["Alice"]));
    assert!(
        repeated == one_grant,
        "the repeated attempt changed the issuer journal"
    );

    redeem(&mut s, "Carol".to_owned());
    membership(&mut s, "Carol".to_owned());
    assert_refused(join_invitation(&s, "Dave"));
    let spent = redemption_records(&database(&s.compact.parties["Alice"]));
    assert_eq!(spent.0, before.0 + 2);
    for (_, mut party) in s.compact.parties {
        party.stop();
    }
}
