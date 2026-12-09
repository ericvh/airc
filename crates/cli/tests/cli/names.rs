//! Advertised names: in contact tokens, invitations, and the name
//! advertisement frame, and the precedence of cards.

use std::fs;
use std::time::Duration;

use airc_api::text;
use airc_api::text::{parse_peer_addr, peer_addr};
use airc_crypto::suites::Classic;
use airc_crypto::{OsEntropy, Registry};
use airc_net::iroh::Transport;
use airc_net::{Config, Relays};
use airc_proto::{NameAdvertisement, SignedName};
use serde_json::json;

use crate::common::*;

fn set_name(party: &Party, name: &str) {
    party.json(&["profile", "set", "--name", name]);
}

#[test]
fn daemons_that_advertise_show_each_other_s_names_and_one_that_does_not_shows_none() {
    let mut alice = Party::new("names-alice");
    let mut bob = Party::new("names-bob");
    let mut carol = Party::new("names-carol");
    // Bob enables it in daemon.yaml, Alice with the option.
    fs::write(
        bob.dir.join("daemon.yaml"),
        "version: 2\nadvertise_name: true\n",
    )
    .unwrap();
    alice.start_with(&["--advertise-name"]);
    bob.start();
    carol.start();
    set_name(&alice, "Alice");
    set_name(&bob, "Bob");
    set_name(&carol, "Carol");
    let a = alice.json(&["daemon", "status"]);
    let b = bob.json(&["daemon", "status"]);
    let c = carol.json(&["daemon", "status"]);
    let (a_end, b_end, c_end) = (
        text(&a, "endpoint"),
        text(&b, "endpoint"),
        text(&c, "endpoint"),
    );

    // No channel is shared: Bob connects to both.
    bob.json(&["peer", "add", &text(&a, "addr")]);
    bob.json(&["peer", "add", &text(&c, "addr")]);
    let seen = peer_entry(&bob, &a_end, |peer| peer["name"].is_string());
    assert_eq!(
        (&seen["name"], &seen["name_source"], &seen["identity"]),
        (&json!("Alice"), &json!("advertised"), &a["identity"])
    );
    let seen = peer_entry(&alice, &b_end, |peer| peer["name"].is_string());
    assert_eq!(
        (&seen["name"], &seen["name_source"], &seen["identity"]),
        (&json!("Bob"), &json!("advertised"), &b["identity"])
    );
    // Carol does not advertise; Carol sees Bob's name.
    peer_entry(&carol, &b_end, |peer| peer["name"] == "Bob");
    let unnamed = peer_entry(&bob, &c_end, |peer| peer["connected"] == true);
    for key in ["name", "name_source", "identity"] {
        assert!(unnamed.get(key).is_none(), "{unnamed}");
    }

    // Text output prints the name beside the identity; plain adds columns.
    let short = text::short(a["identity"].as_str().unwrap()).to_owned();
    bob.assert(&["peer", "list"], None)
        .success()
        .stdout(predicates::str::contains(format!(
            "Alice (advertised by {short})"
        )))
        .stderr("");
    let (out, err, code) = bob.plain(&["--plain", "peer", "list"], None);
    assert_eq!((err.as_str(), code), ("", 0));
    let row: Vec<&str> = out
        .lines()
        .find(|line| line.starts_with(&a_end))
        .unwrap()
        .split('\t')
        .collect();
    assert_eq!(
        (row.len(), row[4], row[5], row[6]),
        (7, text(&a, "identity").as_str(), "Alice", "advertised")
    );
    let row: Vec<&str> = out
        .lines()
        .find(|line| line.starts_with(&c_end))
        .unwrap()
        .split('\t')
        .collect();
    assert_eq!((row[4], row[5], row[6]), ("-", "-", "-"));

    // A rename reaches the peer through the next frame.
    set_name(&alice, "Alice L.");
    peer_entry(&bob, &a_end, |peer| peer["name"] == "Alice L.");

    // Once a channel is shared, Alice's card there takes precedence.
    let created = alice.json(&["channel", "create", "names"]);
    let channel = text(&created, "channel");
    invite_writer(&alice, &bob, &channel);
    bob.until(&["card", "list", &channel], |r| {
        r["cards"]
            .as_array()
            .unwrap()
            .iter()
            .any(|card| card["display_name"] == "Alice L.")
    });
    alice.json(&["card", "set", &channel, "--name", "Alice in names"]);
    let seen = peer_entry(&bob, &a_end, |peer| peer["name"] == "Alice in names");
    assert_eq!(
        (&seen["name_source"], &seen["identity"]),
        (&json!("card"), &a["identity"])
    );
    bob.assert(&["peer", "list"], None)
        .success()
        .stdout(predicates::str::contains(format!(
            "Alice in names (card of {short})"
        )))
        .stderr("");
}

#[test]
fn tokens_carry_the_profile_name_unless_asked_not_to() {
    let (alice, bob, channel) = pair(("token-alice", "token-bob"));
    let me = text(&alice.json(&["daemon", "status"]), "identity");

    // Without a profile name, tokens carry none.
    let shown = alice.json(&["identity", "show"]);
    assert!(shown.get("name").is_none(), "{shown}");
    assert_eq!(
        text::parse_contact(&text(&shown, "contact")).unwrap().name,
        None
    );

    set_name(&alice, "Alice");
    let status = alice.json(&["daemon", "status"]);
    assert_eq!(
        (&status["name"], &status["name_source"]),
        (&json!("Alice"), &json!("card"))
    );
    let unnamed_contact = text(&status, "unnamed_contact");
    assert_eq!(text::parse_contact(&unnamed_contact).unwrap().name, None);
    let shown = alice.json(&["identity", "show"]);
    assert_eq!(
        (&shown["name"], &shown["name_source"], &shown["contact"]),
        (&json!("Alice"), &json!("card"), &status["contact"])
    );
    let contact = text::parse_contact(&text(&shown, "contact")).unwrap();
    let name = contact.name.clone().unwrap();
    assert_eq!(
        (name.name.as_str(), name.identity.to_string()),
        ("Alice", me.clone())
    );
    // The same token on each call while the profile name stays.
    assert_eq!(
        alice.json(&["identity", "show"])["contact"],
        shown["contact"]
    );
    let out = alice.run(&["identity", "show"]);
    let out = String::from_utf8(out.stdout).unwrap();
    assert!(
        out.starts_with(&format!("Identity: {me}  Alice\n")),
        "{out}"
    );
    let out = alice.run(&["daemon", "status"]);
    let out = String::from_utf8(out.stdout).unwrap();
    assert!(
        out.starts_with(&format!("Identity:  {me}  Alice\n")),
        "{out}"
    );

    // --no-name prints the version 1 token.
    let unnamed = alice.json(&["identity", "show", "--no-name"]);
    assert!(unnamed.get("name").is_none(), "{unnamed}");
    let v1 = text::contact(&contact.identity, &contact.kem, &contact.chain);
    assert_eq!(unnamed["contact"], v1.as_str());
    assert_eq!(unnamed_contact, v1);

    // An admin's delegation of a named contact shows the token's name.
    let delegated = bob.json(&[
        "identity",
        "delegate",
        &text(&shown, "contact"),
        "--kind",
        "agent",
    ]);
    assert_eq!(
        (&delegated["name"], &delegated["name_source"]),
        (&json!("Alice"), &json!("token"))
    );

    // Invitations: version 3 with the name, version 2 with --no-name.
    let invite = alice.json(&["channel", "invite", &channel]);
    let parsed = text::parse_invite(&text(&invite, "invite")).unwrap();
    assert_eq!(parsed.name.as_ref().map(|n| n.name.as_str()), Some("Alice"));
    assert!(parsed.peer_auth.is_some());
    let unnamed = alice.json(&["channel", "invite", &channel, "--no-name"]);
    let parsed = text::parse_invite(&text(&unnamed, "invite")).unwrap();
    assert_eq!(parsed.name, None);
    assert!(parsed.peer_auth.is_some());
    let (out, err, code) = alice.plain(&["channel", "invite", &channel, "--no-name"], None);
    assert_eq!((err.as_str(), code), ("", 0));
    assert_eq!(text::parse_invite(out.trim_end()).unwrap().name, None);

    // The holder of a named invitation sees who invited it.
    let carol = {
        let mut carol = Party::new("token-carol");
        carol.start();
        carol
    };
    carol
        .assert(&["channel", "join", &text(&invite, "invite")], None)
        .success()
        .stdout(predicates::str::contains(format!(
            "invited by Alice (in a token of {})",
            text::short(&me)
        )));
}

#[test]
fn a_sub_identity_s_card_name_stays_in_its_channel() {
    let mut alice = Party::new("sub-name-alice");
    let mut bob = Party::new("sub-name-bob");
    let mut carol = Party::new("sub-name-carol");
    alice.start_with(&["--advertise-name"]);
    bob.start();
    carol.start();
    set_name(&alice, "Alice");
    let channel = text(&alice.json(&["channel", "create", "work"]), "channel");
    invite_writer(&alice, &bob, &channel);
    let a = alice.json(&["daemon", "status"]);
    let a_end = text(&a, "endpoint");
    let helper = text(&alice.json(&["sub", "create", "work"]), "identity");
    alice.json(&["--as", &helper, "card", "set", &channel, "--name", "Helper"]);

    // Members read it in the channel.
    bob.until(&["card", "list", &channel], |r| {
        r["cards"]
            .as_array()
            .unwrap()
            .iter()
            .any(|card| card["identity"] == helper.as_str() && card["display_name"] == "Helper")
    });

    // No token or frame of the daemon carries it.
    let status = alice.json(&["--as", &helper, "daemon", "status"]);
    assert!(status.get("name").is_none(), "{status}");
    assert_eq!(
        text::parse_contact(&text(&status, "contact")).unwrap().name,
        None
    );
    let invite = alice.json(&["channel", "invite", &channel]);
    let name = text::parse_invite(&text(&invite, "invite"))
        .unwrap()
        .name
        .unwrap();
    assert_eq!(
        (name.name.as_str(), name.identity.to_string()),
        ("Alice", text(&a, "identity"))
    );
    let contact = text::parse_contact(&text(&a, "contact"))
        .unwrap()
        .name
        .unwrap();
    assert_eq!(contact.name, "Alice");

    // A member's peer entry for the daemon's endpoint takes the primary
    // identity's card, never the helper's, although the helper binds the
    // same endpoint.
    let seen = peer_entry(&bob, &a_end, |peer| peer["name_source"] == "card");
    assert_eq!(
        (&seen["identity"], &seen["name"], &seen["name_source"]),
        (&a["identity"], &json!("Alice"), &json!("card"))
    );

    // Carol shares no channel: she sees the advertised primary name only.
    carol.json(&["peer", "add", &text(&a, "addr")]);
    let seen = peer_entry(&carol, &a_end, |peer| peer["name"].is_string());
    assert_eq!(
        (&seen["identity"], &seen["name"], &seen["name_source"]),
        (&a["identity"], &json!("Alice"), &json!("advertised"))
    );
    for args in [&["peer", "list"][..], &["--json", "peer", "list"]] {
        let out = String::from_utf8(carol.run(args).stdout).unwrap();
        assert!(!out.contains("Helper") && !out.contains(&helper), "{out}");
    }
    let out = String::from_utf8(bob.run(&["--json", "peer", "list"]).stdout).unwrap();
    assert!(!out.contains("Helper"), "{out}");
}

/// The change counter of `party`'s daemon, or the counter once it moved
/// past `after` within `wait` seconds.
fn generation(party: &Party, after: Option<u64>, wait: u64) -> u64 {
    let mut args = vec!["daemon".to_owned(), "changes".to_owned()];
    if let Some(after) = after {
        args.extend(["--after".into(), after.to_string()]);
        args.extend(["--wait".into(), wait.to_string()]);
    }
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    party.json(&args)["generation"].as_u64().unwrap()
}

#[test]
fn a_name_frame_arriving_and_expiring_moves_the_change_counter() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let mut party = Party::new("names-changes");
    party.start();
    let status = party.json(&["daemon", "status"]);
    let daemon_addr = parse_peer_addr(&text(&status, "addr")).unwrap();
    let peer = runtime
        .block_on(Transport::bind(Config {
            relays: Relays::Disabled,
            loopback: true,
            ..Config::default()
        }))
        .unwrap();
    peer.add_peer(&daemon_addr).unwrap();
    let endpoint = peer.addr().peer;
    let added = party.json(&["peer", "add", &peer_addr(&peer.addr())]);
    let peer_id = text(&added, "peer");
    let registry = Registry::default();
    let suite = registry.get(Classic::ID).unwrap();
    let (secret, identity) = suite.sig_keygen(&mut OsEntropy).unwrap();
    let frame = NameAdvertisement {
        endpoint: endpoint.0.clone(),
        name: SignedName::sign(&secret, &identity, "Raw", 1, Some(&endpoint.0), &registry).unwrap(),
    }
    .to_bytes()
    .unwrap();
    // The connection settles before the counter is read.
    std::thread::sleep(Duration::from_secs(2));
    let before = generation(&party, None, 0);
    let sent = std::time::Instant::now();
    runtime.block_on(async {
        tokio::time::timeout(
            Duration::from_secs(10),
            peer.send(&daemon_addr.peer, &frame),
        )
        .await
        .unwrap()
        .unwrap();
    });
    let after = generation(&party, Some(before), 10);
    assert!(after > before);
    peer_entry(&party, &peer_id, |peer| peer["name"] == "Raw");

    // The name expires 60 seconds after its last frame, and the counter
    // moves then.
    let named = |party: &Party| {
        items(&party.json(&["peer", "list"]), "peers")
            .iter()
            .any(|entry| entry["peer"] == peer_id.as_str() && entry["name"] == "Raw")
    };
    std::thread::sleep(Duration::from_secs(50).saturating_sub(sent.elapsed()));
    let mut seen = generation(&party, None, 0);
    assert!(named(&party));
    loop {
        assert!(
            sent.elapsed() < Duration::from_secs(100),
            "the counter stays at {seen} after the name expired"
        );
        let next = generation(&party, Some(seen), 20);
        if next == seen {
            continue;
        }
        seen = next;
        if !named(&party) {
            break;
        }
    }
}
