use super::Scenario;
use crate::common::{Party, eventually, succeeded, text};
use airc_crypto::suites::Hybrid;
use airc_daemon::state::Paths;
use cucumber::{given, then, when};
use serde_json::Value;
use std::collections::BTreeMap;

mod crash;

#[derive(Default)]
pub(super) struct Exchange {
    parties: BTreeMap<String, Party>,
    channel: String,
    invitation: String,
    backup: Option<Party>,
    contact: Option<Value>,
    resolved: Option<Value>,
    direct: Option<Value>,
    response: Option<(Value, i32)>,
    concurrent: Option<[(Value, i32); 2]>,
    admitted: Option<&'static str>,
    before_pin_replacement: Option<Vec<u8>>,
    before_failed_redemption: Option<(i64, Vec<u8>)>,
    first_message: Option<String>,
    unused_route: Option<std::net::UdpSocket>,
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

#[when(regex = r"^Alice issues a (one-use compact|full) invitation(?: lasting ([0-9]+) seconds)?$")]
fn invitation(s: &mut Scenario, form: String, ttl: String) {
    let mut args = vec!["channel", "invite", &s.compact.channel, "--uses", "1"];
    if form == "one-use compact" {
        args.push("--compact");
    }
    if !ttl.is_empty() {
        args.extend(["--ttl", &ttl]);
    }
    let result = s.compact.parties["Alice"].json(&args);
    s.compact.invitation = text(&result, "invite");
}

#[when(regex = r"^Alice issues a compact invitation with (new|full) history$")]
fn invitation_with_history(s: &mut Scenario, history: String) {
    let result = s.compact.parties["Alice"].json(&[
        "channel",
        "invite",
        &s.compact.channel,
        "--compact",
        "--history",
        &history,
    ]);
    s.compact.invitation = text(&result, "invite");
}

#[when(expr = "Alice sends {string} to the group")]
fn send(s: &mut Scenario, message: String) {
    let written =
        s.compact.parties["Alice"].json(&["message", "send", &s.compact.channel, &message]);
    s.compact
        .first_message
        .get_or_insert_with(|| text(&written, "id"));
}

#[then(regex = r"^Alice's roster lists Bob with (new|full) history$")]
fn member_history(s: &mut Scenario, history: String) {
    let bob = s.compact.parties["Bob"].json(&["identity", "show"]);
    let members = s.compact.parties["Alice"].json(&["channel", "members", &s.compact.channel]);
    let member = members["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|member| member["identity"] == bob["identity"])
        .unwrap();
    assert_eq!(member["history"], history);
}

#[then(regex = r"^Bob reads (only the message after admission|both messages)$")]
fn visible_history(s: &mut Scenario, messages: String) {
    let expected: &[&str] = if messages == "both messages" {
        &["Before admission", "After admission"]
    } else {
        &["After admission"]
    };
    let bob = &s.compact.parties["Bob"];
    bob.sees(&s.compact.channel, expected);
    let id = s.compact.first_message.as_deref().unwrap();
    let command = [
        "message",
        "context",
        &s.compact.channel,
        id,
        "--radius",
        "0",
    ];
    if expected.len() == 1 {
        assert_eq!(bob.error(&command), ("not_found".to_owned(), 1));
    } else {
        let context = bob.json(&command);
        let item = &context["page"]["items"][0];
        assert_eq!(item["id"], id);
        assert_eq!(item["text"], "Before admission");
    }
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

#[when(regex = r"^(Bob|Carol) redeems the (?:compact|full) invitation(?: again)?$")]
fn redeem(s: &mut Scenario, holder: String) {
    let result = succeed_without_token(join_invitation(s, &holder));
    assert_eq!(result["channel"], s.compact.channel);
}

fn join_invitation(s: &Scenario, holder: &str) -> (Value, i32) {
    let party = &s.compact.parties[holder];
    let token = &s.compact.invitation;
    if token.starts_with("invite:v4.") {
        private_call(party, &["channel", "join", "-"], token)
    } else {
        party.raw(&["channel", "join", token])
    }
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

#[when(regex = r"^(Alice|Bob) restarts (?:her|his) hybrid daemon$")]
fn restart(s: &mut Scenario, participant: String) {
    let party = s.compact.parties.get_mut(&participant).unwrap();
    party.stop();
    party.start();
}

#[when(regex = r"^(Alice|Bob) stops (?:her|his) hybrid daemon$")]
fn stop(s: &mut Scenario, participant: String) {
    s.compact.parties.get_mut(&participant).unwrap().stop();
}

#[when("the invitation names an address outside Bob's transport policy")]
fn disallow_route(s: &mut Scenario) {
    let mut invitation = airc_api::text::compact::parse_invitation(&s.compact.invitation).unwrap();
    invitation.capability.direct = vec!["192.0.2.1:40352".parse().unwrap()];
    s.compact.invitation = airc_api::text::compact::invitation(&invitation).unwrap();
}

#[when("the compact invitation also names an unused local route")]
fn add_unused_route(s: &mut Scenario) {
    use airc_api::text::compact;

    let unused = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    let mut invitation = compact::parse_invitation(&s.compact.invitation).unwrap();
    invitation
        .capability
        .direct
        .push(unused.local_addr().unwrap());
    s.compact.invitation = compact::invitation(&invitation).unwrap();
    s.compact.unused_route = Some(unused);
}

#[then("Bob saves only Alice's authenticated route")]
fn saved_route(s: &mut Scenario) {
    use airc_daemon::state::Saved;

    let address = text(
        &s.compact.parties["Alice"].json(&["daemon", "status"]),
        "addr",
    );
    let paths = Paths::at(&s.compact.parties["Bob"].dir);
    assert_eq!(Saved::load(&paths).unwrap().peers, [address]);
}

#[when("the invitation expires in five seconds")]
fn shorten_expiry(s: &mut Scenario) {
    let expires_ms = airc_api::text::now_ms() + 5_000;
    s.compact.invitation = if s.compact.invitation.starts_with("invite:v4.") {
        let mut token = airc_api::text::compact::parse_invitation(&s.compact.invitation).unwrap();
        token.capability.expires_ms = expires_ms;
        airc_api::text::compact::invitation(&token).unwrap()
    } else {
        let mut token = airc_api::text::parse_invite(&s.compact.invitation).unwrap();
        token.expires_ms = expires_ms;
        airc_api::text::invite(&token)
    };
}

#[when("Bob presents the compact invitation with a later advertised expiry")]
fn extend_invitation_expiry(s: &mut Scenario) {
    use airc_api::text::compact;

    let mut token = compact::parse_invitation(&s.compact.invitation).unwrap();
    token.capability.expires_ms = extend_expiry(token.capability.expires_ms);
    s.compact.invitation = compact::invitation(&token).unwrap();
    other_holder(s, "Bob".to_owned());
}

fn extend_expiry(issued_expiry: u64) -> u64 {
    use airc_api::text::now_ms;

    eventually(
        "the issuer's original capability expiry has passed",
        || now_ms() >= issued_expiry,
        || format!("the expiry is {issued_expiry}"),
    );
    now_ms() + 60_000
}

#[then(regex = r"^Bob's channel list reports ([a-z_]+(?: or [a-z_]+)?) without the invitation$")]
fn observation(s: &mut Scenario, stage: String) {
    let listing = s.compact.parties["Bob"].until(&["channel", "list"], |listing| {
        listing["channels"]
            .as_array()
            .unwrap()
            .iter()
            .any(|channel| {
                channel["channel"] == s.compact.channel
                    && stage
                        .split(" or ")
                        .any(|stage| channel["join_stage"] == stage)
            })
    });
    assert!(!listing.to_string().contains(&s.compact.invitation));
}

#[then("Bob discards the expired full invitation")]
fn discarded_invitation(s: &mut Scenario) {
    use airc_daemon::state::Saved;

    let paths = Paths::at(&s.compact.parties["Bob"].dir);
    eventually(
        "expired full invitation removed from saved joins",
        || Saved::load(&paths).is_ok_and(|saved| !saved.joins.contains(&s.compact.invitation)),
        || "the retry credential is still saved".to_owned(),
    );
}

#[given("Alice starts requiring peer authentication")]
fn require_auth(s: &mut Scenario) {
    let alice = s.compact.parties.get_mut("Alice").unwrap();
    alice.stop();
    alice.start_with(&["--require-peer-auth"]);
}

#[when(regex = r"^(Alice|Bob) pins (Alice|Bob)'s fingerprint$")]
fn pin_holder(s: &mut Scenario, holder: String, issuer: String) {
    pin_fingerprint(s, &holder, &issuer, &issuer);
}

#[when("Bob pins Alice's full key")]
fn pin_full(s: &mut Scenario) {
    let alice = s.compact.parties["Alice"].json(&["peer", "auth", "show"]);
    let bob = &s.compact.parties["Bob"];
    bob.json(&[
        "peer",
        "pin",
        &text(&alice, "endpoint"),
        &text(&alice, "key"),
    ]);
    s.compact.before_pin_replacement = Some(std::fs::read(Paths::at(&bob.dir).saved()).unwrap());
}

#[when("Bob restarts before the old full pin is removed")]
fn restart_before_pin_cleanup(s: &mut Scenario) {
    let bob = s.compact.parties.get_mut("Bob").unwrap();
    bob.stop();
    // Keep the journal where the daemon committed the new fingerprint.
    std::fs::write(
        Paths::at(&bob.dir).saved(),
        s.compact.before_pin_replacement.take().unwrap(),
    )
    .unwrap();
    bob.start();
}

#[when(regex = r"^(Alice|Bob) and Carol update (Alice|Bob)'s direct route$")]
fn route(s: &mut Scenario, holder: String, issuer: String) {
    let addr = text(
        &s.compact.parties[&issuer].json(&["daemon", "status"]),
        "addr",
    );
    for name in [holder.as_str(), "Carol"] {
        s.compact.parties[name].json(&["peer", "add", &addr]);
    }
}

#[when(regex = r"^(Bob|Carol) presents the (?:same compact|full) invitation$")]
fn other_holder(s: &mut Scenario, holder: String) {
    s.compact.response = Some(join_invitation(s, &holder));
}

#[when("Bob and Carol redeem the compact invitation concurrently")]
fn concurrent_redemption(s: &mut Scenario) {
    let ready = std::sync::Barrier::new(2);
    let invitation = &s.compact.invitation;
    let bob = &s.compact.parties["Bob"];
    let carol = &s.compact.parties["Carol"];
    let answers = std::thread::scope(|scope| {
        let attempt = |holder| {
            ready.wait();
            private_call(holder, &["channel", "join", "-"], invitation)
        };
        let bob = scope.spawn(move || attempt(bob));
        let carol = attempt(carol);
        [bob.join().unwrap(), carol]
    });
    s.compact.concurrent = Some(answers);
}

#[then("exactly one holder becomes a member")]
fn exactly_one_holder(s: &mut Scenario) {
    let [bob, carol] = s.compact.concurrent.take().unwrap();
    let (winner, loser) = match (bob.1, carol.1) {
        (0, 1) => ("Bob", carol),
        (1, 0) => ("Carol", bob),
        _ => panic!(
            "expected one successful redemption, got {} and {}",
            bob.1, carol.1
        ),
    };
    assert_refused(loser);
    membership(s, winner.to_owned());
    let members = s.compact.parties["Alice"].json(&["channel", "members", &s.compact.channel]);
    for name in ["Bob", "Carol"] {
        let subject = s.compact.parties[name].json(&["identity", "show"]);
        let listed = members["members"]
            .as_array()
            .unwrap()
            .iter()
            .any(|member| member["identity"] == subject["identity"]);
        assert_eq!(listed, name == winner, "issuer's roster entry for {name}");
    }
    s.compact.admitted = Some(winner);
}

#[when("both holders present the compact invitation again")]
fn retry_both(s: &mut Scenario) {
    concurrent_redemption(s);
}

#[then("only the admitted holder can redeem it")]
fn same_holder(s: &mut Scenario) {
    let [bob, carol] = s.compact.concurrent.take().unwrap();
    let (winner, loser) = if s.compact.admitted == Some("Bob") {
        (bob, carol)
    } else {
        (carol, bob)
    };
    let result = succeed_without_token(winner);
    assert_eq!(result["channel"], s.compact.channel);
    assert_refused(loser);
}

#[when("Alice releases the signing hold")]
fn release(s: &mut Scenario) {
    s.compact.parties["Alice"].json(&["daemon", "release-signing"]);
}

#[when("Bob pins Carol's fingerprint for Alice's endpoint")]
fn mismatch(s: &mut Scenario) {
    pin_fingerprint(s, "Bob", "Alice", "Carol");
}

fn pin_fingerprint(s: &Scenario, holder: &str, endpoint_of: &str, fingerprint_of: &str) {
    let auth = |name| s.compact.parties[name].json(&["peer", "auth", "fingerprint"]);
    let endpoint = text(&auth(endpoint_of), "endpoint");
    let fingerprint = text(&auth(fingerprint_of), "fingerprint");
    s.compact.parties[holder].json(&["peer", "pin", &endpoint, &fingerprint]);
}

#[then("Bob's daemon reports a peer pin conflict and leaves the channel untracked")]
fn pin_conflict(s: &mut Scenario) {
    let (answer, code) = s.compact.response.take().unwrap();
    assert_eq!(
        (answer["error"]["code"].as_str(), code),
        (Some("peer_pin_conflict"), 1)
    );
    let channels = s.compact.parties["Bob"].json(&["channel", "list"]);
    assert!(
        channels["channels"]
            .as_array()
            .unwrap()
            .iter()
            .all(|channel| channel["channel"] != s.compact.channel)
    );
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

#[when(regex = r"^(Alice|Bob) backs up the hybrid daemon$")]
fn backup(s: &mut Scenario, operator: String) {
    let backup = Party::uninitialized("compact-restored");
    s.compact.parties[&operator].json(&["daemon", "backup", "--to", backup.dir.to_str().unwrap()]);
    s.compact.backup = Some(backup);
}

#[when(regex = r"^(Alice|Bob) restores the backed-up hybrid daemon$")]
fn restore(s: &mut Scenario, operator: String) {
    s.compact.parties.get_mut(&operator).unwrap().stop();
    let mut restored = s.compact.backup.take().unwrap();
    restored.start();
    s.compact.parties.insert(operator, restored);
}

const COMPACT_STATE_KEY: &[u8] = b"compact-capabilities/v1";

fn database(party: &Party) -> rusqlite::Connection {
    rusqlite::Connection::open(Paths::at(&party.dir).journal()).unwrap()
}

fn redemption_records(db: &rusqlite::Connection) -> (i64, Vec<u8>) {
    let count = db
        .query_row("SELECT count(*) FROM records", [], |row| row.get(0))
        .unwrap();
    (count, private_capabilities(db))
}

fn private_capabilities(db: &rusqlite::Connection) -> Vec<u8> {
    db.query_row(
        "SELECT value FROM private_state WHERE key = ?1",
        [COMPACT_STATE_KEY],
        |row| row.get(0),
    )
    .unwrap()
}

#[when("Alice's journal refuses the compact redemption update")]
fn refuse_append(s: &mut Scenario) {
    let db = database(&s.compact.parties["Alice"]);
    s.compact.before_failed_redemption = Some(redemption_records(&db));
    // The store has appended the grant inside the open transaction by
    // the time this trigger refuses the invitation debit.
    db.execute_batch(
        "CREATE TRIGGER refuse_compact_redemption BEFORE UPDATE ON private_state
         WHEN NEW.key = CAST('compact-capabilities/v1' AS BLOB)
         BEGIN SELECT RAISE(ABORT, 'fixture refused compact redemption'); END;",
    )
    .unwrap();
}

#[then("Bob receives no successful redemption")]
fn no_success(s: &mut Scenario) {
    let (answer, code) = s.compact.response.take().unwrap();
    assert_eq!(code, 1);
    assert_eq!(answer["ok"], false);
    assert!(!answer.to_string().contains(&s.compact.invitation));
}

#[then("the failed redemption leaves no grant record or use debit")]
fn unchanged_after_failure(s: &mut Scenario) {
    let issuer = s.compact.parties.get_mut("Alice").unwrap();
    issuer.daemon_exit();
    assert!(
        issuer
            .daemon_log()
            .contains("fixture refused compact redemption")
    );
    let (records, capability) = redemption_records(&database(&s.compact.parties["Alice"]));
    let (previous_records, previous_capability) =
        s.compact.before_failed_redemption.take().unwrap();
    assert_eq!(records, previous_records, "the failed grant left a record");
    assert!(
        capability == previous_capability,
        "the failed grant changed the capability"
    );
}

#[when("Alice restarts after the failed append")]
fn restart_after_failed_append(s: &mut Scenario) {
    database(&s.compact.parties["Alice"])
        .execute_batch("DROP TRIGGER refuse_compact_redemption;")
        .unwrap();
    s.compact.parties.get_mut("Alice").unwrap().start();
}

#[when(regex = r"^Bob issues a compact contact(?: lasting ([0-9]+) seconds)?$")]
fn contact(s: &mut Scenario, ttl: String) {
    let mut args = vec!["contact", "issue"];
    if !ttl.is_empty() {
        args.extend(["--ttl", &ttl]);
    }
    s.compact.contact = Some(s.compact.parties["Bob"].json(&args));
}

#[when("Alice presents the compact contact with a later advertised expiry")]
fn extend_contact_expiry(s: &mut Scenario) {
    use airc_api::text::compact;

    let token = text(s.compact.contact.as_ref().unwrap(), "contact");
    let mut contact = compact::parse_contact(&token).unwrap();
    contact.capability.expires_ms = extend_expiry(contact.capability.expires_ms);
    let extended = compact::contact(&contact).unwrap();
    s.compact.response = Some(private_call(
        &s.compact.parties["Alice"],
        &["contact", "resolve"],
        &extended,
    ));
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

#[when(
    regex = r"^Alice presents the contact with a fingerprint for a different (signing key|KEM key)$"
)]
fn mismatched_contact(s: &mut Scenario, key: String) {
    use airc_api::text::{self, compact};
    use airc_proto::compact::ContactBundle;

    let full_contact = |participant| {
        let identity = s.compact.parties[participant].json(&["identity", "show"]);
        text::parse_contact(&text(&identity, "contact")).unwrap()
    };
    let bob = full_contact("Bob");
    let carol = full_contact("Carol");
    let mismatched = if key == "signing key" {
        ContactBundle {
            identity: carol.identity,
            kem_key: bob.kem,
            chain: bob.chain,
        }
    } else {
        ContactBundle {
            identity: bob.identity,
            kem_key: carol.kem,
            chain: bob.chain,
        }
    };
    let token = text(s.compact.contact.as_ref().unwrap(), "contact");
    let mut offer = compact::parse_contact(&token).unwrap();
    let expected = mismatched.fingerprint().unwrap();
    assert_ne!(offer.bundle, expected);
    offer.bundle = expected;
    let different = compact::contact(&offer).unwrap();
    let answer = private_call(
        &s.compact.parties["Alice"],
        &["contact", "resolve"],
        &different,
    );
    assert!(!answer.0.to_string().contains(&different));
    s.compact.response = Some(answer);
}

#[then("Alice's daemon refuses to resolve the contact")]
fn reject_mismatched_contact(s: &mut Scenario) {
    let answer = s.compact.response.take().unwrap();
    assert!(
        !answer
            .0
            .to_string()
            .contains(&text(s.compact.contact.as_ref().unwrap(), "contact"))
    );
    assert_refused(answer);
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
    let bob = &s.compact.resolved.as_ref().unwrap()["identity"];
    let members = s.compact.parties["Alice"].json(&["channel", "members", &s.compact.channel]);
    assert!(
        members["members"]
            .as_array()
            .unwrap()
            .iter()
            .any(|member| &member["identity"] == bob)
    );
}

#[when("Alice sends a direct message using the resolved contact")]
fn direct(s: &mut Scenario) {
    let contact = text(s.compact.resolved.as_ref().unwrap(), "contact");
    s.compact.direct = Some(s.compact.parties["Alice"].json(&[
        "message",
        "dm",
        &contact,
        "Notes for the next meeting",
    ]));
}

#[then("Alice can read the direct message")]
fn read_direct(s: &mut Scenario) {
    let channel = text(s.compact.direct.as_ref().unwrap(), "channel");
    s.compact.parties["Alice"].sees(&channel, &["Notes for the next meeting"]);
}

#[then("Bob can cancel the pending join")]
fn can_cancel(s: &mut Scenario) {
    let listing = s.compact.parties["Bob"].json(&["channel", "list"]);
    assert!(
        listing["channels"]
            .as_array()
            .unwrap()
            .iter()
            .any(|channel| {
                channel["channel"] == s.compact.channel && channel["can_cancel_join"] == true
            })
    );
}

#[when("Bob cancels the pending join")]
fn cancel(s: &mut Scenario) {
    let bob = &s.compact.parties["Bob"];
    let cmd = ["channel", "join-cancel", &s.compact.channel];
    let (stdout, stderr, status) = bob.plain(&cmd, None);
    assert_eq!(stdout, "Cancelled the pending compact invitation.\n");
    assert!(stderr.is_empty());
    assert_eq!(status, 0);
}

#[then("Bob cannot resume the cancelled invitation")]
fn cannot_resume(s: &mut Scenario) {
    let bob = &s.compact.parties["Bob"];
    assert_refused(bob.raw(&["channel", "join-resume", &s.compact.channel]));
}

#[then("cancelling the same join has no effect")]
fn cancel_again(s: &mut Scenario) {
    let bob = &s.compact.parties["Bob"];
    let cmd = ["channel", "join-cancel", &s.compact.channel];
    assert_eq!(bob.json(&cmd)["cancelled"], false);
    let (stdout, stderr, status) = bob.plain(
        &["--plain", "channel", "join-cancel", &s.compact.channel],
        None,
    );
    assert_eq!(stdout, "no\n");
    assert!(stderr.is_empty());
    assert_eq!(status, 0);
}

fn holds_retry_secret(party: &Party, invitation: &str) -> bool {
    let invitation = airc_api::text::compact::parse_invitation(invitation).unwrap();
    let secret = airc_proto::encode(&invitation.capability.secret).unwrap();
    private_capabilities(&database(party))
        .windows(secret.len())
        .any(|window| window == secret)
}

#[then("Bob's backup keeps the pending invitation in a private journal")]
fn private_backup(s: &mut Scenario) {
    let backup = s.compact.backup.as_ref().unwrap();
    let bob = &s.compact.parties["Bob"];
    for copy in [bob, backup] {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let path = Paths::at(&copy.dir).journal();
            assert_eq!(
                std::fs::metadata(path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        assert!(holds_retry_secret(copy, &s.compact.invitation));
    }
}

#[then("Bob's live compact state no longer holds the retry credential")]
fn no_retry_secret(s: &mut Scenario) {
    eventually(
        "the compact credential is absent from the live journal",
        || !holds_retry_secret(&s.compact.parties["Bob"], &s.compact.invitation),
        || "the retry credential is still saved".to_owned(),
    );
    if let Some(backup) = &s.compact.backup {
        assert!(holds_retry_secret(backup, &s.compact.invitation));
    }
}
