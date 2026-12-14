use airc_api::text::{compact, parse_invite};
use airc_crypto::suites::Hybrid;

use super::{Mcp, Party, json, text};

const OPT_IN: &str = "--allow-group-administration";
const ADMIN_TOOLS: [&str; 5] = [
    "create_channel",
    "invite",
    "invite_compact",
    "set_channel_policy",
    "channel_lifecycle_submit",
];

fn administration(party: &Party) -> Mcp {
    Mcp::launch(party, &["mcp", OPT_IN], false)
}

fn assert_admin_tools(mcp: &mut Mcp, available: bool) {
    let answer = mcp.request("tools/list", json!({}));
    let tools = answer["result"]["tools"].as_array().unwrap();
    for name in ADMIN_TOOLS {
        assert_eq!(
            tools.iter().any(|tool| tool["name"] == name),
            available,
            "{name}"
        );
        if !available {
            assert_eq!(mcp.fails(name, json!({})), "group_administration_required");
        }
    }
}

#[test]
fn an_operator_provisions_group_administration_on_the_primary_connection() {
    let mut party = Party::new("mcp-administration");
    party.start();
    let mut normal = Mcp::start(&party);
    assert_admin_tools(&mut normal, false);
    assert_eq!(normal.call("channels", json!({}))["channels"], json!([]));

    let mut admin = administration(&party);
    assert_admin_tools(&mut admin, true);
    let create = json!({"name": "Assigned group", "idem": "6".repeat(32)});
    let group = text(&admin.call("create_channel", create.clone()), "channel");
    assert_eq!(admin.call("create_channel", create)["channel"], group);
    let before = normal.call("channel_policy", json!({"channel": group}));
    let edit = !before["edits"].as_bool().unwrap();
    let update = json!({"channel": group, "edits": edit, "idem": "7".repeat(32)});
    let changed = text(&admin.call("set_channel_policy", update.clone()), "id");
    assert_eq!(admin.call("set_channel_policy", update)["id"], changed);
    let after = normal.call("channel_policy", json!({"channel": group}));
    assert_eq!(after["edits"], edit);
    assert_eq!(after["operator_retraction"], before["operator_retraction"]);

    let other = text(
        &admin.call("create_channel", json!({"name": "Separate group"})),
        "channel",
    );
    let helper = text(
        &normal.call("create_sub", json!({"channel": group})),
        "identity",
    );
    let mut bound = Mcp::start_helper(&party, &helper);
    assert_admin_tools(&mut bound, false);
    assert_eq!(
        bound.call("channel_policy", json!({"channel": group})),
        after
    );
    assert_eq!(
        bound.call("request_keys", json!({"channel": group}))["channel"],
        group
    );
    for operation in ["channel_policy", "request_keys"] {
        assert_eq!(
            bound.fails(operation, json!({"channel": other})),
            "unknown_channel"
        );
    }
    let mut selected = Mcp::start_as(&party, Some(&helper));
    assert_admin_tools(&mut selected, false);
    assert_eq!(selected.close(), 0);
    assert_eq!(bound.close(), 0);
    assert_eq!(admin.close(), 0);
    assert_eq!(normal.close(), 0);

    for args in [
        vec!["mcp", "--helper", &helper, OPT_IN],
        vec!["--as", &helper, "mcp", OPT_IN],
        vec!["mcp", OPT_IN, "--as", &helper],
    ] {
        party
            .assert(&args, None)
            .code(2)
            .stdout("")
            .stderr(predicates::str::contains(OPT_IN));
    }
}

#[test]
fn enabled_tools_still_enforce_channel_administration_roles() {
    let mut creator = Party::new_with_suite("mcp-admin-creator", Hybrid::ID);
    let mut holder = Party::new_with_suite("mcp-admin-holder", Hybrid::ID);
    creator.start();
    holder.start();
    let mut creator_mcp = administration(&creator);
    let group = text(
        &creator_mcp.call("create_channel", json!({"name": "Channel role checks"})),
        "channel",
    );
    let invite = |history| {
        json!({
            "channel": group, "role": "writer", "history": history, "ttl_ms": 60_000, "uses": 1
        })
    };
    let full = creator_mcp.call("invite", invite("full"));
    assert_eq!(full["channel"], group);
    assert!(parse_invite(&text(&full, "invite")).is_some());
    let compact = creator_mcp.call("invite_compact", invite("new"));
    assert_eq!(compact["channel"], group);
    let bearer = text(&compact, "invite");
    assert!(compact::parse_invitation(&bearer).is_some());

    let (approval, err, status) =
        holder.plain(&["--plain", "channel", "join-stage"], Some(&bearer));
    assert_eq!((err.as_str(), status), ("", 0));
    let mut holder_mcp = administration(&holder);
    assert_eq!(
        holder_mcp.call("join_approved", json!({"approval": approval.trim()}))["channel"],
        group
    );
    let member = text(&holder_mcp.call("status", json!({})), "identity");
    let wait_role = |role: &str| {
        holder.until(&["channel", "members", &group], |r| {
            r["members"]
                .as_array()
                .unwrap()
                .iter()
                .any(|m| m["identity"] == member && m["role"] == role)
        });
    };
    wait_role("writer");
    let reject_policy = |mcp: &mut Mcp| {
        assert_eq!(
            mcp.fails(
                "set_channel_policy",
                json!({"channel": group, "edits": false})
            ),
            "rejected"
        );
    };
    for name in ["invite", "invite_compact"] {
        assert_eq!(holder_mcp.fails(name, invite("new")), "rejected");
    }
    reject_policy(&mut holder_mcp);
    let promote = |mcp: &mut Mcp, role: &str| {
        mcp.call(
            "change_member_role",
            json!({"channel": group, "identity": member, "role": role}),
        )
    };
    assert!(promote(&mut creator_mcp, "operator")["id"].is_string());
    wait_role("operator");
    for name in ["invite", "invite_compact"] {
        assert_eq!(holder_mcp.fails(name, invite("full")), "rejected");
        assert!(holder_mcp.call(name, invite("new"))["invite"].is_string());
    }
    reject_policy(&mut holder_mcp);
    assert!(promote(&mut creator_mcp, "admin")["id"].is_string());
    wait_role("admin");
    assert!(holder_mcp.call("invite_compact", invite("full"))["invite"].is_string());
    assert!(
        holder_mcp.call(
            "set_channel_policy",
            json!({"channel": group, "edits": false})
        )["id"]
            .is_string()
    );
    assert_eq!(holder_mcp.close(), 0);
    assert_eq!(creator_mcp.close(), 0);
}

#[test]
fn cli_and_mcp_use_the_same_durable_channel_lifecycle_workflow() {
    use airc_crypto::Registry;
    use airc_daemon::state::{Paths, Saved};
    use airc_proto::lifecycle::LifecycleProofRef;

    let mut party = Party::new("channel-lifecycle");
    let observer = Party::new("lifecycle-observer");
    let observer_identity = observer.json(&["identity", "show", "--no-name"]);
    let contact = text(&observer_identity, "contact");
    let observer_id = text(&observer_identity, "identity");
    party.start();
    let mut admin = administration(&party);
    let group_token = text(
        &admin.call(
            "create_channel",
            json!({"name":"Lifecycle", "observers":[contact]}),
        ),
        "channel",
    );
    let group = group_token.as_str();
    let mut member = Party::new("archive-member");
    member.start();
    crate::common::invite_writer(&party, &member, group);
    let endpoint = text(&member.json(&["daemon", "status"]), "endpoint");
    member.stop();
    let retained = party.json(&["message", "send", group, "Retained in the archive"]);
    let draft_file = party.dir.join("archive-draft.json");
    let preview = party.json(&[
        "channel",
        "archive",
        group,
        "--out",
        draft_file.to_str().unwrap(),
    ]);
    let mcp_preview = admin.call("channel_archive_preview", json!({"channel":group}));
    assert_eq!(preview["boundary"], mcp_preview["boundary"]);
    assert_eq!(preview["proposal"], mcp_preview["proposal"]);
    let saved: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&draft_file).unwrap()).unwrap();
    assert_eq!(saved["proposal"], preview["proposal"]);
    party
        .assert(&["channel", "archive", group], None)
        .success()
        .stdout(predicates::str::contains("Archive preview for Lifecycle"))
        .stderr("");
    let archive_file = party.dir.join("archive.proof");
    let path = archive_file.to_str().unwrap();
    let approve_archive = [
        "channel",
        "lifecycle-approve",
        "archive",
        "--draft",
        draft_file.to_str().unwrap(),
        "--confirm",
        group,
        "--complete",
        "--to",
        path,
    ];
    assert_eq!(
        party.error(&approve_archive),
        ("daemon_already_running".into(), 1)
    );
    assert!(!archive_file.exists());
    observer.assert(&approve_archive, None).code(1).stdout("");
    assert!(!archive_file.exists());
    assert_eq!(admin.close(), 0);
    party.stop();
    assert_eq!(party.json(&approve_archive)["file"], path);
    let archive = std::fs::read(&archive_file).unwrap();
    party.start();
    let mut admin = administration(&party);
    let id = airc_api::text::parse_channel(group).unwrap();
    let reference = LifecycleProofRef::new(id, &archive, &Registry::default()).unwrap();
    let prefix = archive.len() / 2;
    let held = admin.call(
        "channel_lifecycle_submit",
        json!({"channel":group,
        "digest":airc_api::text::hex(&reference.digest.bytes), "total_bytes":archive.len(),
        "offset":0, "part":airc_api::text::hex(&archive[..prefix])}),
    );
    assert_eq!(held["received"], prefix);
    party
        .assert(&["channel", "archive", group, "--proof", path], None)
        .code(2)
        .stdout("")
        .stderr(predicates::str::contains("--confirm"));
    let arguments = [
        "channel",
        "archive",
        group,
        "--proof",
        path,
        "--confirm",
        group,
    ];
    let applied = party.json(&arguments);
    assert_eq!(applied["disposition"], "selected");
    assert_eq!(applied["status"]["state"], "archived");
    let mut plain = arguments.to_vec();
    plain.push("--plain");
    party
        .assert(&plain, None)
        .success()
        .stdout(format!("{group}\n"))
        .stderr("");
    assert_eq!(
        admin.call("channel_lifecycle_status", json!({"channel":group}))["state"],
        "archived"
    );

    let listed = admin.call("channels", json!({}));
    assert_eq!(
        listed["channels"][0]["archive_proof"],
        applied["status"]["proof"]
    );
    party
        .assert(&["channel", "list"], None)
        .success()
        .stdout(predicates::str::contains(format!("{group}  archived")))
        .stderr("");
    let page = party.json(&["message", "read", group, "--ack"]);
    assert!(
        page["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["id"] == retained["id"])
    );
    assert_eq!(
        party.error(&["message", "read", group, "--wait", "60"]),
        ("archived_channel".into(), 1)
    );
    assert_eq!(
        admin.fails("read", json!({"channel":group, "wait_ms":60_000})),
        "archived_channel"
    );
    party
        .assert(
            &["message", "read", group, "--follow", "--after", "0"],
            None,
        )
        .code(1)
        .stdout(predicates::str::contains("Retained in the archive"))
        .stderr(predicates::str::contains("archived"));

    // The member needs the final message before it can apply the boundary.
    member.start();
    member.json(&[
        "peer",
        "add",
        &text(&party.json(&["daemon", "status"]), "addr"),
    ]);
    let lifecycle = ["channel", "lifecycle", group];
    party.until(&lifecycle, |status| {
        assert_eq!(status["proof"], applied["status"]["proof"]);
        status["archive_claim_peers"] == json!([endpoint])
            && status["proof_peers"] == json!([endpoint])
    });
    let remote = member.json(&lifecycle);
    assert_eq!(remote["state"], "archived");
    assert_eq!(remote["proof"], applied["status"]["proof"]);
    member.sees(group, &["Retained in the archive"]);
    let reports = admin.call("channel_lifecycle_status", json!({"channel":group}));
    assert_eq!(reports["archive_claim_peers"], json!([endpoint]));
    assert!(reports.get("deletion_claim_peers").is_none());
    party.assert(&lifecycle, None).success().stderr("").stdout(
        format!("Channel {group} is archived\nPeers reporting the selected proof in the last minute (application and erasure unverified)\n  {endpoint}\nPeers with signed claims of applying this archive in the last minute\n  {endpoint}\n")
    );
    member.stop();

    let draft = admin.call("channel_delete_prepare", json!({"channel":group}));
    let wrong_group = party.json(&["channel", "create", "Other lifecycle group"]);
    let wrong_group = wrong_group["channel"].as_str().unwrap();
    let delete_draft = party.dir.join("delete-draft.json");
    std::fs::write(&delete_draft, serde_json::to_vec(&draft).unwrap()).unwrap();
    let delete_draft = delete_draft.to_str().unwrap();
    let owner_file = party.dir.join("owner.approval");
    let observer_file = observer.dir.join("observer.approval");
    let deleted_file = party.dir.join("delete.proof");
    let proof = deleted_file.to_str().unwrap();
    let owner_approval = owner_file.to_str().unwrap();
    let observer_approval = observer_file.to_str().unwrap();
    assert_eq!(admin.close(), 0);
    party.stop();
    let approve_delete = [
        "channel",
        "lifecycle-approve",
        "delete",
        "--draft",
        delete_draft,
        "--confirm",
    ];
    let mut wrong_action = approve_delete;
    wrong_action[2] = "archive";
    party
        .assert(
            &[wrong_action.as_slice(), &[group, "--to", owner_approval]].concat(),
            None,
        )
        .code(2)
        .stdout("")
        .stderr(predicates::str::contains(
            "the selected action must match the draft",
        ));
    assert!(!owner_file.exists());
    assert_eq!(
        party.json(&[approve_delete.as_slice(), &[group, "--to", owner_approval]].concat())["file"],
        owner_approval
    );
    let mut approve_observer = approve_delete.to_vec();
    approve_observer.extend([group, "--observer", &observer_id, "--to"]);
    assert_eq!(
        observer.json(&[approve_observer.as_slice(), &[observer_approval]].concat())["file"],
        observer_approval
    );

    // Rehearse a restored observer whose earlier journal has no entries
    // for a group still recorded in its saved state and signing marker.
    let paths = Paths::at(&observer.dir);
    let mut saved = Saved::load(&paths).unwrap();
    saved.channels.push(group.to_owned());
    saved.store(&paths).unwrap();
    let mut marker: serde_json::Value =
        serde_json::from_slice(&std::fs::read(paths.signing()).unwrap()).unwrap();
    let heads = json!([{"channel": group, "identity": observer_id, "seq": 1}]);
    marker["heads"] = heads.clone();
    std::fs::write(paths.signing(), serde_json::to_vec(&marker).unwrap()).unwrap();
    let refused = observer.dir.join("withheld.approval");
    assert_eq!(
        observer.error(&[approve_observer.as_slice(), &[refused.to_str().unwrap()]].concat()),
        ("signing_held".into(), 1)
    );
    assert!(!refused.exists());
    let marker: serde_json::Value =
        serde_json::from_slice(&std::fs::read(paths.signing()).unwrap()).unwrap();
    assert_eq!(marker["heads"], heads);

    let certify = [
        "channel",
        "lifecycle-certify",
        "--draft",
        delete_draft,
        "--to",
        proof,
        "--approval",
        owner_approval,
    ];
    party.assert(&certify, None).code(1).stdout("");
    assert!(!deleted_file.exists());
    assert_eq!(
        party.json(&[certify.as_slice(), &["--approval", observer_approval]].concat())["file"],
        proof
    );
    let delete = std::fs::read(&deleted_file).unwrap();
    party.start();
    let mut admin = administration(&party);
    party
        .assert(
            &[
                "channel",
                "delete",
                group,
                "--proof",
                deleted_file.to_str().unwrap(),
                "--confirm",
                wrong_group,
            ],
            None,
        )
        .code(1)
        .stdout("")
        .stderr(predicates::str::contains(
            "lifecycle proof names another group",
        ));
    let reopened = party.json(&lifecycle);
    assert_eq!(reopened["state"], "archived");
    assert!(reopened.get("archive_claim_peers").is_none());
    assert_eq!(
        party.json(&["channel", "lifecycle", wrong_group])["state"],
        "open"
    );
    let id = airc_api::text::parse_channel(group).unwrap();
    let reference = LifecycleProofRef::new(id, &delete, &Registry::default()).unwrap();
    let digest = airc_api::text::hex(&reference.digest.bytes);
    let middle = delete.len() / 2;
    let first = json!({"channel":group, "digest":digest, "total_bytes":delete.len(),
        "offset":0, "part":airc_api::text::hex(&delete[..middle])});
    assert_eq!(
        admin.call("channel_lifecycle_submit", first)["received"],
        middle
    );
    let last = json!({"channel":group, "digest":digest, "total_bytes":delete.len(),
        "offset":middle, "part":airc_api::text::hex(&delete[middle..])});
    for _ in 0..2 {
        let applied = admin.call("channel_lifecycle_submit", last.clone());
        assert_eq!(applied["disposition"], "selected");
        assert_eq!(applied["status"]["state"], "deleted");
    }
    assert_eq!(
        admin.fails("read", json!({"channel":group, "wait_ms":60_000})),
        "deleted_channel"
    );
    assert_eq!(admin.close(), 0);
    party.stop();
    party.start();
    let status = party.json(&["channel", "lifecycle", group]);
    assert_eq!(status["state"], "deleted");
    assert_eq!(status["proof"], digest);
    party
        .assert(
            &[
                "channel",
                "delete",
                group,
                "--proof",
                deleted_file.to_str().unwrap(),
                "--confirm",
                group,
                "--quiet",
            ],
            None,
        )
        .success()
        .stdout("")
        .stderr("");
    party.stop();
}
