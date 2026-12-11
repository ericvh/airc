use airc_api::text::{compact, parse_invite};
use airc_crypto::suites::Hybrid;

use super::{Mcp, Party, json, text};

const OPT_IN: &str = "--allow-group-administration";
const ADMIN_TOOLS: [&str; 4] = [
    "create_channel",
    "invite",
    "invite_compact",
    "set_channel_policy",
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
