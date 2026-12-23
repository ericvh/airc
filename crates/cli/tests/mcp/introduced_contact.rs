//! Check seeded recovery states and live exchanges between three daemons.
//! The introducer only has an independent relationship with each recipient.
use super::*;
use airc_api::text as tokens;
use airc_crypto::{OsEntropy, Registry};
use airc_daemon::state::{Journal, Keys, Paths};
use airc_net::iroh::endpoint_of;
use airc_node::Node;
use airc_proto::{TransportBinding, TransportKind, introduction::Contact};
use std::fmt::Write as _;

fn seed(cedar: &Party, bob: &Party) -> Value {
    let paths = Paths::at(&cedar.dir);
    let keys = Keys::load(&paths, None).unwrap();
    let mut node = Node::new(
        Registry::default(),
        endpoint_of(&keys.endpoint),
        TransportKind::Iroh,
        Box::new(OsEntropy),
    );
    let now = tokens::now_ms();
    let actor = node
        .add_identity(keys.identity, keys.kem, &[], now)
        .unwrap();
    let other = Paths::at(&bob.dir);
    let peer = Keys::public(&other).unwrap();
    let endpoint = endpoint_of(&Keys::load(&other, None).unwrap().endpoint);
    let expected = json!({"contact":tokens::contact(&peer.identity,&peer.kem,&[]),
        "identity":tokens::identity(&peer.identity)});
    let (_, exchange) = node
        .registry()
        .get(actor.suite)
        .unwrap()
        .kem_keygen(&mut OsEntropy)
        .unwrap();
    let contact = Contact {
        route: TransportBinding {
            identity: peer.identity,
            transport: TransportKind::Iroh,
            node_id: endpoint.0,
            not_after_ms: now + 600_000,
        },
        kem_key: peer.kem,
        exchange,
    };
    let selector = node.private_contact_selector(&actor).unwrap();
    let sealed = node
        .seal_private_contact(&actor, &contact, &[], now)
        .unwrap();
    drop(Journal::open(&paths).unwrap());
    rusqlite::Connection::open(paths.journal())
        .unwrap()
        .execute(
            "INSERT INTO private_state(key, value) VALUES (?1, ?2)",
            rusqlite::params![&selector[..], sealed],
        )
        .unwrap();
    expected
}

#[test]
fn introduced_contact_is_local_repeatable_and_primary_only() {
    let mut cedar = Party::new("cedar");
    let mut bob = Party::new("bob");
    let expected = seed(&cedar, &bob);
    cedar.start();
    cedar.crash();
    cedar.start();
    let command = ["contact", "introduced"];
    for mode in [vec![], vec!["--plain"], vec!["--no-input"]] {
        let args = [mode.as_slice(), &command].concat();
        assert_eq!(
            cedar.plain(&args, None),
            (
                format!("{}\n", text(&expected, "contact")),
                String::new(),
                0
            )
        );
    }
    assert_eq!(
        cedar.plain(&["--quiet", "contact", "introduced"], None),
        (String::new(), String::new(), 0)
    );
    let (out, err, status) = cedar.plain(&["--json", "contact", "introduced"], None);
    assert_eq!((err, status), (String::new(), 0));
    assert_eq!(
        serde_json::from_str::<Value>(&out).unwrap(),
        json!({"ok":true,"result":expected})
    );
    let mut mcp = Mcp::start(&cedar);
    for _ in 0..2 {
        assert_eq!(mcp.call("introduced_contact", json!({})), expected);
    }
    let group = cedar.json(&["channel", "create", "private"]);
    let sub = mcp.call("create_sub", json!({"channel":group["channel"]}));
    let helper = text(&sub, "identity");
    let mut scoped = Mcp::start_helper(&cedar, &helper);
    assert_eq!(
        scoped.fails("introduced_contact", json!({})),
        "sub_identity"
    );
    assert_eq!(scoped.close(), 0);
    assert_eq!(
        cedar.error(&["--as", &helper, "contact", "introduced"]),
        ("sub_identity".to_owned(), 1)
    );
    assert_eq!(mcp.close(), 0);
    cedar.stop();
    cedar.start();
    assert_eq!(cedar.json(&command), expected);
    cedar.stop();

    bob.start();
    assert_eq!(
        bob.plain(&command, None),
        (
            String::new(),
            "airc: no introduced contact for this identity\n".to_owned(),
            1
        )
    );
    assert_eq!(bob.error(&command), ("not_found".to_owned(), 1));
    let mut other = Mcp::start(&bob);
    assert_eq!(other.fails("introduced_contact", json!({})), "not_found");
    assert_eq!(other.close(), 0);
    bob.stop();
}

#[test]
fn a_damaged_contact_is_not_a_missing_contact() {
    let mut cedar = Party::new("damaged");
    seed(&cedar, &Party::new("peer"));
    rusqlite::Connection::open(Paths::at(&cedar.dir).journal())
        .unwrap()
        .execute(
            "UPDATE private_state SET value = zeroblob(length(value))",
            [],
        )
        .unwrap();
    cedar.start();
    assert_eq!(
        cedar.error(&["contact", "introduced"]),
        ("internal".to_owned(), 1)
    );
    let mut mcp = Mcp::start(&cedar);
    assert_eq!(mcp.fails("introduced_contact", json!({})), "internal");
    assert_eq!(mcp.close(), 0);
    cedar.stop();
}

// Stage signed requests offline for deterministic expiry and paging.
fn requests(party: &Party, alice: &Party, count: u8) -> Vec<Value> {
    requests_allowing(party, alice, count, false)
}

// Staged requests of version 2 allow route hints (ADR 0094).
fn requests_allowing(party: &Party, alice: &Party, count: u8, route_hints: bool) -> Vec<Value> {
    use airc_node::introduction::{RecipientRequest, Response, ResponseStatus};
    use airc_proto::{
        Signed,
        introduction::{Link, Request},
    };
    let paths = Paths::at(&party.dir);
    let keys = Keys::load(&paths, None).unwrap();
    let mut node = Node::new(
        Registry::default(),
        endpoint_of(&keys.endpoint),
        TransportKind::Iroh,
        Box::new(OsEntropy),
    );
    let now = tokens::now_ms();
    let actor = node
        .add_identity(keys.identity, keys.kem, &[], now)
        .unwrap();
    let alice = Keys::load(&Paths::at(&alice.dir), None).unwrap();
    let suite = node.registry().get(actor.suite).unwrap();
    let introducer = suite.sig_public(&alice.identity).unwrap();
    let link = Link::First(suite.hash(&[b"private commitment"]));
    let (mut journal, _) = Journal::open(&paths).unwrap();
    let mut expected = Vec::new();
    for n in 0..=count {
        let expires_ms = if n == 0 { now + 1 } else { now + 600_000 };
        let request = Request {
            recipient: actor.clone(),
            introducer: introducer.clone(),
            nonce: [n + 1; 32],
            expires_ms,
            link: link.clone(),
            route_hints,
        };
        let signed = Signed::seal(&request, &alice.identity, node.registry()).unwrap();
        let handle = RecipientRequest::new(signed, &actor, node.registry()).unwrap();
        assert!(matches!(
            journal
                .respond_to_introduction(&mut node, &handle, Response::Receive, now)
                .unwrap()
                .unwrap(),
            ResponseStatus::Waiting
        ));
        if n > 0 {
            expected.push(json!({"request":tokens::hex(&handle.journal_key()),"introducer":tokens::identity(&introducer),"approved":false,"expires_ms":expires_ms}));
        }
    }
    expected.sort_by_key(|item| text(item, "request"));
    expected
}

#[test]
fn pending_requests_need_explicit_trust_for_each_local_approval() {
    let mut bob = Party::new("recipient");
    let alice = Party::new("introducer");
    let mut expected = requests(&bob, &alice, 4);
    let first = text(&expected[0], "request");
    let second = text(&expected[1], "request");
    let declined = text(&expected[2], "request");
    let last = text(&expected[3], "request");
    let who = text(&expected[0], "introducer");
    bob.start();
    let mut mcp = Mcp::start(&bob);
    let list = ["contact", "requests"];
    assert_eq!(bob.json(&list), json!({"requests":expected}));
    assert_eq!(
        mcp.call("introduction_requests", json!({})),
        bob.json(&list)
    );
    let (message, err, code) = bob.plain(&list, None);
    assert_eq!((err, code), (String::new(), 0));
    assert!(message.contains(&who) && message.contains("could substitute keys"));
    assert!(message.contains("cannot replace a reserved private identity"));
    let mut plain = String::new();
    for item in &expected {
        writeln!(
            plain,
            "{}\t{who}\t{}\tfalse",
            text(item, "request"),
            item["expires_ms"]
        )
        .unwrap();
    }
    assert_eq!(
        bob.plain(&["--plain", "contact", "requests"], None),
        (plain, String::new(), 0)
    );
    let group = bob.json(&["channel", "create", "work"]);
    let sub = mcp.call("create_sub", json!({"channel":group["channel"]}));
    let helper = text(&sub, "identity");
    let mut scoped = Mcp::start_helper(&bob, &helper);
    assert_eq!(
        scoped.fails("introduction_requests", json!({})),
        "sub_identity"
    );
    assert_eq!(scoped.close(), 0);
    assert_eq!(
        bob.error(&[
            "--as",
            &helper,
            "contact",
            "accept",
            &first,
            "--trust-introducer",
            &who
        ])
        .0,
        "sub_identity"
    );
    assert_ne!(bob.plain(&["contact", "accept", &first], None).2, 0);
    assert_eq!(
        bob.error(&["contact", "accept", &first, "--trust-introducer", &helper])
            .0,
        "invalid_argument"
    );
    assert_eq!(
        bob.error(&[
            "contact",
            "accept",
            &"00".repeat(48),
            "--trust-introducer",
            &who
        ])
        .0,
        "not_found"
    );
    assert_eq!(bob.json(&list), json!({"requests":expected}));
    let accept = ["contact", "accept", &first, "--trust-introducer", &who];
    assert_eq!(bob.json(&accept), json!({}));
    assert_eq!(mcp.close(), 0);
    bob.crash();
    bob.start();
    expected[0]["approved"] = json!(true);
    let recovered = bob.json(&list);
    assert_eq!(recovered, json!({"requests":expected}));
    let approved = text(&recovered["requests"][0], "request");
    // A saved decision cannot stand in for explicit trust on a retry or a second request.
    for request in [&approved, &second] {
        assert_ne!(bob.plain(&["contact", "accept", request], None).2, 0);
        assert_eq!(
            bob.error(&["contact", "accept", request, "--trust-introducer", &helper])
                .0,
            "invalid_argument"
        );
    }
    assert_eq!(bob.json(&list), recovered);
    assert_eq!(bob.json(&accept), json!({}));
    for _ in 0..2 {
        assert_eq!(bob.json(&["contact", "decline", &approved]), json!({}));
        assert_eq!(bob.json(&["contact", "decline", &declined]), json!({}));
        for request in [&declined, &approved] {
            assert_eq!(
                bob.error(&["contact", "dismiss", request]).0,
                "invalid_argument"
            );
        }
        assert_eq!(bob.json(&["contact", "dismiss", &second]), json!({}));
    }
    bob.stop();
    bob.start();
    assert_eq!(bob.json(&list), json!({"requests":&expected[3..]}));
    assert_eq!(bob.error(&accept).0, "invalid_argument");
    assert_eq!(
        bob.error(&["contact", "accept", &second, "--trust-introducer", &who])
            .0,
        "invalid_argument"
    );
    for _ in 0..2 {
        assert_eq!(bob.json(&["contact", "block-introducer", &last]), json!({}));
    }
    bob.stop();
    bob.start();
    assert_eq!(bob.json(&list), json!({"requests":[]}));
    assert_eq!(
        bob.plain(&list, None),
        (
            "No pending introductions on this page.\n".to_owned(),
            String::new(),
            0
        )
    );
    assert_eq!(bob.error(&accept).0, "invalid_argument");
    bob.stop();
}

#[test]
fn introduction_pages_continue_after_unrelated_rows_without_returning_their_keys() {
    let mut bob = Party::new("bob");
    let mut alice = Party::new("alice");
    let expected = requests(&bob, &alice, 1);
    let db = rusqlite::Connection::open(Paths::at(&bob.dir).journal()).unwrap();
    for n in 0..16_u8 {
        let mut key = [0; 48];
        key[47] = n;
        db.execute(
            "INSERT INTO private_state(key,value) VALUES (?1, X'01')",
            [&key[..]],
        )
        .unwrap();
    }
    drop(db);
    bob.start();
    alice.start();
    let page = bob.json(&["contact", "requests"]);
    let next = text(&page, "next");
    assert_eq!(page["requests"], json!([]));
    assert_ne!(next.len(), 96);
    let args = ["contact", "requests", "--after", &next];
    assert_eq!(alice.error(&args).0, "invalid_argument");
    assert_eq!(
        bob.error(&["contact", "requests", "--after", "00"]).0,
        "invalid_argument"
    );
    bob.stop();
    bob.start();
    let mut mcp = Mcp::start(&bob);
    assert_eq!(
        mcp.call("introduction_requests", json!({"after":next})),
        json!({"requests":expected})
    );
    assert_eq!(bob.json(&args), json!({"requests":expected}));
    assert_eq!(mcp.close(), 0);
    bob.stop();
    alice.stop();
}

fn participant(p: &Party) -> String {
    tokens::identity(&Keys::public(&Paths::at(&p.dir)).unwrap().identity)
}
fn trio() -> (Party, Party, Party) {
    let (alice, bob, _) = pair(("alice", "bob"));
    let mut charlie = Party::new("charlie");
    charlie.start();
    introduce_after(alice, bob, charlie)
}
/// Alice, who has a channel with Bob, invites Charlie to another and
/// introduces Charlie to Bob.
fn introduce_after(alice: Party, bob: Party, charlie: Party) -> (Party, Party, Party) {
    let other = alice.json(&["channel", "create", "other"]);
    invite_writer(&alice, &charlie, &text(&other, "channel"));
    alice.json(&[
        "contact",
        "introduce",
        &participant(&charlie),
        &participant(&bob),
    ]);
    (alice, bob, charlie)
}
fn pending(p: &Party, alice: &Party) -> String {
    let page = p.until(&["contact", "requests"], |v| {
        v["requests"][0]["approved"] == false
    });
    let row = &page["requests"][0];
    assert_eq!(row["introducer"], participant(alice));
    assert_eq!(row.as_object().unwrap().len(), 4);
    text(row, "request")
}
fn approve(p: &Party, alice: &Party, request: &str) {
    assert_ne!(
        p.plain(
            &[
                "contact",
                "accept",
                request,
                "--trust-introducer",
                &participant(p)
            ],
            None
        )
        .2,
        0
    );
    p.json(&[
        "contact",
        "accept",
        request,
        "--trust-introducer",
        &participant(alice),
    ]);
}
#[test]
fn live_exchange_needs_two_independent_trust_choices() {
    let (mut alice, bob, charlie) = trio();
    let first = pending(&charlie, &alice);
    // The reverse order names the same pair, so it reports the exchange
    // already open and starts nothing.
    let again = [
        "contact",
        "introduce",
        &participant(&bob),
        &participant(&charlie),
    ];
    let repeated = alice.json(&again);
    let outgoing = alice.json(&["contact", "introductions"])["outgoing"].clone();
    assert_eq!(outgoing.as_array().unwrap().len(), 1);
    assert_eq!(
        repeated,
        json!({"existing_until_ms": outgoing[0]["expires_ms"]})
    );
    let (shown, _, code) = alice.plain(&again, None);
    assert_eq!(code, 0);
    assert!(
        shown.starts_with("Already requested, so nothing new was sent. "),
        "{shown}"
    );
    assert_eq!(bob.json(&["contact", "requests"]), json!({"requests":[]}));
    approve(&charlie, &alice, &first);
    let second = pending(&bob, &alice);
    assert_eq!(
        charlie.json(&["contact", "introductions"])["handoffs"],
        json!([])
    );
    approve(&bob, &alice, &second);
    for (local, other) in [(&bob, &charlie), (&charlie, &bob)] {
        let page = local.until(&["contact", "introductions"], |v| {
            v["handoffs"][0]["contact"].is_string()
        });
        let keys = Keys::public(&Paths::at(&other.dir)).unwrap();
        assert_eq!(
            page["handoffs"][0]["contact"],
            tokens::contact(&keys.identity, &keys.kem, &[])
        );
    }
    let status = alice.until(&["contact", "introductions"], |v| {
        v["outgoing"][0]["status"] == "Delivered"
    });
    assert_eq!(status["handoffs"], json!([]));
    alice.crash();
    alice.start();
    assert_eq!(
        alice.json(&["contact", "introductions"])["outgoing"][0]["status"],
        "Delivered"
    );
    bob.json(&[
        "peer",
        "add",
        &text(&charlie.json(&["daemon", "status"]), "addr"),
    ]);
    let contact = text(
        &bob.json(&["contact", "introductions"])["handoffs"][0],
        "contact",
    );
    let dm = bob.json(&["message", "dm", &contact, "direct only"]);
    let channel = text(&dm, "channel");
    charlie.sees(&channel, &["direct only"]);
    charlie.json(&["message", "send", &channel, "received"]);
    bob.sees(&channel, &["direct only", "received"]);
    assert_eq!(
        alice.error(&["message", "read", &channel]).0,
        "unknown_channel"
    );
}

#[test]
fn live_exchange_refusal_ends_only_the_issued_leg_after_restart() {
    let (alice, bob, mut charlie) = trio();
    let first = pending(&charlie, &alice);
    charlie.json(&["contact", "decline", &first]);
    charlie.crash();
    charlie.start();
    // Restore the loopback route after losing the socket and invite's ephemeral hints.
    charlie.json(&[
        "peer",
        "add",
        &text(&alice.json(&["daemon", "status"]), "addr"),
    ]);
    alice.json(&[
        "peer",
        "add",
        &text(&charlie.json(&["daemon", "status"]), "addr"),
    ]);
    assert!(
        charlie
            .json(&["daemon", "status"])
            .get("signing_hold")
            .is_none()
    );
    assert_eq!(
        charlie.json(&["contact", "requests"]),
        json!({"requests":[]})
    );
    alice.until(&["contact", "introductions"], |v| {
        v["outgoing"][0]["status"] == "Declined"
    });
    assert_eq!(bob.json(&["contact", "requests"]), json!({"requests":[]}));
    assert_ne!(
        charlie
            .plain(
                &[
                    "contact",
                    "accept",
                    &first,
                    "--trust-introducer",
                    &participant(&alice)
                ],
                None
            )
            .2,
        0
    );
}

#[test]
fn live_exchange_first_private_identity_survives_install_and_hides_the_primary() {
    private_exchange(true);
}

#[test]
fn live_exchange_second_private_identity_survives_install_and_hides_the_primary() {
    private_exchange(false);
}

/// An owner-only private root and a passphrase file in it.
fn private_root() -> (tempfile::TempDir, String, String) {
    let temp = daemon_tempdir("airc-p-", &"a".repeat(32));
    let dir = temp.path();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let file = dir.join("pass");
    std::fs::write(&file, "private test passphrase").unwrap();
    let pass = file.to_str().unwrap().to_owned();
    let root = dir.to_str().unwrap().to_owned();
    (temp, root, pass)
}

fn private_exchange(private_first: bool) {
    let (alice, second, first) = trio();
    // Charlie chooses the private identity in either order.
    let (charlie, bob) = if private_first {
        (first, second)
    } else {
        (second, first)
    };
    if !private_first {
        approve(&bob, &alice, &pending(&bob, &alice));
    }
    let private_request = pending(&charlie, &alice);
    let (_temp, root, pass) = private_root();
    let (root, pass) = (root.as_str(), pass.as_str());
    let reserved = text(
        &charlie.json(&[
            "contact",
            "prepare-private",
            &private_request,
            "--root",
            root,
            "--private-passphrase-file",
            pass,
        ]),
        "value",
    );
    assert_ne!(reserved, participant(&charlie));
    if private_first {
        assert_eq!(bob.json(&["contact", "requests"]), json!({"requests":[]}));
    } else {
        assert_eq!(
            bob.json(&["contact", "introductions"])["handoffs"],
            json!([])
        );
    }
    assert_ne!(
        charlie
            .plain(
                &[
                    "contact",
                    "accept",
                    &private_request,
                    "--trust-introducer",
                    &participant(&alice)
                ],
                None
            )
            .2,
        0
    );
    let consent = charlie.json(&[
        "contact",
        "accept",
        &private_request,
        "--trust-introducer",
        &participant(&alice),
        "--private-root",
        root,
        "--private-passphrase-file",
        pass,
    ]);
    assert_eq!(consent["value"], reserved);
    if private_first {
        approve(&bob, &alice, &pending(&bob, &alice));
    }
    let received = bob.until(&["contact", "introductions"], |v| {
        v["handoffs"][0]["contact"].is_string()
    });
    let chosen = tokens::parse_contact(&text(&received["handoffs"][0], "contact")).unwrap();
    assert_eq!(tokens::identity(&chosen.identity), reserved);
    let ready = charlie.until(&["contact", "introductions"], |v| {
        v["handoffs"][0]["request"] == private_request
    });
    assert_eq!(ready["handoffs"][0], json!({"request":private_request}));
    let install = [
        "contact",
        "install-private",
        &private_request,
        "--root",
        root,
        "--private-passphrase-file",
        pass,
    ];
    let installed = charlie.json(&install);
    assert_eq!(installed, charlie.json(&install));
    let path = Paths::at(text(&installed, "value"));
    assert_eq!(
        tokens::identity(&Keys::public(&path).unwrap().identity),
        reserved
    );
    assert!(path.journal().is_file());

    // A completed private exchange suppresses the suggestion. It does not
    // establish that Bob knows the primary identity behind the reference.
    alice.until(&["contact", "introductions"], |v| {
        v["outgoing"][0]["status"] == "Delivered"
    });
    // Alice knows Bob's contact separately. The introduction gives
    // Alice no authority to create a DM from the exchanged contacts.
    let bob_contact = text(&bob.json(&["daemon", "status"]), "contact");
    let direct = text(
        &alice.json(&["message", "dm", &bob_contact, "Hello Bob"]),
        "channel",
    );
    let written = alice.json(&[
        "message",
        "send",
        &direct,
        "Ask @Charlie",
        "--mention",
        &participant(&charlie),
    ]);
    let revisions = bob.until(
        &["message", "revisions", &direct, &text(&written, "id")],
        |v| v["items"][0]["text"] == "Ask @Charlie",
    );
    assert_eq!(revisions["items"][0]["mentions"], json!([]));
    assert!(!revisions.to_string().contains(&reserved));
    assert!(!revisions.to_string().contains(&participant(&charlie)));
    assert!(
        alice
            .json(&["contact", "introductions"])
            .get("suggestion")
            .is_none()
    );
}

#[test]
fn live_exchange_withdrawal_closes_both_issued_legs() {
    let (alice, bob, charlie) = trio();
    let first = pending(&charlie, &alice);
    approve(&charlie, &alice, &first);
    let second = pending(&bob, &alice);
    charlie.json(&["contact", "decline", &first]);
    alice.until(&["contact", "introductions"], |v| {
        v["outgoing"][0]["status"] == "Withdrawn"
    });
    bob.until(&["contact", "requests"], |v| v["requests"] == json!([]));
    charlie.until(&["contact", "introductions"], |v| {
        v["outcomes"][0][1] == "Refusal confirmed (Closed)"
    });
    assert_ne!(
        bob.plain(
            &[
                "contact",
                "accept",
                &second,
                "--trust-introducer",
                &participant(&alice)
            ],
            None
        )
        .2,
        0
    );
    assert_eq!(
        bob.json(&["contact", "introductions"])["handoffs"],
        json!([])
    );
}

#[test]
fn live_exchange_detected_restore_invalidates_both_saved_approvals() {
    let (mut alice, bob, mut charlie) = trio();
    let first = pending(&charlie, &alice);
    approve(&charlie, &alice, &first);
    let second = pending(&bob, &alice);
    alice.stop();
    charlie.stop();
    approve(&bob, &alice, &second);
    alice.start_with(&["--restored"]);
    charlie.start_with(&["--restored"]);
    assert_eq!(
        alice.json(&["contact", "introductions"])["outgoing"][0]["status"],
        "Expired"
    );
    assert_eq!(
        charlie.json(&["contact", "requests"]),
        json!({"requests":[]})
    );
    assert_ne!(
        charlie
            .plain(
                &[
                    "contact",
                    "accept",
                    &first,
                    "--trust-introducer",
                    &participant(&alice)
                ],
                None
            )
            .2,
        0
    );
    for party in [&alice, &charlie, &bob] {
        assert_eq!(
            party.json(&["contact", "introductions"])["handoffs"],
            json!([])
        );
    }
}

#[test]
fn an_agent_needs_the_owner_and_the_exact_request_in_addition_to_trust() {
    let mut owner = Party::new("owner");
    let mut agent = Party::new("agent");
    let alice = Party::new("alice");
    let contact = text(&agent.json(&["identity", "show"]), "contact");
    let delegation = text(
        &owner.json(&["identity", "delegate", &contact, "--kind", "agent"]),
        "delegation",
    );
    agent.json(&["identity", "adopt", &delegation]);
    let pending = requests(&agent, &alice, 2);
    owner.start();
    agent.start();
    let first = text(&pending[0], "request");
    let second = text(&pending[1], "request");
    let trusted = participant(&alice);
    let who = participant(&agent);
    let evidence = text(&agent.json(&["contact", "evidence", &first]), "value");
    let permit = |identity: &str| {
        text(
            &owner.json(&[
                "contact",
                "permit",
                &evidence,
                "--agent",
                &who,
                "--contact",
                identity,
                "--trust-introducer",
                &trusted,
            ]),
            "value",
        )
    };
    let permission = permit(&who);
    let other = Party::new("unrelated");
    let wrong = permit(&participant(&other));
    let accept = |id: &str, proof: &str| {
        agent
            .plain(
                &[
                    "contact",
                    "accept",
                    id,
                    "--trust-introducer",
                    &trusted,
                    "--permission",
                    proof,
                ],
                None,
            )
            .2
    };
    assert_ne!(
        agent
            .plain(
                &["contact", "accept", &first, "--trust-introducer", &trusted],
                None
            )
            .2,
        0
    );
    assert_ne!(accept(&first, &wrong), 0);
    assert_ne!(accept(&second, &permission), 0);
    assert_eq!(accept(&first, &permission), 0);
    assert_eq!(
        agent.json(&["contact", "requests"])["requests"][0]["approved"],
        true
    );
}

#[test]
fn live_exchange_second_decline_never_releases_a_contact() {
    let (alice, bob, charlie) = trio();
    let first = pending(&charlie, &alice);
    approve(&charlie, &alice, &first);
    let second = pending(&bob, &alice);
    bob.json(&["contact", "decline", &second]);
    alice.until(&["contact", "introductions"], |v| {
        v["outgoing"][0]["status"] == "Declined"
    });
    charlie.until(&["contact", "requests"], |v| v["requests"] == json!([]));
    for party in [&bob, &charlie] {
        assert_eq!(
            party.json(&["contact", "introductions"])["handoffs"],
            json!([])
        );
    }
}

#[test]
// The earlier build chats with the current one in a shared group, which
// 0.5.0 supports only with 0.5 members, so this passes only from the
// v0.4.0 tag with the 0.3.0 executable.
#[ignore = "run from the v0.4.0 tag with AIRC_TEST_BEFORE_INTRODUCTIONS pointing at a compatible daemon without delivery frames"]
fn live_exchange_waits_for_both_capabilities_while_ordinary_chat_keeps_working() {
    let previous = std::path::PathBuf::from(
        std::env::var_os("AIRC_TEST_BEFORE_INTRODUCTIONS").expect("supply an earlier daemon"),
    );
    let (alice, charlie, ac) = pair(("alice", "charlie"));
    let mut bob = Party::new("bob");
    bob.start_daemon_using(&previous, &["--no-relay", "--loopback"]);
    let ab = text(&alice.json(&["channel", "create", "mixed"]), "channel");
    invite_writer(&alice, &bob, &ab);
    let start = [
        "contact",
        "introduce",
        &participant(&charlie),
        &participant(&bob),
    ];
    alice.json(&start);

    // Round trips on each route let multiple sync rounds pass. No
    // request should reach even the upgraded first recipient.
    for (peer, channel) in [(&bob, &ab), (&charlie, &ac)] {
        peer.json(&["message", "send", channel, "hello"]);
        alice.sees(channel, &["hello"]);
        alice.json(&["message", "send", channel, "still working"]);
        peer.sees(channel, &["hello", "still working"]);
    }
    assert_eq!(
        charlie.json(&["contact", "requests"]),
        json!({"requests":[]})
    );
    // 0.3.0 predates the request list. Later builds could list requests
    // before they could receive them over the network.
    let list =
        airc_api::api::Request::IntroductionRequests(airc_api::api::op::IntroductionRequests {
            after: None,
        });
    match bob.call_result(&list) {
        Ok(page) => assert_eq!(page, json!({"requests":[]})),
        Err(error) => assert!(
            error.unknown_operation(list.operation().as_str()),
            "{error}"
        ),
    }
    assert_eq!(
        alice.json(&["contact", "introductions"])["outgoing"][0]["status"],
        "Waiting for first participant"
    );

    bob.restart();
    bob.json(&[
        "peer",
        "add",
        &text(&alice.json(&["daemon", "status"]), "addr"),
    ]);
    bob.sees(&ab, &["hello", "still working"]);
    let request = pending(&charlie, &alice);
    assert_eq!(bob.json(&["contact", "requests"]), json!({"requests":[]}));
    approve(&charlie, &alice, &request);
    approve(&bob, &alice, &pending(&bob, &alice));
    alice.until(&["contact", "introductions"], |v| {
        v["outgoing"][0]["status"] == "Delivered"
    });
}

/// A relay URL that a contact can carry. Nothing listens there: the
/// participants reach each other over loopback.
const RELAY: &str = "https://relay.invalid";

/// Alice introduces Charlie to Bob, both on `relays` (`--relay RELAY`, else
/// `--no-relay`) over loopback, once routes are established, so that the
/// exchange allows route hints. Charlie consents to share route hints with
/// the private identity when `private` and Bob does not.
fn route_hint_exchange(relays: bool, private: bool) {
    let options: &[&str] = if relays {
        &["--relay", RELAY, "--loopback"]
    } else {
        &["--no-relay", "--loopback"]
    };
    let hints = if relays { json!([RELAY]) } else { Value::Null };
    let mut alice = Party::new("alice");
    let mut bob = Party::new("bob");
    let mut charlie = Party::new("charlie");
    alice.start();
    bob.start_daemon(options);
    charlie.start_daemon(options);
    let work = alice.json(&["channel", "create", "work"]);
    invite_writer(&alice, &bob, &text(&work, "channel"));
    let (alice, bob, charlie) = introduce_after(alice, bob, charlie);
    // The first exchange was fixed before Alice may have learned that both
    // support route hints. A request reaches Charlie only after both
    // advertised, so the exchange started after the refusal allows them.
    let first = charlie.until(&["contact", "requests"], |v| {
        v["requests"][0]["approved"] == false
    });
    let refused = text(&first["requests"][0], "request");
    charlie.json(&["contact", "decline", &refused]);
    alice.until(&["contact", "introductions"], |v| {
        v["outgoing"][0]["status"] == "Declined"
    });
    let pair = [participant(&charlie), participant(&bob)];
    alice.json(&["contact", "introduce", &pair[0], &pair[1]]);
    let request = charlie.until(&["contact", "requests"], |v| {
        v["requests"][0]["approved"] == false && v["requests"][0]["request"] != refused
    });
    let row = &request["requests"][0];
    assert_eq!(row["route_hints"], hints);
    let id = text(row, "request");
    let mut mcp = Mcp::start(&charlie);
    assert_eq!(mcp.call("introduction_requests", json!({})), request);
    assert_eq!(mcp.close(), 0);
    let (shown, _, _) = charlie.plain(&["contact", "requests"], None);
    let (plain, _, _) = charlie.plain(&["--plain", "contact", "requests"], None);
    if relays {
        assert!(shown.contains(&format!("--share-route-hints would share {RELAY}")));
        assert!(shown.contains("a relay shared with the primary identity can link the two"));
        assert!(plain.ends_with(&format!("\tfalse\t{RELAY}\n")), "{plain}");
    } else {
        assert!(!shown.contains("--share-route-hints"));
        assert!(plain.ends_with("\tfalse\n"), "{plain}");
    }
    let trust = participant(&alice);
    let mut accept = vec![
        "contact",
        "accept",
        &id,
        "--trust-introducer",
        &trust,
        "--share-route-hints",
    ];
    let (_temp, root, pass) = private_root();
    if private {
        accept.extend(["--private-root", &root, "--private-passphrase-file", &pass]);
    }
    charlie.json(&accept);
    // An approval lists nothing to share: consent was given or refused.
    let approved = charlie.json(&["contact", "requests"]);
    assert_eq!(approved["requests"][0]["approved"], true);
    assert!(approved["requests"][0].get("route_hints").is_none());
    let second = bob.until(&["contact", "requests"], |v| {
        v["requests"][0]["approved"] == false
    });
    assert_eq!(second["requests"][0]["route_hints"], hints);
    let second = text(&second["requests"][0], "request");
    bob.json(&["contact", "accept", &second, "--trust-introducer", &trust]);
    let received = bob.until(&["contact", "introductions"], |v| {
        v["handoffs"][0]["contact"].is_string()
    });
    assert_eq!(received["handoffs"][0]["route_hints"], hints);
    let (listed, _, _) = bob.plain(&["contact", "introductions"], None);
    if relays {
        assert!(listed.contains(&format!("\t{RELAY}")), "{listed}");
    }
    // Bob did not consent: Charlie's handoff carries no route hints.
    let delivered = charlie.until(&["contact", "introductions"], |v| {
        v["handoffs"][0]["request"] == id
    });
    assert!(delivered["handoffs"][0].get("route_hints").is_none());
}

#[test]
fn live_exchange_shares_configured_relays_only_by_consent() {
    route_hint_exchange(true, false);
}

#[test]
fn live_exchange_shares_configured_relays_of_a_private_identity_by_consent() {
    route_hint_exchange(true, true);
}

#[test]
fn live_exchange_without_relays_has_no_route_hints_to_share() {
    route_hint_exchange(false, false);
}

#[test]
fn route_hints_follow_the_request_version_and_are_refused_for_an_agent() {
    let mut owner = Party::new("owner");
    let mut agent = Party::new("agent");
    let mut bob = Party::new("bob");
    let alice = Party::new("alice");
    let contact = text(&agent.json(&["identity", "show"]), "contact");
    let delegation = text(
        &owner.json(&["identity", "delegate", &contact, "--kind", "agent"]),
        "delegation",
    );
    agent.json(&["identity", "adopt", &delegation]);
    let staged = requests_allowing(&agent, &alice, 1, true);
    let mut version_2 = requests_allowing(&bob, &alice, 1, true);
    let version_1 = requests(&bob, &alice, 1);
    owner.start();
    let relay = ["--relay", RELAY, "--loopback"];
    agent.start_daemon(&relay);
    bob.start_daemon(&relay);
    // Bob's listing names what consent would share, only under version 2.
    version_2[0]["route_hints"] = json!([RELAY]);
    let mut listed = [version_2, version_1].concat();
    listed.sort_by_key(|item| text(item, "request"));
    assert_eq!(
        bob.json(&["contact", "requests"]),
        json!({"requests":listed})
    );
    // An agent shares none: its owner's permission does not cover them.
    assert_eq!(
        agent.json(&["contact", "requests"]),
        json!({"requests":staged})
    );
    let request = text(&staged[0], "request");
    let accept = [
        "contact",
        "accept",
        &request,
        "--trust-introducer",
        &participant(&alice),
        "--share-route-hints",
    ];
    assert_eq!(
        agent.plain(&accept, None),
        (
            String::new(),
            "airc: an agent cannot share route hints: its owner's permission does not cover them\n"
                .to_owned(),
            1
        )
    );
    assert_eq!(agent.error(&accept).0, "invalid_argument");
    let (_temp, root, pass) = private_root();
    let private = [
        &accept[..],
        &["--private-root", &root, "--private-passphrase-file", &pass],
    ]
    .concat();
    assert_eq!(agent.error(&private).0, "invalid_argument");
    // No private identity was reserved: the root holds only the passphrase.
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 1);
    assert_eq!(
        agent.json(&["contact", "requests"]),
        json!({"requests":staged})
    );
}
