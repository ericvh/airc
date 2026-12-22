//! Bindings for mailbox process scenarios.

use std::collections::{BTreeMap, BTreeSet};

use airc_api::text::parse_peer_addr;
use cucumber::arguments::quoted;
use cucumber::{given, then, when};
use serde_json::Value;

use super::Scenario;
use crate::common::{Party, text};

use super::super::super::mailbox::Mailbox;

mod ceiling;
mod status;
mod storage;

/// The channel of a scenario that names none.
const CHANNEL: &str = "offline";

/// Parties, the mailbox process, and the saved message IDs of one scenario.
pub(super) struct Delivery {
    pub(super) parties: BTreeMap<String, Party>,
    /// Parties whose daemons run with `--require-peer-auth`.
    strict: BTreeSet<String>,
    /// Channel tokens by channel name.
    channels: BTreeMap<String, String>,
    messages: BTreeMap<String, Entry>,
    mailbox: Mailbox,
    dial: String,
    address: String,
    endpoint: Option<airc_net::PeerId>,
    /// The ready result of the mailbox process that started last.
    ready: Value,
    /// Standard error of the mailbox process that stopped last.
    log: String,
    status: status::Observed,
    ceiling: ceiling::Limits,
    storage: storage::Probe,
}

/// The tokens of an entry and its channel.
#[derive(Clone)]
struct Entry {
    channel: String,
    id: String,
}

impl Delivery {
    fn new() -> Self {
        Self {
            parties: BTreeMap::new(),
            strict: BTreeSet::new(),
            channels: BTreeMap::new(),
            messages: BTreeMap::new(),
            mailbox: Mailbox::new(),
            dial: String::new(),
            address: String::new(),
            endpoint: None,
            ready: Value::Null,
            log: String::new(),
            status: status::Observed::default(),
            ceiling: ceiling::Limits::default(),
            storage: storage::Probe::default(),
        }
    }
}

impl Scenario {
    fn delivery(&mut self) -> &mut Delivery {
        self.mailbox
            .as_mut()
            .expect("start a mailbox scenario first")
    }
}

impl Delivery {
    fn party(&self, name: &str) -> &Party {
        self.parties
            .get(name)
            .unwrap_or_else(|| panic!("unknown participant {name}"))
    }

    fn party_mut(&mut self, name: &str) -> &mut Party {
        self.parties
            .get_mut(name)
            .unwrap_or_else(|| panic!("unknown participant {name}"))
    }

    /// The token of the channel `name`, or of [`CHANNEL`] for an empty name.
    fn channel(&self, name: &str) -> &str {
        let name = if name.is_empty() { CHANNEL } else { name };
        self.channels
            .get(name)
            .unwrap_or_else(|| panic!("unknown channel {name:?}"))
    }

    fn message(&self, body: &str) -> &Entry {
        self.messages.get(body).unwrap_or_else(|| {
            panic!(
                "messages sent in this scenario: {:?}; expected {body:?}",
                self.messages.keys()
            )
        })
    }

    pub(super) fn send(&mut self, sender: &str, body: &str) {
        self.send_in(sender, body, "");
    }

    fn send_in(&mut self, sender: &str, body: &str, channel: &str) {
        let channel = self.channel(channel).to_owned();
        let id = text(
            &self
                .party(sender)
                .json(&["message", "send", &channel, body]),
            "id",
        );
        assert!(
            self.messages
                .insert(body.to_owned(), Entry { channel, id })
                .is_none(),
            "use distinct message texts"
        );
    }

    /// Starts the daemon of `name` on loopback with its required options.
    fn start_party(&mut self, name: &str) {
        let options: &[&str] = if self.strict.contains(name) {
            &["--require-peer-auth"]
        } else {
            &[]
        };
        self.party_mut(name).start_with(options);
    }

    /// Starts the mailbox for every channel, dialing the channel creator.
    fn start_mailbox(&mut self, options: &[&str]) {
        let channels: Vec<_> = self.channels.values().map(String::as_str).collect();
        self.ready = self.mailbox.start_with(&channels, &self.dial, options);
        self.address = text(&self.ready, "addr");
    }

    fn stop_mailbox(&mut self) {
        self.log = self.mailbox.stop();
    }

    /// The identity key of `name`, which can be offline.
    fn identity(&self, name: &str) -> String {
        text(&self.party(name).json(&["identity", "show"]), "identity")
    }

    fn add_mailbox_route(&self, name: &str) {
        self.party(name).json(&["peer", "add", &self.address]);
    }

    pub(super) fn stop(mut self) {
        if self.mailbox.running() {
            self.mailbox.stop();
        }
        for party in self.parties.values_mut() {
            if party.daemon_running() {
                party.stop();
            }
        }
    }
}

#[given(regex = r"^(\w+) starts a daemon (on loopback|that requires peer authentication)$")]
fn start_daemon(s: &mut Scenario, name: String, mode: String) {
    assert!(s.channel.is_none());
    let delivery = s.mailbox.get_or_insert_with(Delivery::new);
    assert!(
        delivery.parties.is_empty(),
        "start the first daemon once per scenario"
    );
    delivery.parties.insert(name.clone(), Party::new(&name));
    if mode == "that requires peer authentication" {
        delivery.strict.insert(name.clone());
    }
    delivery.start_party(&name);
}

#[given(regex = r#"^(\w+) creates (?:a channel|the channel "([^"]+)")$"#)]
fn create_channel(s: &mut Scenario, creator: String, name: String) {
    let name = if name.is_empty() {
        CHANNEL.to_owned()
    } else {
        name
    };
    let delivery = s.delivery();
    let party = delivery.party(&creator);
    let channel = text(&party.json(&["channel", "create", &name]), "channel");
    delivery.dial = text(&party.json(&["daemon", "status"]), "addr");
    assert!(
        delivery.channels.insert(name, channel).is_none(),
        "use distinct channel names"
    );
}

#[given(regex = r"^(\w+) has an identity$")]
fn identity(s: &mut Scenario, name: String) {
    let delivery = s.delivery();
    assert!(
        delivery
            .parties
            .insert(name.clone(), Party::new(&name))
            .is_none(),
        "{name} already has a party"
    );
}

#[given(regex = r"^(\w+) requires peer authentication$")]
fn requires_authentication(s: &mut Scenario, name: String) {
    let delivery = s.delivery();
    assert!(
        !delivery.party_mut(&name).daemon_running(),
        "{name} is already online"
    );
    delivery.strict.insert(name);
}

#[given(regex = r#"^(\w+) grants (\w+) membership(?: of "([^"]+)")? with full history$"#)]
fn grant(s: &mut Scenario, admin: String, member: String, channel: String) {
    let delivery = s.delivery();
    let contact = text(
        &delivery.party(&member).json(&["identity", "show"]),
        "contact",
    );
    let channel = delivery.channel(&channel);
    delivery
        .party(&admin)
        .json(&["channel", "grant", channel, &contact, "--history", "full"]);
}

/// Allows the mailbox on every channel of the scenario.
#[given(regex = r"^(\w+) authorizes the mailbox$")]
#[when(regex = r"^(\w+) authorizes the mailbox$")]
fn authorize(s: &mut Scenario, admin: String) {
    let delivery = s.delivery();
    assert!(
        delivery.address.is_empty(),
        "the mailbox is already authorized"
    );
    delivery.start_mailbox(&[]);
    delivery.endpoint = Some(parse_peer_addr(&delivery.address).unwrap().peer);
    for channel in delivery.channels.values() {
        delivery
            .party(&admin)
            .json(&["mailbox", "allow", channel, &delivery.address]);
    }
    delivery.add_mailbox_route(&admin);
}

#[when(regex = r"^the mailbox restarts$")]
fn restart_mailbox(s: &mut Scenario) {
    let delivery = s.delivery();
    delivery.stop_mailbox();
    delivery.start_mailbox(&[]);
}

#[when("the mailbox stops")]
fn stop_mailbox(s: &mut Scenario) {
    s.delivery().stop_mailbox();
}

#[then(regex = r#"^the log of the stopped mailbox contains "([^"]+)"$"#)]
fn stopped_log(s: &mut Scenario, expected: String) {
    let log = &s.delivery().log;
    assert!(log.contains(&expected), "expected {expected:?} in {log:?}");
}

#[then("the restarted mailbox keeps the endpoint")]
fn keeps_endpoint(s: &mut Scenario) {
    let delivery = s.delivery();
    let restarted = parse_peer_addr(&delivery.address).unwrap().peer;
    let original = delivery
        .endpoint
        .clone()
        .expect("authorize the mailbox first");
    assert_eq!(
        restarted,
        original,
        "restarted mailbox endpoint {}, original {}",
        restarted.short(),
        original.short()
    );
}

#[given(regex = r#"^the mailbox holds the header and body of "([^"]+)"$"#)]
#[then(regex = r#"^the mailbox holds the header and body of "([^"]+)"$"#)]
fn holds(s: &mut Scenario, message: String) {
    let delivery = s.delivery();
    let entry = delivery.message(&message);
    delivery
        .mailbox
        .holds_header_and_body(&delivery.address, &entry.channel, &entry.id);
}

#[given(regex = r#"^(\w+) sends "([^"]+)" in "([^"]+)"$"#)]
#[when(regex = r#"^(\w+) sends "([^"]+)" in "([^"]+)"$"#)]
fn send_in(s: &mut Scenario, sender: String, body: String, channel: String) {
    s.delivery().send_in(&sender, &body, &channel);
}

#[when(regex = r"^(\w+) comes online$")]
fn online(s: &mut Scenario, name: String) {
    let delivery = s.delivery();
    assert!(
        !delivery.party_mut(&name).daemon_running(),
        "{name} is already online"
    );
    delivery.start_party(&name);
    if !delivery.address.is_empty() {
        delivery.add_mailbox_route(&name);
    }
}

#[when(regex = r#"^(\w+) joins (?:the channel|"([^"]+)") through the mailbox$"#)]
fn join(s: &mut Scenario, name: String, channel: String) {
    let delivery = s.delivery();
    delivery.add_mailbox_route(&name);
    delivery
        .party(&name)
        .json(&["channel", "join", delivery.channel(&channel)]);
}

#[then(regex = r#"^(\w+) reads these messages(?: in "([^"]+)")?: (.+)$"#)]
fn reads(s: &mut Scenario, name: String, channel: String, expected: String) {
    let delivery = s.delivery();
    delivery
        .party(&name)
        .sees(delivery.channel(&channel), &quoted(&expected));
}

#[then("the mailbox directory has no keys.json")]
fn no_keys(s: &mut Scenario) {
    assert!(
        !s.delivery().mailbox.state_path().join("keys.json").exists(),
        "the mailbox directory holds keys.json"
    );
}
