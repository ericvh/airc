//! Bindings for a mailbox at its storage ceiling.

use std::net::SocketAddr;
use std::time::Duration;

use cucumber::{given, then, when};
use serde_json::Value;

use super::super::super::super::mailbox::scrape_metrics;
use super::status::absent_mailbox_address;
use super::{Delivery, Entry, Scenario};
use crate::common::text;

/// The ceiling and metrics address of the running mailbox, and the last
/// membership operation or retraction.
#[derive(Default)]
pub(super) struct Limits {
    configured: Option<u64>,
    metrics: Option<SocketAddr>,
    change: Option<Entry>,
}

impl Delivery {
    /// Restarts the mailbox with a metrics listener and gives each online
    /// party the new route.
    fn restart_with_ceiling(&mut self, max_storage: Option<u64>) {
        let metrics = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        let listen = metrics.to_string();
        let ceiling = max_storage.map(|bytes| bytes.to_string());
        let mut options = vec!["--metrics-listen", &listen];
        if let Some(ceiling) = &ceiling {
            options.extend(["--max-storage", ceiling]);
        }
        self.start_mailbox(&options);
        self.ceiling.configured = max_storage;
        self.ceiling.metrics = Some(metrics);
        let address = &self.address;
        for party in self.parties.values_mut() {
            if party.daemon_running() {
                party.json(&["peer", "add", address]);
            }
        }
    }

    fn scrape(&self) -> String {
        scrape_metrics(self.ceiling.metrics.expect("restart the mailbox first"))
    }

    fn expected_ceiling(&self, named: &str) -> u64 {
        match named {
            "configured" => self.ceiling.configured.expect("configure a ceiling first"),
            "default" => airc_mailbox::DEFAULT_MAX_STORAGE,
            _ => unreachable!("ceiling restricted by the step pattern"),
        }
    }

    fn changed(&mut self, channel: String, result: &Value) {
        let id = text(result, "id");
        self.ceiling.change = Some(Entry { channel, id });
    }

    fn stores_now(&self, message: &str) -> bool {
        let entry = self.message(message);
        self.mailbox
            .holds_now(&self.address, &entry.channel, &entry.id)
    }
}

#[given("the mailbox restarts with a ceiling equal to the size of its journal")]
fn restart_at_size(s: &mut Scenario) {
    let delivery = s.delivery();
    delivery.stop_mailbox();
    let size = delivery.mailbox.status()["storage_bytes"].as_u64().unwrap();
    delivery.restart_with_ceiling(Some(size));
}

#[when("the mailbox restarts with the default ceiling")]
fn restart_at_default(s: &mut Scenario) {
    let delivery = s.delivery();
    delivery.stop_mailbox();
    delivery.restart_with_ceiling(None);
}

/// Several sync rounds of the members fit in the time that the step names.
#[then(regex = r#"^the mailbox does not store "([^"]+)" in ([0-9]+) seconds$"#)]
fn does_not_store(s: &mut Scenario, message: String, seconds: u64) {
    std::thread::sleep(Duration::from_secs(seconds));
    does_not_hold(s, message);
}

#[then(regex = r#"^the mailbox does not hold "([^"]+)"$"#)]
fn does_not_hold(s: &mut Scenario, message: String) {
    assert!(
        !s.delivery().stores_now(&message),
        "the mailbox holds {message:?}"
    );
}

#[when(regex = r#"^(\w+) grants (\w+) membership of "([^"]+)"$"#)]
fn grant(s: &mut Scenario, admin: String, member: String, channel: String) {
    let delivery = s.delivery();
    let member = delivery.party(&member);
    let contact = text(&member.json(&["identity", "show"]), "contact");
    let channel = delivery.channel(&channel).to_owned();
    let result = delivery
        .party(&admin)
        .json(&["channel", "grant", &channel, &contact]);
    delivery.changed(channel, &result);
}

#[when(regex = r#"^(\w+) demotes (\w+) to reader in "([^"]+)"$"#)]
fn demote(s: &mut Scenario, admin: String, member: String, channel: String) {
    let delivery = s.delivery();
    let identity = delivery.identity(&member);
    let channel = delivery.channel(&channel).to_owned();
    let result = delivery.party(&admin).json(&[
        "channel",
        "demote",
        &channel,
        &identity,
        "--role",
        "reader",
        "--previous",
        "writer",
    ]);
    delivery.changed(channel, &result);
}

#[when(regex = r#"^(\w+) revokes (\w+) from "([^"]+)"$"#)]
fn revoke(s: &mut Scenario, admin: String, member: String, channel: String) {
    let delivery = s.delivery();
    let identity = delivery.identity(&member);
    let channel = delivery.channel(&channel).to_owned();
    let result = delivery
        .party(&admin)
        .json(&["channel", "revoke", &channel, &identity]);
    delivery.changed(channel, &result);
}

#[when(regex = r#"^(\w+) authorizes a second mailbox for "([^"]+)"$"#)]
fn authorize_second(s: &mut Scenario, admin: String, channel: String) {
    let delivery = s.delivery();
    let channel = delivery.channel(&channel).to_owned();
    let result =
        delivery
            .party(&admin)
            .json(&["mailbox", "allow", &channel, &absent_mailbox_address()]);
    delivery.changed(channel, &result);
}

#[when(regex = r#"^(\w+) retracts "([^"]+)"$"#)]
fn retract(s: &mut Scenario, admin: String, message: String) {
    let delivery = s.delivery();
    delivery.save_body(&message);
    let entry = delivery.message(&message).clone();
    let result = delivery.party(&admin).json(&[
        "message",
        "retract",
        &entry.channel,
        &entry.id,
        "--reason",
        "spam",
    ]);
    delivery.changed(entry.channel, &result);
}

#[then("the mailbox holds the entry of that change")]
fn holds_change(s: &mut Scenario) {
    let delivery = s.delivery();
    let change = delivery.ceiling.change.as_ref();
    let entry = change.expect("change the channel first");
    delivery
        .mailbox
        .holds(&delivery.address, &entry.channel, &entry.id);
}

#[then(
    regex = r"^the mailbox status reports the (configured|default) ceiling and (a stall|no stall)$"
)]
fn status_reports(s: &mut Scenario, ceiling: String, stall: String) {
    let delivery = s.delivery();
    let status = delivery.mailbox.status();
    assert_eq!(
        (
            status["max_storage_bytes"].as_u64(),
            status["stalled_since_ms"].is_u64(),
            status["stalled_since_ms"].is_null(),
        ),
        (
            Some(delivery.expected_ceiling(&ceiling)),
            stall == "a stall",
            stall == "no stall",
        ),
        "{status}"
    );
}

#[then(
    regex = r"^the mailbox metrics report the (configured|default) ceiling and (a stall|no stall)$"
)]
fn metrics_report(s: &mut Scenario, ceiling: String, stall: String) {
    let delivery = s.delivery();
    let scrape = delivery.scrape();
    let stalled = stall == "a stall";
    for line in [
        format!(
            "airc_mailbox_storage_limit_bytes {}\n",
            delivery.expected_ceiling(&ceiling)
        ),
        format!("airc_mailbox_storage_stalled {}\n", u8::from(stalled)),
    ] {
        assert!(scrape.contains(&line), "expected {line:?} in {scrape}");
    }
    assert_eq!(
        scrape.contains("airc_mailbox_storage_stalled_since_timestamp_seconds"),
        stalled,
        "{scrape}"
    );
}

#[then(regex = r"^the mailbox metrics report (a|no) commit$")]
fn metrics_commit(s: &mut Scenario, commit: String) {
    let scrape = s.delivery().scrape();
    assert_eq!(
        scrape.contains("airc_mailbox_last_commit_timestamp_seconds"),
        commit == "a",
        "{scrape}"
    );
}

#[then("the mailbox metrics name no channel and no mailbox address")]
fn metrics_are_anonymous(s: &mut Scenario) {
    let delivery = s.delivery();
    let scrape = delivery.scrape();
    for token in delivery.channels.values().chain([&delivery.address]) {
        assert!(!scrape.contains(token), "{token} in {scrape}");
    }
}
