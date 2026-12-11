use std::io::ErrorKind;
use std::net::UdpSocket;
use std::time::{Duration, Instant};

use airc_api::text::compact;
use airc_crypto::suites::Hybrid;

use super::{Mcp, Party, Value, WAIT, json, text};

fn stage(guest: &Party, bearer: &str) -> Value {
    let (out, err, status) = guest.plain(&["--json", "channel", "join-stage"], Some(bearer));
    assert_eq!(status, 0);
    assert!(err.is_empty());
    assert!(!out.contains(bearer));
    let answer: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(answer["ok"], true);
    answer["result"].clone()
}

#[test]
fn mcp_redeems_one_operator_approved_full_invitation() {
    let mut issuer = Party::new_with_suite("approved-full-issuer", Hybrid::ID);
    let mut guest = Party::new_with_suite("approved-full-guest", Hybrid::ID);
    issuer.start();
    guest.start();
    let channel = text(
        &issuer.json(&["channel", "create", "Full approval"]),
        "channel",
    );
    let publisher = text(&issuer.json(&["daemon", "status"]), "identity");
    let old_message = "Earlier private conversation";
    let earlier = text(
        &issuer.json(&["message", "send", &channel, old_message]),
        "id",
    );
    let guide_file = issuer.dir.join("guide.md");
    let markdown = "# Channel guide\nSend reviews to the build stream.";
    std::fs::write(&guide_file, markdown).unwrap();
    let revision = text(
        &issuer.json(&[
            "channel",
            "guide",
            "set",
            &channel,
            guide_file.to_str().unwrap(),
        ]),
        "id",
    );
    let bearer = text(
        &issuer.json(&["channel", "invite", &channel, "--history", "new"]),
        "invite",
    );
    assert!(bearer.len() > airc_api::text::compact::MAX_TOKEN_BYTES);
    let group = guest.json(&["channel", "create", "Helper's group"]);
    let mut mcp = Mcp::start(&guest);
    let helper = mcp.call("create_sub", json!({"channel": group["channel"]}));
    let helper = text(&helper, "identity");
    let peers = guest.json(&["peer", "list"]);
    let channels = guest.json(&["channel", "list"]);

    let staged = stage(&guest, &bearer);
    assert_eq!(staged["channel"], channel);
    assert_eq!(
        staged["identity"],
        mcp.call("status", json!({}))["identity"]
    );
    let approval = text(&staged, "approval");
    assert!(approval.starts_with("invite-ref:"));
    let (plain, err, status) = guest.plain(&["--plain", "channel", "join-stage"], Some(&bearer));
    assert_eq!(
        (plain, err, status),
        (format!("{approval}\n"), String::new(), 0)
    );
    assert_eq!(staged, stage(&guest, &bearer));

    let exact = json!({"approval": approval});
    for mut scoped in [
        Mcp::start_helper(&guest, &helper),
        Mcp::start_as(&guest, Some(&helper)),
    ] {
        assert_eq!(scoped.fails("join_approved", exact.clone()), "sub_identity");
        assert_eq!(scoped.close(), 0);
    }
    assert_eq!(
        mcp.fails("join", json!({"channel": bearer})),
        "invalid_argument"
    );
    for rejected in [&bearer, &format!("{approval}0")] {
        assert_eq!(
            mcp.fails("join_approved", json!({"approval": rejected})),
            "invitation_approval_refused"
        );
    }
    for secret in [&bearer, &approval] {
        let malformed = mcp.raw("join_approved", json!({(secret.as_str()): true}));
        assert_eq!(malformed["structuredContent"]["code"], "invalid_argument");
        assert!(!malformed.to_string().contains(secret));
    }
    assert_eq!(guest.json(&["peer", "list"]), peers);
    assert_eq!(guest.json(&["channel", "list"]), channels);
    let result = mcp.call("join_approved", exact.clone());
    assert_eq!(result["channel"], channel);
    assert_eq!(result["member"], false);
    assert_eq!(result["join_stage"], "contacting_issuer");
    assert!(!result.to_string().contains(&bearer));
    assert!(!result.to_string().contains(&approval));
    assert_eq!(
        mcp.fails("join_approved", exact),
        "invitation_approval_refused"
    );
    let deadline = Instant::now() + WAIT;
    let guide = loop {
        let channels = mcp.call("channels", json!({}));
        let admitted = channels["channels"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["channel"] == channel && item["member"] == true);
        if admitted {
            let guide = mcp.call("channel_guide", json!({ "channel": channel }));
            if guide["status"] == "available" {
                break guide;
            }
            assert_eq!(guide["status"], "pending");
            assert!(guide.get("revision").is_none() && guide.get("markdown").is_none());
        }
        assert!(
            Instant::now() < deadline,
            "the admitted guest can read the guide"
        );
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(guide["revision"], revision);
    assert_eq!(guide["markdown"], markdown);
    assert_eq!(guide["author"], publisher);
    assert_eq!(guide["owner"], publisher);
    let welcome = text(
        &issuer.json(&["message", "send", &channel, "Welcome to the group"]),
        "id",
    );
    let deadline = Instant::now() + WAIT;
    loop {
        let read = mcp.call("read", json!({ "channel": channel, "after": 0 }));
        let entries = read["items"].as_array().unwrap();
        assert!(entries.iter().all(|entry| entry["id"] != earlier));
        if entries.iter().any(|entry| entry["id"] == welcome) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the admitted guest can read new chat"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    let approved_again = text(&stage(&guest, &bearer), "approval");
    let result = guest.plain(
        &["--plain", "channel", "join-approved"],
        Some(&approved_again),
    );
    assert_eq!(result, (format!("{channel}\n"), String::new(), 0));
    assert_eq!(mcp.close(), 0);
}

#[test]
fn mcp_redeems_an_operator_approved_compact_invitation_after_restaging() {
    let mut issuer = Party::new_with_suite("approved-compact-issuer", Hybrid::ID);
    let mut guest = Party::new_with_suite("approved-compact-guest", Hybrid::ID);
    issuer.start();
    guest.start();
    let channel = text(
        &issuer.json(&["channel", "create", "Compact approval"]),
        "channel",
    );
    let bearer = text(
        &issuer.json(&["channel", "invite", &channel, "--compact"]),
        "invite",
    );
    let old = stage(&guest, &bearer);
    guest.stop();
    guest.start();
    let mut mcp = Mcp::start(&guest);
    assert_eq!(
        mcp.fails("join_approved", json!({"approval": old["approval"]})),
        "invitation_approval_refused"
    );
    assert_eq!(guest.json(&["channel", "list"])["channels"], json!([]));
    let fresh = stage(&guest, &bearer);
    assert_ne!(fresh["approval"], old["approval"]);
    let args = json!({"approval": fresh["approval"]});
    let admitted = mcp.call("join_approved", args.clone());
    assert_eq!(admitted["channel"], channel);
    assert_eq!(admitted["member"], false);
    assert_eq!(admitted["join_stage"], "contacting_issuer");
    assert_eq!(
        mcp.fails("join_approved", args),
        "invitation_approval_refused"
    );
    guest.until(&["channel", "list"], |r| r["channels"][0]["member"] == true);
    assert_eq!(mcp.close(), 0);
}

#[test]
fn compact_redemption_requires_a_live_approval_and_preserves_a_pending_join() {
    let mut issuer = Party::new_with_suite("approval-route-issuer", Hybrid::ID);
    let mut guest = Party::new_with_suite("approval-route-guest", Hybrid::ID);
    issuer.start();
    guest.start();
    let channel = text(
        &issuer.json(&["channel", "create", "Approval route"]),
        "channel",
    );
    let issue = || {
        text(
            &issuer.json(&["channel", "invite", &channel, "--compact"]),
            "invite",
        )
    };
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    let mut invite = compact::parse_invitation(&issue()).unwrap();
    invite.capability.direct = vec![socket.local_addr().unwrap()];
    invite.capability.relays.clear();
    let first = compact::invitation(&invite).unwrap();
    let replacement = issue();
    let approved = stage(&guest, &first);
    let other = stage(&guest, &replacement);
    let mut mcp = Mcp::start(&guest);
    invite.capability.expires_ms = airc_api::text::now_ms() + 1_500;
    let short = stage(&guest, &compact::invitation(&invite).unwrap());
    assert_eq!(
        mcp.fails("join_approved", json!({"approval": first})),
        "invitation_approval_refused"
    );
    assert_eq!(
        mcp.fails(
            "join_approved",
            json!({"approval": format!("{}0", text(&approved, "approval"))})
        ),
        "invitation_approval_refused"
    );
    let expiry = short["expires_ms"].as_u64().unwrap();
    std::thread::sleep(Duration::from_millis(
        expiry.saturating_sub(airc_api::text::now_ms()) + 25,
    ));
    assert_eq!(
        mcp.fails("join_approved", json!({"approval": short["approval"]})),
        "invitation_approval_refused"
    );
    let mut datagram = [0_u8; 2048];
    socket
        .set_read_timeout(Some(Duration::from_millis(2_500)))
        .unwrap();
    assert!(matches!(
        socket.recv(&mut datagram).unwrap_err().kind(),
        ErrorKind::WouldBlock | ErrorKind::TimedOut
    ));

    let mut second = Mcp::start(&guest);
    let exact = json!({"approval": approved["approval"]});
    let race = std::sync::Barrier::new(2);
    let answers = std::thread::scope(|scope| {
        let other_call = scope.spawn(|| {
            race.wait();
            second.raw("join_approved", exact.clone())
        });
        race.wait();
        let local = mcp.raw("join_approved", exact.clone());
        [local, other_call.join().unwrap()]
    });
    let accepted = answers
        .iter()
        .filter(|r| r["structuredContent"]["channel"] == channel)
        .count();
    let refused = answers
        .iter()
        .filter(|r| r["structuredContent"]["code"] == "invitation_approval_refused")
        .count();
    assert_eq!((accepted, refused), (1, 1));
    let guide = mcp.call("channel_guide", json!({ "channel": channel }));
    assert_eq!(guide["status"], "pending");
    for field in ["revision", "author", "owner", "markdown"] {
        assert!(guide.get(field).is_none(), "a pending guide omits {field}");
    }
    assert_eq!(second.close(), 0);
    assert_eq!(
        mcp.fails("join_approved", json!({"approval": other["approval"]})),
        "compact_pending"
    );
    assert_eq!(stage(&guest, &replacement), other);
    socket.set_read_timeout(Some(WAIT)).unwrap();
    assert!(socket.recv(&mut datagram).unwrap() > 0);
    assert_eq!(
        mcp.call("join_cancel", json!({"channel": channel}))["cancelled"],
        true
    );
    assert_eq!(mcp.close(), 0);
}
