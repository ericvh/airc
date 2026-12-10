use super::Scenario;
use crate::common::{Party, succeeded, text};
use airc_crypto::suites::Hybrid;
use cucumber::{given, then, when};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Exchange {
    parties: BTreeMap<String, Party>,
    channel: String,
    invitation: String,
    backup: Option<Party>,
    contact: Option<Value>,
    resolved: Option<Value>,
    response: Option<(Value, i32)>,
}

#[given("Alice, Bob and Carol run hybrid daemons")]
fn daemons(s: &mut Scenario) {
    for name in ["Alice", "Bob", "Carol"] {
        let mut party = Party::new_with_suite(name, Hybrid::ID);
        party.start();
        s.compact.parties.insert(name.to_owned(), party);
    }
}

#[given("Alice creates a hybrid group")]
fn group(s: &mut Scenario) {
    s.compact.channel = text(
        &s.compact.parties["Alice"].json(&["channel", "create", "Field notes"]),
        "channel",
    );
}

#[when("Alice issues a one-use compact invitation")]
fn invitation(s: &mut Scenario) {
    let result = s.compact.parties["Alice"].json(&[
        "channel",
        "invite",
        &s.compact.channel,
        "--compact",
        "--uses",
        "1",
    ]);
    s.compact.invitation = text(&result, "invite");
}

#[then("the compact invitation fits in 320 characters")]
fn size(s: &mut Scenario) {
    assert!(s.compact.invitation.starts_with("invite:v4."));
    assert!(s.compact.invitation.len() <= 320);
}

fn private_call(party: &Party, args: &[&str], token: &str) -> (Value, i32) {
    let mut all = vec!["--json"];
    all.extend_from_slice(args);
    let (stdout, stderr, exit) = party.plain(&all, Some(token));
    assert!(stderr.is_empty());
    (
        serde_json::from_str(&stdout).expect("one JSON result"),
        exit,
    )
}

#[when(regex = r"^(Bob|Carol) redeems the compact invitation(?: again)?$")]
fn redeem(s: &mut Scenario, holder: String) {
    let result = succeed_without_token(private_call(
        &s.compact.parties[&holder],
        &["channel", "join", "-"],
        &s.compact.invitation,
    ));
    assert_eq!(result["channel"], s.compact.channel);
}

fn succeed_without_token(answer: (Value, i32)) -> Value {
    succeeded(answer, "compact operation")
}

#[then(regex = r"^(Bob|Carol) (?:becomes|remains) a member$")]
fn membership(s: &mut Scenario, holder: String) {
    s.compact.parties[&holder].until(&["channel", "list"], |result| {
        result["channels"]
            .as_array()
            .unwrap()
            .iter()
            .any(|channel| channel["channel"] == s.compact.channel && channel["member"] == true)
    });
}

#[when("Alice restarts her hybrid daemon")]
fn restart(s: &mut Scenario) {
    let alice = s.compact.parties.get_mut("Alice").unwrap();
    alice.stop();
    alice.start();
}

#[given("Alice starts requiring peer authentication")]
fn require_auth(s: &mut Scenario) {
    let alice = s.compact.parties.get_mut("Alice").unwrap();
    alice.stop();
    alice.start_with(&["--require-peer-auth"]);
}

#[when("Alice pins Bob's fingerprint")]
fn pin_holder(s: &mut Scenario) {
    let bob = s.compact.parties["Bob"].json(&["peer", "auth", "fingerprint"]);
    let endpoint = text(&bob, "endpoint");
    let fingerprint = text(&bob, "fingerprint");
    s.compact.parties["Alice"].json(&["peer", "pin", &endpoint, &fingerprint]);
}

#[when("Bob and Carol update Alice's direct route")]
fn route(s: &mut Scenario) {
    let addr = text(
        &s.compact.parties["Alice"].json(&["daemon", "status"]),
        "addr",
    );
    for name in ["Bob", "Carol"] {
        s.compact.parties[name].json(&["peer", "add", &addr]);
    }
}

#[when(regex = r"^(Bob|Carol) presents the same compact invitation$")]
fn other_holder(s: &mut Scenario, holder: String) {
    s.compact.response = Some(private_call(
        &s.compact.parties[&holder],
        &["channel", "join", "-"],
        &s.compact.invitation,
    ));
}

#[when("Alice releases the signing hold")]
fn release(s: &mut Scenario) {
    s.compact.parties["Alice"].json(&["daemon", "release-signing"]);
}

#[when("Bob pins Carol's fingerprint for Alice's endpoint")]
fn mismatch(s: &mut Scenario) {
    let alice = s.compact.parties["Alice"].json(&["peer", "auth", "fingerprint"]);
    let carol = s.compact.parties["Carol"].json(&["peer", "auth", "fingerprint"]);
    let endpoint = text(&alice, "endpoint");
    let fingerprint = text(&carol, "fingerprint");
    s.compact.parties["Bob"].json(&["peer", "pin", &endpoint, &fingerprint]);
}

#[then("Bob's daemon refuses the peer proof")]
fn bad_proof(s: &mut Scenario) {
    let (answer, code) = s.compact.response.take().unwrap();
    assert_eq!(
        (answer["error"]["code"].as_str(), code),
        (Some("peer_auth_failed"), 1)
    );
}

#[then("the issuer refuses compact redemption")]
fn refused(s: &mut Scenario) {
    assert_refused(s.compact.response.take().unwrap());
}

fn assert_refused((answer, code): (Value, i32)) {
    assert_eq!(
        (answer["error"]["code"].as_str(), code),
        (Some("compact_refused"), 1)
    );
}

#[when("Alice backs up the hybrid daemon")]
fn backup(s: &mut Scenario) {
    let backup = Party::uninitialized("compact-restored");
    s.compact.parties["Alice"].json(&["daemon", "backup", "--to", backup.dir.to_str().unwrap()]);
    s.compact.backup = Some(backup);
}

#[when("Alice restores the backed-up hybrid daemon")]
fn restore(s: &mut Scenario) {
    s.compact.parties.get_mut("Alice").unwrap().stop();
    let mut restored = s.compact.backup.take().unwrap();
    restored.start();
    s.compact.parties.insert("Alice".to_owned(), restored);
}

#[when("Bob issues a compact contact")]
fn contact(s: &mut Scenario) {
    s.compact.contact = Some(s.compact.parties["Bob"].json(&["contact", "issue"]));
}

#[when("Alice resolves the compact contact")]
fn resolve(s: &mut Scenario) {
    let token = text(s.compact.contact.as_ref().unwrap(), "contact");
    s.compact.resolved = Some(succeed_without_token(private_call(
        &s.compact.parties["Alice"],
        &["contact", "resolve"],
        &token,
    )));
}

#[then("the resolved contact identifies Bob")]
fn keys(s: &mut Scenario) {
    let answer = s.compact.resolved.as_ref().unwrap();
    let bob = s.compact.parties["Bob"].json(&["identity", "show"]);
    assert_eq!(answer["identity"], bob["identity"]);
    let resolved = airc_api::text::parse_contact(answer["contact"].as_str().unwrap()).unwrap();
    let expected = airc_api::text::parse_contact(bob["contact"].as_str().unwrap()).unwrap();
    assert!(resolved.identity == expected.identity && resolved.kem == expected.kem);
}

#[when("Bob withdraws the compact contact")]
fn withdraw(s: &mut Scenario) {
    let reference = text(s.compact.contact.as_ref().unwrap(), "reference");
    s.compact.parties["Bob"].json(&["contact", "withdraw", &reference]);
}

#[then("Carol cannot resolve the compact contact")]
fn withdrawn(s: &mut Scenario) {
    let token = text(s.compact.contact.as_ref().unwrap(), "contact");
    assert_refused(private_call(
        &s.compact.parties["Carol"],
        &["contact", "resolve"],
        &token,
    ));
}

#[when("Alice grants Bob membership using the resolved contact")]
fn grant(s: &mut Scenario) {
    let contact = text(s.compact.resolved.as_ref().unwrap(), "contact");
    s.compact.parties["Alice"].json(&["channel", "grant", &s.compact.channel, &contact]);
}

#[then("Alice sees Bob as a member")]
fn granted(s: &mut Scenario) {
    let bob = s.compact.parties["Bob"].json(&["identity", "show"]);
    let members = s.compact.parties["Alice"].json(&["channel", "members", &s.compact.channel]);
    assert!(
        members["members"]
            .as_array()
            .unwrap()
            .iter()
            .any(|member| member["identity"] == bob["identity"])
    );
}
