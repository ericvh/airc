//! Bindings for mailbox process scenarios.

use std::collections::BTreeMap;

use airc_api::text::parse_peer_addr;
use cucumber::arguments::quoted;
use cucumber::{given, then, when};

use super::Scenario;
use crate::common::{Party, text};

use super::super::super::mailbox::Mailbox;

/// Parties, the mailbox process, and the saved message IDs of one scenario.
pub(super) struct Delivery {
    pub(super) parties: BTreeMap<String, Party>,
    channel: String,
    messages: BTreeMap<String, String>,
    mailbox: Mailbox,
    dial: String,
    address: String,
    endpoint: Option<airc_net::PeerId>,
}

impl Delivery {
    fn new() -> Self {
        Self {
            parties: BTreeMap::new(),
            channel: String::new(),
            messages: BTreeMap::new(),
            mailbox: Mailbox::new(),
            dial: String::new(),
            address: String::new(),
            endpoint: None,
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

    pub(super) fn send(&mut self, sender: &str, body: &str) {
        let id = text(
            &self
                .party(sender)
                .json(&["message", "send", &self.channel, body]),
            "id",
        );
        assert!(
            self.messages.insert(body.to_owned(), id).is_none(),
            "use distinct message texts"
        );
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

#[given(regex = r"^(\w+) starts a daemon on loopback$")]
fn start_daemon(s: &mut Scenario, name: String) {
    assert!(s.channel.is_none() && s.mailbox.is_none());
    let mut party = Party::new(&name);
    party.start();
    let mut delivery = Delivery::new();
    delivery.parties.insert(name, party);
    s.mailbox = Some(delivery);
}

#[given(regex = r"^(\w+) creates a channel$")]
fn create_channel(s: &mut Scenario, name: String) {
    let delivery = s.delivery();
    delivery.channel = text(
        &delivery
            .party(&name)
            .json(&["channel", "create", "offline"]),
        "channel",
    );
    delivery.dial = text(&delivery.party(&name).json(&["daemon", "status"]), "addr");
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

#[given(regex = r"^(\w+) grants (\w+) membership with full history$")]
fn grant(s: &mut Scenario, admin: String, member: String) {
    let delivery = s.delivery();
    let contact = text(
        &delivery.party(&member).json(&["identity", "show"]),
        "contact",
    );
    let channel = delivery.channel.clone();
    delivery
        .party(&admin)
        .json(&["channel", "grant", &channel, &contact, "--history", "full"]);
}

#[given(regex = r"^(\w+) authorizes the mailbox$")]
#[when(regex = r"^(\w+) authorizes the mailbox$")]
fn authorize(s: &mut Scenario, admin: String) {
    let delivery = s.delivery();
    assert!(
        delivery.address.is_empty(),
        "the mailbox is already authorized"
    );
    let channel = delivery.channel.clone();
    let dial = delivery.dial.clone();
    delivery.address = delivery.mailbox.start(&channel, &dial);
    delivery.endpoint = Some(parse_peer_addr(&delivery.address).unwrap().peer);
    delivery
        .party(&admin)
        .json(&["mailbox", "allow", &channel, &delivery.address]);
    delivery.add_mailbox_route(&admin);
}

#[when(regex = r"^the mailbox restarts$")]
fn restart_mailbox(s: &mut Scenario) {
    let delivery = s.delivery();
    delivery.mailbox.stop();
    let channel = delivery.channel.clone();
    let dial = delivery.dial.clone();
    delivery.address = delivery.mailbox.start(&channel, &dial);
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

#[then(regex = r#"^the mailbox holds the header and body of "([^"]+)"$"#)]
fn holds(s: &mut Scenario, message: String) {
    let delivery = s.delivery();
    let Some(id) = delivery.messages.get(&message).cloned() else {
        let held: Vec<_> = delivery.messages.keys().cloned().collect();
        panic!(
            "messages sent in this scenario: {held:?}; expected the header and body of {message:?}"
        );
    };
    let address = delivery.address.clone();
    let channel = delivery.channel.clone();
    delivery
        .mailbox
        .holds_header_and_body(&address, &channel, &id);
}

#[when(regex = r"^(\w+) comes online$")]
fn online(s: &mut Scenario, name: String) {
    let delivery = s.delivery();
    {
        let party = delivery.party_mut(&name);
        assert!(!party.daemon_running(), "{name} is already online");
        party.start();
    }
    if !delivery.address.is_empty() {
        delivery.add_mailbox_route(&name);
    }
}

#[when(regex = r"^(\w+) joins the channel through the mailbox$")]
fn join(s: &mut Scenario, name: String) {
    let delivery = s.delivery();
    delivery.add_mailbox_route(&name);
    let channel = delivery.channel.clone();
    delivery.party(&name).json(&["channel", "join", &channel]);
}

#[then(regex = r#"^(\w+) reads these messages: (.+)$"#)]
fn reads(s: &mut Scenario, name: String, expected: String) {
    let delivery = s.delivery();
    let labels = quoted(&expected);
    let channel = delivery.channel.clone();
    delivery.party(&name).sees(&channel, &labels);
}

#[then("the mailbox directory has no keys.json")]
fn no_keys(s: &mut Scenario) {
    assert!(
        !s.delivery().mailbox.state_path().join("keys.json").exists(),
        "the mailbox directory holds keys.json"
    );
}
