use crate::common::{Party, items, pair, text};
use airc_api::api::Request;
use serde_json::{Value, json};

#[test]
fn init_requires_a_passphrase_when_protected_and_selects_the_requested_suite() {
    for (suite, prefix) in [
        ("classic", "0001:"),
        ("post-quantum", "0002:"),
        ("hybrid", "0003:"),
    ] {
        let party = Party::uninitialized(suite);
        assert_eq!(
            party.error(&["--no-input", "init", "--protect"]),
            ("invalid_argument".to_owned(), 1)
        );
        assert!(!party.dir.join("keys.json").exists());
        let created = party.json(&["init", "--suite", suite]);
        let identity = text(&created, "identity");
        assert!(identity.starts_with(prefix), "{identity}");
        assert_eq!(party.json(&["identity", "show"])["identity"], identity);
        assert_eq!(
            party.error(&["init"]),
            ("already_initialized".to_owned(), 1)
        );
    }
}

#[test]
fn an_agent_acts_under_its_owners_delegation() {
    let owner = Party::new("owner");
    let mut agent = Party::new("agent");
    let stranger = Party::new("stranger");
    let mut admin = Party::new("admin");
    let own = owner.json(&["identity", "show"]);
    assert_eq!(
        (&own["owner"], &own["kind"]),
        (&own["identity"], &Value::Null)
    );

    // The owner signs offline; the agent adopts before its daemon starts.
    let agent_contact = text(&agent.json(&["identity", "show"]), "contact");
    let issued = owner.json(&[
        "identity",
        "delegate",
        &agent_contact,
        "--expires-days",
        "30",
    ]);
    assert!(issued["not_after_ms"].is_u64());
    let delegation = text(&issued, "delegation");
    // `--plain` prints the token alone.
    let (plain, _, exit) = owner.plain(&["--plain", "identity", "delegate", &agent_contact], None);
    assert_eq!(exit, 0);
    let token = plain.strip_suffix('\n').unwrap();
    assert!(!token.contains(char::is_whitespace), "{plain:?}");
    assert_eq!(
        token.split_once(':').unwrap().0,
        delegation.split_once(':').unwrap().0
    );
    let adopted = agent.json(&["identity", "adopt", &delegation]);
    assert_eq!(
        (&adopted["owner"], &adopted["kind"]),
        (&own["identity"], &"agent".into())
    );
    assert_eq!(adopted["daemon_reloaded"], false);
    // A delegation is for one identity.
    assert_eq!(
        stranger.error(&["identity", "adopt", &delegation]),
        ("delegation".into(), 1)
    );
    assert_eq!(
        owner
            .error(&[
                "identity",
                "delegate",
                &agent_contact,
                "--expires-days",
                "0"
            ])
            .0,
        "delegation"
    );

    agent.start();
    admin.start();
    let status = agent.json(&["daemon", "status"]);
    assert_eq!(
        (&status["owner"], &status["kind"]),
        (&own["identity"], &"agent".into())
    );
    let channel = text(&admin.json(&["channel", "create", "ops"]), "channel");
    admin.json(&["channel", "grant", &channel, &text(&status, "contact")]);
    let members = admin.json(&["channel", "members", &channel]);
    let member = members["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["identity"] == status["identity"])
        .unwrap();
    assert_eq!(
        (&member["owner"], &member["kind"]),
        (&own["identity"], &"agent".into())
    );

    // A contact that presents another identity's chain is refused.
    let theirs =
        airc_api::text::parse_contact(&text(&stranger.json(&["identity", "show"]), "contact"))
            .unwrap();
    let chain = airc_api::text::parse_delegation(&delegation).unwrap();
    let forged = airc_api::text::contact(&theirs.identity, &theirs.kem, &chain);
    assert_eq!(
        admin.error(&["channel", "grant", &channel, &forged]),
        ("delegation".into(), 1)
    );

    // A running daemon takes up a new delegation at once.
    let renewed = text(
        &owner.json(&["identity", "delegate", &agent_contact, "--kind", "human"]),
        "delegation",
    );
    assert_eq!(
        agent.json(&["identity", "adopt", &renewed])["daemon_reloaded"],
        true
    );
    assert_eq!(agent.json(&["daemon", "status"])["kind"], "human");
    agent.stop();
    admin.stop();
}

#[test]
fn protected_keys_need_their_passphrase() {
    let mut party = Party::new("locked");
    let plain = party.json(&["identity", "show"]);
    let dir = party.dir.clone();
    let file = |name: &str, content: &str| {
        let path = dir.join(name);
        std::fs::write(&path, content).unwrap();
        path.to_str().unwrap().to_owned()
    };
    let (good, bad) = (file("pass", "correct horse\n"), file("bad", "wrong\n"));
    let secret_before = std::fs::read_to_string(dir.join("keys.json")).unwrap();
    assert!(secret_before.contains("\"secrets\""));

    assert_eq!(
        party.json(&["identity", "protect", "--new-passphrase-file", &good])["protected"],
        true
    );
    let stored = std::fs::read_to_string(dir.join("keys.json")).unwrap();
    assert!(!stored.contains("\"secrets\"") && stored.contains("\"sealed\""));
    // Public information needs no passphrase.
    assert_eq!(
        party.json(&["identity", "show"])["contact"],
        plain["contact"]
    );

    // Without a terminal there is no prompt: the command fails at once.
    assert_eq!(
        party.error(&["daemon", "run", "--no-relay"]),
        ("keys_locked".into(), 1)
    );
    assert_eq!(
        party.error(&["--passphrase-file", &bad, "daemon", "run", "--no-relay"]),
        ("wrong_passphrase".into(), 1)
    );
    let contact = text(&plain, "contact");
    assert_eq!(
        party.error(&["identity", "delegate", &contact]).0,
        "keys_locked"
    );

    // With the passphrase the daemon runs as the same identity.
    party.start_with(&["--passphrase-file", &good]);
    assert_eq!(
        party.json(&["daemon", "status"])["identity"],
        plain["identity"]
    );
    party.stop();

    assert_eq!(
        party.json(&["--passphrase-file", &good, "identity", "unprotect"])["protected"],
        false
    );
    party.start();
    party.stop();
}

#[test]
fn sub_identities_act_in_one_channel_and_survive_a_restart() {
    let (mut alice, mut bob, channel) = pair(("sub-a", "sub-b"));
    alice.json(&["message", "send", &channel, "before the helper"]);
    let me = text(&alice.json(&["daemon", "status"]), "identity");

    // Nothing yet.
    assert_eq!(alice.json(&["sub", "list"])["subs"], json!([]));
    let (out, _, exit) = alice.plain(&["--plain", "sub", "list"], None);
    assert_eq!((out.as_str(), exit), ("", 0));
    let (out, _, _) = alice.plain(&["sub", "list"], None);
    assert!(out.starts_with("No sub-identities"), "{out}");

    // Creation, and a retry with the same key.
    let key = "000000000000000000000000000000a1";
    let create = ["sub", "create", "work", "--subscribe", "*", "--idem", key];
    let made = alice.json(&create);
    let helper = text(&made, "identity");
    assert_eq!(made["channel"], channel);
    assert_eq!(made["issuer"], me);
    assert_eq!(made["member"], true);
    let remaining = made["remaining_ms"].as_u64().unwrap();
    assert!((3_500_000..=3_600_000).contains(&remaining), "{remaining}");
    assert_eq!(alice.json(&create)["identity"], helper);
    assert_eq!(items(&alice.json(&["sub", "list"]), "subs").len(), 1);
    let (out, _, _) = alice.plain(&["--plain", "sub", "list"], None);
    let row: Vec<&str> = out.trim_end().split('\t').collect();
    assert_eq!(
        (row.len(), row[0], row[1], row[5]),
        (6, helper.as_str(), channel.as_str(), "yes")
    );
    let (out, _, _) = alice.plain(&["sub", "list"], None);
    assert!(out.contains(&helper) && out.contains("until"), "{out}");

    // The members list names the issuer and the end.
    let members = alice.json(&["channel", "members", &channel]);
    let row = items(&members, "members")
        .into_iter()
        .find(|m| m["identity"] == helper.as_str())
        .unwrap();
    assert_eq!(
        (&row["issuer"], &row["role"], &row["history"]),
        (&json!(me), &json!("writer"), &json!("new"))
    );
    assert_eq!(row["expires_ms"], made["expires_ms"]);

    // The helper acts under its own identity, and reads from its admission.
    let status = alice.json(&["--as", &helper, "daemon", "status"]);
    assert_eq!(status["identity"], helper);
    assert_eq!(status["sub"]["issuer"], me);
    let (out, _, _) = alice.plain(&["--as", &helper, "daemon", "status"], None);
    assert!(
        out.contains("Sub of:") && out.contains("unless renewed"),
        "{out}"
    );
    alice.json(&[
        "--as",
        &helper,
        "message",
        "send",
        &channel,
        "from the helper",
    ]);
    bob.sees(&channel, &["before the helper", "from the helper"]);
    let read = bob.json(&["message", "read", &channel]);
    let last = items(&read, "items").pop().unwrap();
    assert_eq!(last["author"], helper);
    let seen = alice.json(&["--as", &helper, "message", "read", &channel, "--ack"]);
    let texts: Vec<Value> = items(&seen, "items")
        .iter()
        .filter(|m| m["kind"] == "chat")
        .map(|m| m["text"].clone())
        .collect();
    assert_eq!(texts, [json!("from the helper")]);

    // What a sub-identity may not do, and identities the daemon lacks.
    for refused in [
        vec!["sub", "create", "work"],
        vec!["channel", "create", "other"],
        vec!["channel", "invite", "work"],
        vec!["daemon", "stop"],
    ] {
        let mut args = vec!["--as", helper.as_str()];
        args.extend(refused);
        assert_eq!(alice.error(&args), ("sub_identity".into(), 1), "{args:?}");
    }
    let other = text(&bob.json(&["daemon", "status"]), "identity");
    assert_eq!(
        alice.error(&["--as", &other, "daemon", "status"]),
        ("unknown_identity".into(), 1)
    );
    assert_eq!(
        alice.error(&["--as", "nonsense", "daemon", "status"]),
        ("unknown_identity".into(), 1)
    );
    assert_eq!(
        alice.error(&["sub", "create", "work", "--role", "writer", "--ttl", "7200"]),
        ("sub_limit".into(), 1)
    );
    assert_eq!(
        bob.error(&["sub", "renew", "work", &helper]),
        ("not_found".into(), 1)
    );
    assert_eq!(
        alice.error(&["sub", "create", "nowhere"]),
        ("unknown_channel".into(), 1)
    );

    // Keys and read position survive a restart.
    alice.stop();
    alice.start();
    // The restarted daemon listens on a new port.
    let addr = text(&bob.json(&["daemon", "status"]), "addr");
    alice.json(&["peer", "add", &addr]);
    let listed = alice.json(&["sub", "list"]);
    assert_eq!(listed["subs"][0]["identity"], helper);
    assert_eq!(listed["subs"][0]["member"], true);
    let again = alice.json(&["--as", &helper, "message", "read", &channel]);
    assert_eq!(again["items"], json!([]));
    alice.json(&[
        "--as",
        &helper,
        "message",
        "send",
        &channel,
        "after the restart",
    ]);
    bob.sees(
        &channel,
        &["before the helper", "from the helper", "after the restart"],
    );

    // A renewal moves the end, and a retry moves it no further.
    let key = "000000000000000000000000000000a2";
    std::thread::sleep(std::time::Duration::from_millis(20));
    let renew = ["sub", "renew", "work", &helper, "--idem", key];
    let renewed = alice.json(&renew);
    assert!(renewed["expires_ms"].as_u64() > made["expires_ms"].as_u64());
    assert_eq!(alice.json(&renew)["expires_ms"], renewed["expires_ms"]);
    let (out, _, _) = alice.plain(&["--plain", "sub", "renew", "work", &helper], None);
    assert_eq!(out.trim_end(), helper);
    let (out, _, _) = alice.plain(&["sub", "renew", "work", &helper], None);
    assert!(out.starts_with("Renewed sub-identity"), "{out}");

    // Removal: the daemon forgets the keys.
    let key = "000000000000000000000000000000a3";
    let remove = ["sub", "remove", "work", &helper, "--idem", key];
    let removed = alice.json(&remove);
    assert_eq!(alice.json(&remove)["id"], removed["id"]);
    alice.until(&["sub", "list"], |r| r["subs"] == json!([]));
    assert_eq!(
        alice.error(&["--as", &helper, "daemon", "status"]),
        ("unknown_identity".into(), 1)
    );
    bob.until(&["channel", "members", &channel], |r| {
        r["members"].as_array().unwrap().len() == 2
    });

    // A channel that admits none.
    let closed = text(
        &alice.json(&["channel", "create", "closed", "--max-subs", "0"]),
        "channel",
    );
    assert_eq!(
        alice.error(&["sub", "create", &closed]),
        ("sub_limit".into(), 1)
    );
    let (out, _, _) = alice.plain(&["--plain", "sub", "create", "work"], None);
    assert!(out.starts_with("0001:") || out.contains(':'), "{out}");
    let (out, _, _) = alice.plain(&["sub", "create", "work"], None);
    assert!(
        out.starts_with("Created sub-identity") && out.contains("--as"),
        "{out}"
    );
    alice.stop();
    bob.stop();
}

#[test]
fn a_helper_expires_on_both_daemons_and_its_message_stays_readable() {
    let (mut alice, mut bob, channel) = pair(("expiry-a", "expiry-b"));
    let grant = alice.json(&["sub", "create", &channel, "--ttl", "10"]);
    let helper = text(&grant, "identity");
    let body = "sent before expiry";
    let sent = alice.json(&["--as", &helper, "message", "send", &channel, body]);
    let id = text(&sent, "id");

    let members = Request::ChannelMembers {
        channel: channel.clone(),
    };
    bob.until_rpc(&members, |result| {
        result["members"].as_array().unwrap().iter().any(|member| {
            member["identity"] == helper && member["expires_ms"] == grant["expires_ms"]
        })
    });

    bob.sees(&channel, &[body]);

    alice.until_rpc(&Request::SubList, |result| result["subs"] == json!([]));
    bob.until_rpc(&members, |result| {
        let current = result["members"].as_array().unwrap();
        current.len() == 2 && current.iter().all(|member| member["identity"] != helper)
    });
    let history = bob.json(&["message", "read", &channel, "--after", "0"]);
    let removal = format!("removed {helper}");
    let removed = items(&history, "items")
        .into_iter()
        .find(|entry| entry["kind"] == "membership" && entry["text"] == removal)
        .expect("the peer received the signed helper removal");
    assert_eq!(removed["author"], grant["issuer"]);
    let removed_ms = removed["timestamp_ms"].as_u64().unwrap();
    let expires_ms = grant["expires_ms"].as_u64().unwrap();
    assert!(removed_ms >= expires_ms, "{removed_ms} < {expires_ms}");
    assert_eq!(
        alice.error(&["--as", &helper, "message", "send", &channel, "too late"]),
        ("unknown_identity".into(), 1)
    );
    let retained = bob.json(&["message", "fetch", &channel, &id]);
    assert_eq!(retained["author"], helper);
    assert_eq!(retained["text"], body);

    alice.stop();
    alice.start();
    assert_eq!(alice.json(&["sub", "list"])["subs"], json!([]));
    assert_eq!(
        alice.error(&["--as", &helper, "daemon", "status"]),
        ("unknown_identity".into(), 1)
    );
    alice.stop();
    bob.stop();
}

#[test]
fn offline_admission_signature_binds_request_contact_and_expiry() {
    use airc_crypto::{Registry, suites::Classic};
    use airc_proto::ChannelId;

    let registry = Registry::default();
    let channel = airc_api::text::channel(&ChannelId::Group(
        registry
            .get(Classic::ID)
            .unwrap()
            .hash(&[b"admission test"]),
    ));
    let verifier = Party::uninitialized("public-verifier");
    let wrong = Party::new("wrong-signer");
    let now = airc_api::text::now_ms() / 1000;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("challenge.json");
    let path = file.to_str().unwrap();
    let sign = ["identity", "sign-admission", path];
    for suite in ["classic", "post-quantum", "hybrid"] {
        let requester = Party::uninitialized("requester");
        let contact = requester.json(&["init", "--suite", suite])["contact"].clone();
        let mut challenge = json!({"version":1,"host":"git.example","forge_project":2,"intake_project":3,
            "issue":4,"requester":5,"channel":channel,"contact":contact,"role":"reader","history":"new",
            "issued":now,"expires":now+900,"nonce":"12".repeat(32)});
        std::fs::write(&file, challenge.to_string()).unwrap();
        let signature = text(&requester.json(&sign), "signature");
        let verify = ["identity", "verify-admission", path, &signature];
        assert_eq!(verifier.json(&verify), json!({"verified":true}));
        assert_eq!(
            verifier.plain(
                &["--plain", "identity", "verify-admission", path, &signature],
                None
            ),
            ("verified\n".into(), String::new(), 0)
        );
        verifier
            .assert(&verify, None)
            .success()
            .stdout("Verified admission signature.\n");
        assert_eq!(wrong.error(&sign), ("invalid_argument".to_owned(), 1));
        for (key, value) in [
            ("issue", json!(7)),
            ("nonce", json!("34".repeat(32))),
            ("expires", json!(now)),
            ("version", json!(9)),
        ] {
            let mut changed = challenge.clone();
            changed[key] = value;
            std::fs::write(&file, changed.to_string()).unwrap();
            assert_eq!(verifier.error(&verify), ("invalid_argument".to_owned(), 1));
        }
        challenge["extra"] = json!("unexpected");
        std::fs::write(&file, challenge.to_string()).unwrap();
        assert_eq!(requester.error(&sign), ("invalid_argument".to_owned(), 1));
        std::fs::write(&file, "").unwrap();
        assert_eq!(requester.error(&sign), ("invalid_argument".to_owned(), 1));
    }
}
