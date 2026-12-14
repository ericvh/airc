use crate::common::{Party, eventually, pair, text};
use serde_json::Value;
use std::time::Duration;

#[test]
fn restarted_member_delivers_deletion_to_a_former_writer() {
    let (mut owner, mut holder, group) = pair(("delete-owner", "delete-holder"));
    let mut writer = Party::new("delete-writer");
    writer.start();
    crate::common::invite_writer(&owner, &writer, &group);
    let initial = writer.json(&["daemon", "status"]);
    let identity = text(&initial, "identity");
    let endpoint = text(&initial, "endpoint");
    writer.json(&["message", "send", &group, "Before revocation"]);
    holder.sees(&group, &["Before revocation"]);
    let mut restored = Party::uninitialized("delete-restored");
    writer.json(&["daemon", "backup", "--to", restored.dir.to_str().unwrap()]);
    writer.stop();

    owner.json(&["channel", "revoke", &group, &identity]);
    holder.until(&["channel", "members", &group], |status| {
        status["members"]
            .as_array()
            .unwrap()
            .iter()
            .all(|m| m["identity"] != identity)
    });
    let proof = crate::common::approve_deletion(&mut owner, &group);
    owner.start();
    let digest = crate::common::submit_deletion(&owner, &group, &proof);
    let lifecycle = ["channel", "lifecycle", &group];
    let connect = |party: &Party, peer: &Party| {
        let addr = text(&peer.json(&["daemon", "status"]), "addr");
        party.json(&["peer", "add", &addr]);
    };
    connect(&holder, &owner);
    let applied = holder.until(&lifecycle, |s| s["purge"] == "complete");
    assert_eq!(applied["proof"], digest);
    owner.stop();
    holder.stop();

    // Only the restarted holder can supply the proof.
    writer.start();
    assert_eq!(writer.json(&lifecycle)["state"], "open");
    assert_eq!(writer.chats(&group), ["Before revocation"]);
    holder.start();
    connect(&writer, &holder);
    let deleted = writer.until(&lifecycle, |s| s["purge"] == "complete");
    assert_eq!(deleted["state"], "deleted");
    assert_eq!(deleted["proof"], digest);
    assert_eq!(
        writer.error(&["message", "read", &group]),
        ("deleted_channel".into(), 1)
    );
    holder.until(&lifecycle, |s| {
        assert_eq!(s["proof"], digest);
        ["proof_peers", "deletion_claim_peers"].iter().all(|field| {
            s[*field]
                .as_array()
                .is_some_and(|peers| peers.iter().any(|peer| peer == &endpoint))
        })
    });
    writer.stop();
    holder.stop();

    // The backup predates revocation, but its endpoint already acknowledged deletion.
    restored.start();
    let status = restored.json(&["daemon", "status"]);
    assert_eq!(status["identity"], identity);
    assert_eq!(status["endpoint"], endpoint);
    assert_eq!(status["signing_hold"]["reason"], "moved");
    assert_eq!(
        status["signing_hold"]["held"],
        serde_json::json!([{"identity": identity, "channel": group}])
    );
    assert_eq!(restored.chats(&group), ["Before revocation"]);
    holder.start();
    connect(&restored, &holder);
    let reapplied = restored.until(&lifecycle, |s| s["purge"] == "complete");
    assert_eq!(reapplied["proof"], digest);
    assert_eq!(
        restored.json(&["daemon", "status"])["signing_hold"]["held"],
        serde_json::json!([])
    );
    holder.stop();
    restored.stop();
    restored.start();
    let reopened = restored.json(&lifecycle);
    assert_eq!(reopened["state"], "deleted");
    assert_eq!(reopened["proof"], digest);
    assert_eq!(reopened["purge"], "complete");
    assert_eq!(
        restored.error(&["message", "read", &group]),
        ("deleted_channel".into(), 1)
    );
}

#[test]
fn an_operator_invites_and_revokes_ordinary_members() {
    let (alice, operator, channel) = pair(("operator-admin", "operator-member"));
    let mut guest = Party::new("operator-guest");
    guest.start();
    let own = alice.json(&["daemon", "status"]);
    let actor = operator.json(&["daemon", "status"]);
    let newcomer = guest.json(&["daemon", "status"]);
    alice.json(&[
        "channel",
        "grant",
        &channel,
        &text(&actor, "contact"),
        "--role",
        "operator",
    ]);
    operator.until(&["channel", "members", &channel], |value| {
        value["members"].as_array().is_some_and(|members| {
            members
                .iter()
                .any(|member| member["me"] == true && member["role"] == "operator")
        })
    });

    assert_eq!(
        operator
            .error(&["channel", "invite", &channel, "--history", "full"])
            .0,
        "rejected"
    );
    assert_eq!(
        operator
            .error(&[
                "channel",
                "grant",
                &channel,
                &text(&newcomer, "contact"),
                "--role",
                "operator"
            ])
            .0,
        "rejected"
    );
    assert_eq!(
        operator
            .error(&["channel", "revoke", &channel, &text(&own, "identity")])
            .0,
        "rejected"
    );
    operator.json(&["subchannel", "create", &channel, "from-operator"]);
    let invite = text(&operator.json(&["channel", "invite", &channel]), "invite");
    guest.json(&["channel", "join", &invite]);
    guest.until(&["channel", "members", &channel], |value| {
        value["members"].as_array().is_some_and(|members| {
            members
                .iter()
                .any(|member| member["me"] == true && member["role"] == "writer")
        })
    });
    operator.json(&["channel", "revoke", &channel, &text(&newcomer, "identity")]);
    alice.until(&["channel", "members", &channel], |value| {
        value["members"].as_array().is_some_and(|members| {
            members
                .iter()
                .all(|member| member["identity"] != newcomer["identity"])
        })
    });
}

#[test]
fn channel_demote_preserves_membership_and_supports_retries() {
    let (alice, bob, channel) = pair(("demote-admin", "demote-member"));
    let subject = text(&bob.json(&["daemon", "status"]), "identity");
    let args = [
        "channel",
        "demote",
        &channel,
        &subject,
        "--role",
        "reader",
        "--previous",
        "writer",
        "--idem",
        "00112233445566778899aabbccddeeff",
    ];
    let written = alice.json(&args);
    assert_eq!(written["channel"], channel);
    let id = text(&written, "id");
    assert_eq!(
        alice.plain(&args, None),
        (format!("Changed member role with {id}\n"), String::new(), 0)
    );
    assert_eq!(
        alice.plain(&[&["--plain"][..], &args[..]].concat(), None),
        (format!("{id}\n"), String::new(), 0)
    );
    assert_eq!(
        alice.plain(&[&["--quiet"][..], &args[..]].concat(), None),
        (String::new(), String::new(), 0)
    );
    assert_eq!(alice.error(&args[..8]).0, "rejected");
    bob.until(&["channel", "members", &channel], |value| {
        value["members"].as_array().unwrap().iter().any(|member| {
            member["identity"] == subject
                && member["role"] == "reader"
                && member["history"] == "full"
        })
    });
}

#[test]
fn two_daemons_share_a_channel_and_a_direct_message() {
    let mut alice = Party::new("alice");
    let mut bob = Party::new("bob");

    // Before a daemon runs.
    assert_eq!(alice.error(&["init"]), ("already_initialized".into(), 1));
    assert_eq!(
        alice.error(&["channel", "list"]),
        ("daemon_not_running".into(), 3)
    );
    let shown = alice.json(&["identity", "show"]);
    let plain = alice.run(&["channel", "list"]);
    assert_eq!(plain.status.code(), Some(3));
    assert!(plain.stdout.is_empty());
    assert!(String::from_utf8_lossy(&plain.stderr).starts_with("airc: no daemon is running"));

    alice.start();
    bob.start();
    let a = alice.json(&["daemon", "status"]);
    let b = bob.json(&["daemon", "status"]);
    assert_eq!(a["api_version"], airc_api::api::API_VERSION);
    assert_eq!(a["contact"], shown["contact"]);
    assert_eq!(
        alice.error(&["daemon", "run", "--no-relay"]).0,
        "daemon_already_running"
    );
    bob.json(&["peer", "add", &text(&a, "addr")]);
    assert_eq!(
        bob.json(&["peer", "list"])["peers"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    // A channel with a member admitted for new messages only.
    let created = alice.json(&["channel", "create", "ops"]);
    let channel = text(&created, "channel");
    assert_eq!(
        (&created["name"], &created["member"]),
        (&"ops".into(), &true.into())
    );
    alice.json(&["message", "send", &channel, "before bob"]);
    alice.json(&["channel", "grant", &channel, &text(&b, "contact")]);
    alice.json(&[
        "message",
        "send",
        &channel,
        "welcome",
        "--mention",
        &text(&b, "identity"),
    ]);
    assert_eq!(bob.json(&["channel", "join", &channel])["member"], false);
    bob.sees(&channel, &["welcome"]);
    alice.sees(&channel, &["before bob", "welcome"]);

    let members = alice.json(&["channel", "members", &channel]);
    let roles: Vec<(&str, bool)> = members["members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| (m["role"].as_str().unwrap(), m["me"].as_bool().unwrap()))
        .collect();
    assert_eq!(roles.len(), 2);
    assert!(roles.contains(&("admin", true)) && roles.contains(&("writer", false)));

    // The read cursor moves only on request, and a wait returns on arrival.
    let listed = bob.json(&["channel", "list"]);
    let entry = &listed["channels"][0];
    assert_eq!(
        (&entry["name"], &entry["cursor"]),
        (&"ops".into(), &0.into())
    );
    let unread = entry["unread"].as_u64().unwrap();
    assert!(unread >= 2);
    let first = bob.json(&["message", "read", &channel, "--ack"]);
    let items = first["items"].as_array().unwrap();
    assert_eq!(items.len() as u64, unread);
    let welcome = items.iter().find(|i| i["text"] == "welcome").unwrap();
    assert_eq!(
        (&welcome["addressed"], &welcome["author"]),
        (&true.into(), &a["identity"])
    );
    assert_eq!(first["cursor"], items.last().unwrap()["position"]);
    assert_eq!(
        bob.json(&["message", "read", &channel])["items"],
        Value::Array(vec![])
    );

    // A retried send with the same key is one message.
    let key = "000102030405060708090a0b0c0d0e0f";
    let sent = bob.json(&["message", "send", &channel, "hello", "--idem", key]);
    let again = bob.json(&["message", "send", &channel, "hello", "--idem", key]);
    assert_eq!(sent["id"], again["id"]);
    let waited = alice.json(&["message", "read", &channel, "--after", "0", "--wait", "20"]);
    assert!(!waited["items"].as_array().unwrap().is_empty());
    alice.sees(&channel, &["before bob", "welcome", "hello"]);

    // Text mode: one line per entry on stdout, nothing on stderr.
    let plain = alice.run(&["message", "read", &channel, "--after", "0"]);
    let lines = String::from_utf8(plain.stdout).unwrap();
    assert!(plain.stderr.is_empty() && plain.status.success());
    assert!(
        lines.lines().any(|line| line.ends_with("  hello")),
        "{lines}"
    );
    assert!(
        alice
            .run(&["--quiet", "message", "ack", &channel, "1"])
            .stdout
            .is_empty()
    );

    // A direct channel opens for a member of a shared channel, by identity
    // and without a message. The first message creates its key.
    let opened = bob.json(&["channel", "direct", &text(&a, "identity")]);
    let direct = text(&opened, "channel");
    assert_eq!(opened["kind"], "direct");
    assert_eq!(opened["peer"], a["identity"]);
    assert_eq!(
        bob.json(&["channel", "direct", &text(&a, "identity")]),
        opened
    );
    assert_eq!(
        bob.json(&["message", "history", &direct])["items"],
        Value::Array(vec![])
    );
    assert_eq!(
        bob.error(&[
            "channel",
            "direct",
            &text(&bob.json(&["identity", "show"]), "identity")
        ]),
        ("invalid_argument".into(), 1)
    );
    bob.json(&["message", "send", &direct, "first"]);
    alice.sees(&direct, &["first"]);

    // A direct message to a contact token uses the same channel.
    let dm = bob.json(&["message", "dm", &text(&a, "contact"), "psst"]);
    assert_eq!(text(&dm, "channel"), direct);
    alice.sees(&direct, &["first", "psst"]);
    let kinds: Vec<String> = alice.json(&["channel", "list"])["channels"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| text(c, "kind"))
        .collect();
    assert_eq!(kinds.iter().filter(|k| *k == "direct").count(), 1);

    // Failures are reported by code.
    assert_eq!(
        alice.error(&["message", "read", "ch:nonsense"]),
        ("invalid_argument".into(), 1)
    );
    assert_eq!(
        alice.error(&["message", "read", "nonsense"]),
        ("unknown_channel".into(), 1)
    );
    assert_eq!(
        bob.error(&["channel", "revoke", &channel, &text(&a, "identity")])
            .0,
        "rejected"
    );
    let usage = alice.run(&["message", "send"]);
    assert_eq!(usage.status.code(), Some(2));

    // A restarted daemon has the same history and cursor.
    let before = bob.chats(&channel);
    bob.stop();
    assert_eq!(bob.error(&["channel", "list"]).1, 3);
    bob.start();
    assert_eq!(bob.chats(&channel), before);
    assert_eq!(bob.chats(&direct), ["first", "psst"]);
    let listed = bob.json(&["channel", "list"]);
    let entry = listed["channels"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["channel"] == channel.as_str())
        .unwrap();
    assert_eq!(entry["cursor"], first["cursor"]);

    // The restarted daemon reconnects and continues its log.
    bob.json(&["message", "send", &channel, "back"]);
    alice.sees(&channel, &["before bob", "welcome", "hello", "back"]);

    // Removal: the removed member no longer reads what follows.
    alice.json(&["channel", "revoke", &channel, &text(&b, "identity")]);
    alice.json(&["message", "send", &channel, "bob is gone"]);
    alice.sees(
        &channel,
        &["before bob", "welcome", "hello", "back", "bob is gone"],
    );
    eventually(
        "bob did not learn of the removal",
        || {
            !bob.json(&["channel", "list"])["channels"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["channel"] == channel.as_str() && c["member"] == true)
        },
        String::new,
    );
    assert_eq!(bob.chats(&channel), ["welcome", "hello", "back"]);

    alice.stop();
    bob.stop();
}

#[test]
fn an_invitation_admits_its_holder_once() {
    let mut alice = Party::new("inviter");
    let mut bob = Party::new("invited");
    let mut carol = Party::new("uninvited");
    alice.start();
    bob.start();
    carol.start();
    let channel = text(&alice.json(&["channel", "create", "ops"]), "channel");
    alice.json(&["message", "send", &channel, "earlier"]);
    assert_eq!(
        alice
            .error(&["channel", "invite", &channel, "--uses", "0"])
            .0,
        "invalid_argument"
    );
    let issued = alice.json(&["channel", "invite", &channel, "--history", "full"]);
    assert_eq!(
        (&issued["channel"], &issued["uses"]),
        (&channel.clone().into(), &1.into())
    );
    let invite = text(&issued, "invite");
    assert_eq!(
        bob.error(&["channel", "invite", &channel]).0,
        "unknown_channel"
    );

    // The token without its prefix is refused with a message naming the prefix.
    let (bare, exit) = bob.raw(&["channel", "join", invite.strip_prefix("invite:").unwrap()]);
    assert_eq!(
        (exit, &bare["error"]["code"]),
        (1, &"invalid_argument".into())
    );
    let message = bare["error"]["message"].as_str().unwrap();
    assert!(message.contains("'invite:' prefix"), "{message}");
    // One token is all the invited party needs: no address, no contact.
    assert_eq!(bob.json(&["channel", "join", &invite])["channel"], channel);
    bob.sees(&channel, &["earlier"]);
    bob.json(&["message", "send", &channel, "thanks"]);
    alice.sees(&channel, &["earlier", "thanks"]);
    assert_eq!(bob.error(&["channel", "invite", &channel]).0, "rejected");

    // The invitation is used up.
    carol.json(&["channel", "join", &invite]);
    std::thread::sleep(Duration::from_secs(3));
    let members = alice.json(&["channel", "members", &channel]);
    assert_eq!(members["members"].as_array().unwrap().len(), 2);
    assert_eq!(
        carol.json(&["channel", "list"])["channels"][0]["member"],
        false
    );
    assert_eq!(
        carol.error(&["channel", "join", "invite:00"]).0,
        "invalid_argument"
    );
    // An expired invitation is refused where it is used.
    let short = text(
        &alice.json(&["channel", "invite", &channel, "--ttl", "1"]),
        "invite",
    );
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(
        carol.error(&["channel", "join", &short]).0,
        "invitation_expired"
    );

    // An invitation does not bring back a member the channel removed.
    let many = text(
        &alice.json(&["channel", "invite", &channel, "--uses", "5"]),
        "invite",
    );
    let bob_identity = text(&bob.json(&["daemon", "status"]), "identity");
    bob.json(&["channel", "request-keys", &channel]);
    alice.json(&["channel", "revoke", &channel, &bob_identity]);
    bob.json(&["channel", "join", &many]);
    carol.json(&["channel", "join", &many]);
    eventually(
        "carol was not admitted",
        || {
            let members = alice.json(&["channel", "members", &channel]);
            let identities: Vec<String> = members["members"]
                .as_array()
                .unwrap()
                .iter()
                .map(|m| text(m, "identity"))
                .collect();
            assert!(!identities.contains(&bob_identity));
            identities.len() == 2
        },
        String::new,
    );
    std::thread::sleep(Duration::from_secs(3));
    let members = alice.json(&["channel", "members", &channel]);
    assert_eq!(members["members"].as_array().unwrap().len(), 2);

    #[cfg(unix)]
    {
        // The state file holds the invitation secrets.
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(alice.dir.join("state.json"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

#[test]
fn a_channel_is_addressed_by_its_name_when_one_tracked_channel_has_it() {
    let mut party = Party::new("names");
    party.start();
    let release = text(&party.json(&["channel", "create", "release"]), "channel");

    // A name stands for the token in a write, a read, and an invitation.
    let sent = party.json(&["message", "send", "release", "by name"]);
    assert_eq!(sent["channel"], release);
    assert_eq!(party.chats("release"), ["by name"]);
    assert_eq!(party.chats(&release), ["by name"]);
    assert_eq!(
        party.json(&["channel", "invite", "release"])["channel"],
        release
    );
    let (stdout, stderr, exit) = party.plain(&["--plain", "message", "send", "release", "x"], None);
    assert!(stdout.starts_with("msg:"), "{stdout:?}");
    assert_eq!((stderr, exit), (String::new(), 0));

    // No tracked channel has the name.
    assert_eq!(
        party.error(&["message", "send", "Release", "x"]),
        ("unknown_channel".into(), 1)
    );
    assert_eq!(
        party.error(&["message", "read", ""]),
        ("unknown_channel".into(), 1)
    );
    // Text that starts with `ch:` is a token, and `channel join` takes
    // tokens only.
    assert_eq!(
        party.error(&["message", "send", "ch:release", "x"]),
        ("invalid_argument".into(), 1)
    );
    assert_eq!(
        party.error(&["channel", "join", "release"]),
        ("invalid_argument".into(), 1)
    );

    // A second channel of the same name: the name picks neither, and the
    // error lists both tokens.
    let second = text(&party.json(&["channel", "create", "release"]), "channel");
    assert_ne!(second, release);
    let (value, exit) = party.raw(&["message", "send", "release", "which"]);
    assert_eq!(
        (exit, &value["error"]["code"], &value["error"]["retryable"]),
        (1, &"ambiguous_channel".into(), &false.into())
    );
    let message = value["error"]["message"].as_str().unwrap();
    assert!(
        message.contains(&release) && message.contains(&second),
        "{message}"
    );
    let failed = party.run(&["message", "send", "release", "which"]);
    assert_eq!((failed.status.code(), failed.stdout.len()), (Some(1), 0));
    assert!(String::from_utf8(failed.stderr).unwrap().contains(&second));
    assert_eq!(party.chats(&release), ["by name", "x"]);
    assert!(party.chats(&second).is_empty());

    // A party admitted with the default invitation, which gives no earlier
    // content, addresses the channel by the same name.
    let mut guest = Party::new("names-guest");
    guest.start();
    let invite = text(&party.json(&["channel", "invite", &second]), "invite");
    guest.json(&["channel", "join", &invite]);
    guest.until(&["channel", "list"], |r| r["channels"][0]["member"] == true);
    assert_eq!(
        guest.json(&["message", "send", "release", "from the guest"])["channel"],
        second
    );
}

#[test]
fn channel_migrate_refuses_unreadable_and_malformed_evidence() {
    let (alice, _bob, channel) = pair(("migrate-admin", "migrate-member"));
    let dir = tempfile::tempdir().unwrap();
    let junk = dir.path().join("junk");
    std::fs::write(&junk, b"not evidence").unwrap();
    let junk = junk.to_str().unwrap();
    let missing = dir.path().join("missing");
    let missing = missing.to_str().unwrap();

    let (code, _) = alice.error(&[
        "channel",
        "migrate",
        "--certificate",
        missing,
        "--history",
        junk,
        "--roster",
        junk,
    ]);
    assert_eq!(code, "invalid_argument");
    let (code, _) = alice.error(&[
        "channel",
        "migrate",
        "--certificate",
        junk,
        "--history",
        junk,
        "--roster",
        junk,
    ]);
    assert_eq!(code, "invalid_argument");
    let value = alice.json(&["channel", "list"]);
    let listed = value["channels"]
        .as_array()
        .and_then(|channels| channels.iter().find(|c| c["channel"] == channel.as_str()))
        .cloned()
        .unwrap_or_else(|| panic!("{value}"));
    assert!(listed.get("successor").is_none(), "{listed}");
}

#[test]
fn a_history_archive_carries_the_keys_of_a_channel_to_another_identity() {
    let (alice, _bob, channel) = pair(("archive-admin", "archive-member"));
    alice.json(&["message", "send", &channel, "Kept in the archive"]);
    let mut carol = Party::new("archive-recipient");
    carol.start();
    let status = carol.json(&["daemon", "status"]);
    let (recipient, identity) = (text(&status, "contact"), text(&status, "identity"));
    let dir = tempfile::tempdir().unwrap();
    let path = |name: &str| dir.path().join(name).to_str().unwrap().to_owned();
    let (json_file, text_file, plain_file) = (path("json"), path("text"), path("plain"));

    // Without a recipient, the keys need a successor seat of the owner.
    assert_eq!(
        alice.error(&["channel", "history", "export", &channel, "--to", &json_file]),
        ("invalid_argument".to_owned(), 1)
    );
    assert!(!std::path::Path::new(&json_file).exists());
    let exported = alice.json(&[
        "channel",
        "history",
        "export",
        &channel,
        "--to",
        &json_file,
        "--recipient",
        &recipient,
    ]);
    let (epochs, envelopes) = (
        exported["epochs"].as_u64().unwrap(),
        exported["envelopes"].as_u64().unwrap(),
    );
    assert!(epochs >= 1 && envelopes > epochs, "{exported}");
    assert_eq!(exported["channel"], channel.as_str());
    assert_eq!(exported["file"], json_file.as_str());
    assert!(exported.get("archive").is_none(), "{exported}");
    // An existing file is not replaced.
    assert_eq!(
        alice
            .error(&[
                "channel",
                "history",
                "export",
                &channel,
                "--to",
                &json_file,
                "--recipient",
                &recipient,
            ])
            .0,
        "invalid_argument"
    );
    let (stdout, stderr, exit) = alice.plain(
        &[
            "channel",
            "history",
            "export",
            &channel,
            "--to",
            &text_file,
            "--recipient",
            &recipient,
        ],
        None,
    );
    assert_eq!(
        (stdout, stderr, exit),
        (
            format!("Wrote the keys of {epochs} epochs of {channel} to {text_file}\n"),
            String::new(),
            0
        )
    );
    let (stdout, _, exit) = alice.plain(
        &[
            "--plain",
            "channel",
            "history",
            "export",
            &channel,
            "--to",
            &plain_file,
            "--recipient",
            &recipient,
        ],
        None,
    );
    assert_eq!(
        (stdout, exit),
        (
            format!("{channel}\t{epochs}\t{envelopes}\t{plain_file}\t0\n"),
            0
        )
    );

    // The archive is sealed to carol: alice cannot import it, nor a file
    // that is no archive, nor a missing file.
    assert_eq!(
        alice
            .error(&["channel", "history", "import", "--from", &json_file])
            .0,
        "invalid_argument"
    );
    let junk = path("junk");
    std::fs::write(&junk, b"not an archive").unwrap();
    for file in [junk.as_str(), path("missing").as_str()] {
        assert_eq!(
            carol
                .error(&["channel", "history", "import", "--from", file])
                .0,
            "invalid_argument"
        );
    }

    // Carol imports it and reads the channel she was never admitted to.
    let imported = carol.json(&["channel", "history", "import", "--from", &json_file]);
    assert_eq!(imported["channel"], channel.as_str());
    assert_eq!(imported["identity"], identity.as_str());
    assert_eq!(imported["stored"].as_u64(), Some(envelopes));
    let installed = imported["installed"].as_u64().unwrap();
    let unchecked = imported["unchecked"].as_u64().unwrap();
    assert!(installed >= 1, "{imported}");
    assert!(imported.get("missing_history").is_none(), "{imported}");
    assert_eq!(carol.chats(&channel), ["Kept in the archive"]);

    // A repeat installs nothing more, in each output form.
    let waiting = match unchecked {
        0 => String::new(),
        n => format!("; {n} epochs wait for entries to check their keys"),
    };
    let (stdout, stderr, exit) = carol.plain(
        &["channel", "history", "import", "--from", &text_file],
        None,
    );
    assert_eq!(
        (stdout, stderr, exit),
        (
            format!("Installed the keys of 0 epochs of {channel} for {identity}{waiting}\n"),
            String::new(),
            0
        )
    );
    let (stdout, _, _) = carol.plain(
        &[
            "--plain",
            "channel",
            "history",
            "import",
            "--from",
            &plain_file,
        ],
        None,
    );
    assert_eq!(stdout, format!("{channel}\t0\t{unchecked}\t0\t0\n"));

    // The daemon keeps the archive and installs its keys again on start.
    carol.stop();
    carol.start();
    assert_eq!(carol.chats(&channel), ["Kept in the archive"]);
}

#[test]
fn a_history_archive_in_parts_resumes_an_interrupted_import() {
    let (alice, _bob, channel) = pair(("parts-admin", "parts-member"));
    alice.json(&["message", "send", &channel, "Kept in the parts"]);
    let mut carol = Party::new("parts-recipient");
    carol.start();
    let status = carol.json(&["daemon", "status"]);
    let (recipient, identity) = (text(&status, "contact"), text(&status, "identity"));
    let dir = tempfile::tempdir().unwrap();
    let path = |name: &str| dir.path().join(name).to_str().unwrap().to_owned();
    let (archive, plain_file) = (path("archive"), path("plain"));

    // A part size outside 1024 bytes to 4 MiB is refused.
    assert_eq!(
        alice.error(&[
            "channel",
            "history",
            "export",
            &channel,
            "--to",
            &archive,
            "--recipient",
            &recipient,
            "--part-size",
            "100",
        ]),
        ("invalid_argument".to_owned(), 1)
    );
    let exported = alice.json(&[
        "channel",
        "history",
        "export",
        &channel,
        "--to",
        &archive,
        "--recipient",
        &recipient,
        "--part-size",
        "1024",
    ]);
    let parts: Vec<String> = exported["parts"]
        .as_array()
        .unwrap_or_else(|| panic!("{exported}"))
        .iter()
        .map(|part| part.as_str().unwrap().to_owned())
        .collect();
    assert!(parts.len() >= 2, "{exported}");
    for (index, part) in parts.iter().enumerate() {
        assert_eq!(part, &format!("{archive}.part{index}"));
        assert!(std::fs::metadata(part).unwrap().len() <= 4 * 1024 * 1024);
    }
    // The daemon releases the parts once the last one is fetched.
    let manifest = std::fs::read(&archive).unwrap();
    let suite = airc_crypto::Registry::default();
    let channel_id = airc_api::text::parse_channel(&channel).unwrap();
    let export = airc_api::text::hex(
        &suite
            .get(channel_id.suite())
            .unwrap()
            .hash(&[&manifest])
            .bytes,
    );
    assert!(
        alice
            .call_result(&airc_api::api::Request::HistoryExportPart(
                airc_api::api::op::HistoryExportPart { export, index: 0 }
            ))
            .is_err()
    );
    let epochs = exported["epochs"].as_u64().unwrap();
    let envelopes = exported["envelopes"].as_u64().unwrap();
    let (stdout, _, exit) = alice.plain(
        &[
            "--plain",
            "channel",
            "history",
            "export",
            &channel,
            "--to",
            &plain_file,
            "--recipient",
            &recipient,
            "--part-size",
            "1024",
        ],
        None,
    );
    assert_eq!(
        (stdout, exit),
        (
            format!(
                "{channel}\t{epochs}\t{envelopes}\t{plain_file}\t{}\n",
                parts.len()
            ),
            0
        )
    );

    // The import stops short: the last part is not where it was written.
    let last = parts.last().unwrap();
    let moved = path("moved");
    std::fs::rename(last, &moved).unwrap();
    let partial = carol.json(&["channel", "history", "import", "--from", &archive]);
    assert_eq!(partial["channel"], channel.as_str());
    assert_eq!(partial["identity"], identity.as_str());
    assert_eq!(partial["parts"].as_u64(), Some(parts.len() as u64));
    assert_eq!(
        partial["missing_parts"],
        serde_json::json!([parts.len() - 1]),
        "{partial}"
    );
    let (stdout, stderr, exit) =
        carol.plain(&["channel", "history", "import", "--from", &archive], None);
    assert!(
        stdout.ends_with(&format!("; 1 parts still missing: {last}\n")),
        "{stdout}"
    );
    assert_eq!((stderr, exit), (String::new(), 0));

    // With the part back, the import continues with it alone.
    std::fs::rename(&moved, last).unwrap();
    let done = carol.json(&["channel", "history", "import", "--from", &archive]);
    assert!(done.get("missing_parts").is_none(), "{done}");
    assert!(done["installed"].as_u64().unwrap() >= 1, "{done}");
    assert_eq!(carol.chats(&channel), ["Kept in the parts"]);
    let (stdout, _, _) = carol.plain(
        &[
            "--plain", "channel", "history", "import", "--from", &archive,
        ],
        None,
    );
    assert!(stdout.ends_with("\t0\n"), "{stdout}");

    // The daemon keeps the manifest and the parts and imports them again
    // on start.
    carol.stop();
    carol.start();
    assert_eq!(carol.chats(&channel), ["Kept in the parts"]);
}
