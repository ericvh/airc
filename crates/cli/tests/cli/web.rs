//! The browser boundary against a running issuer and a separate native peer.
use crate::cases::crash;
use crate::common::{Party, invite_writer, text};
use airc_web::{Event, Offer, Operation as Op, Page, Request, Response, Status, Token};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;
use tungstenite::{Message, WebSocket, client::IntoClientRequest};

const ORIGIN: &str = "https://chat.example";
struct Browser(WebSocket<TcpStream>);

fn free_port() -> u16 {
    TcpListener::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn start(issuer: &mut Party) -> u16 {
    let port = free_port();
    issuer.start_with(&["--web-port", &port.to_string(), "--web-origin", ORIGIN]);
    port
}

impl Browser {
    fn connect(port: u16, origin: &str) -> Option<Self> {
        let stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut request = format!("ws://127.0.0.1:{port}/airc/v1")
            .into_client_request()
            .unwrap();
        request
            .headers_mut()
            .insert("origin", origin.parse().unwrap());
        tungstenite::client(request, stream)
            .ok()
            .map(|(ws, _)| Self(ws))
    }
    fn open(port: u16) -> (Self, Vec<Offer>) {
        let mut b = Self::connect(port, ORIGIN).unwrap();
        let Event::Offers(offers) = b.next() else {
            panic!()
        };
        (b, offers)
    }
    fn send(&mut self, op: Op) {
        self.0
            .send(Message::text(
                serde_json::to_string(&Request::V1(op)).unwrap(),
            ))
            .unwrap();
    }
    fn next(&mut self) -> Event {
        let bytes = self.0.read().unwrap().into_data();
        let Response::V1(event) = serde_json::from_slice(&bytes).unwrap();
        event
    }
    fn closed(&mut self) {
        match self.0.read() {
            Err(tungstenite::Error::Io(e)) => assert!(!matches!(
                e.kind(),
                std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
            )),
            Err(_) | Ok(Message::Close(_)) => {}
            _ => panic!("received data after invalidation"),
        }
    }
    fn authenticate(&mut self, token: Option<Token>, op: Op) -> (Token, Status) {
        self.send(op);
        let Event::Challenge(c) = self.next() else {
            panic!()
        };
        let token = token.unwrap_or_else(|| Token::generate(c.id).unwrap());
        self.send(Op::Proof {
            key: c.guest.as_ref().map(|_| token.public().unwrap()),
            signature: token.prove(ORIGIN, &c).unwrap(),
        });
        let Event::Status(status) = self.next() else {
            panic!()
        };
        (token, status)
    }
    fn page(&mut self) -> Page {
        self.send(Op::Read {
            before: None,
            sub: None,
        });
        let Event::Page(page) = self.next() else {
            panic!()
        };
        page
    }
}

#[test]
fn browser_writer_and_guest_use_distinct_epochs_and_fixed_deadlines() {
    let mut issuer = Party::new("web-issuer");
    let port = start(&mut issuer);
    assert!(Browser::connect(port, "https://other.example").is_none());
    let group = text(&issuer.json(&["channel", "create", "browser"]), "channel");
    let mut peer = Party::new("web-peer");
    peer.start();
    invite_writer(&issuer, &peer, &group);
    let contact = text(&peer.json(&["daemon", "status"]), "contact");
    let direct = text(
        &issuer.json(&["message", "dm", &contact, "private"]),
        "channel",
    );
    assert_eq!(
        issuer.error(&[
            "web",
            "offer",
            &direct,
            "--origin",
            ORIGIN,
            "--allow-anonymous"
        ]),
        ("web_refused".into(), 1)
    );
    let helper = text(&issuer.json(&["sub", "create", &group]), "identity");
    let old = text(
        &issuer.json(&["message", "send", &group, "earlier chat"]),
        "id",
    );
    let registration = issuer.json(&["web", "issue", &helper, "--origin", ORIGIN]);
    let (mut writer, offers) = Browser::open(port);
    assert!(offers.is_empty());
    let token = Token::parse(&text(&registration, "token")).unwrap();
    let login = Op::Login { id: token.id };
    let (_, session) = writer.authenticate(Some(token), login);
    assert!(session.writer);
    assert_eq!(session.identity, helper);
    assert_eq!(writer.page().messages[0].id, old);
    issuer.json(&[
        "web",
        "offer",
        &group,
        "--origin",
        ORIGIN,
        "--allow-anonymous",
    ]);
    let (mut guest, offers) = Browser::open(port);
    let (token, status) = guest.authenticate(None, Op::Guest { id: offers[0].id });
    assert!(status.guest && !status.writer);
    let page = guest.page();
    assert!(page.messages.is_empty());
    let send = || Op::Send {
        text: "after grant".into(),
        idem: [7; 16],
        reply: Some(old.clone()),
        sub: None,
    };
    guest.send(send());
    assert!(matches!(guest.next(), Event::Refused));
    guest.send(Op::Follow {
        cursor: page.cursor,
        before: None,
        sub: None,
    });
    guest.send(Op::Status {});
    assert!(matches!(guest.next(), Event::Status(current) if current == status));
    writer.send(send());
    assert!(matches!(writer.next(), Event::Sent));
    let Event::Page(page) = guest.next() else {
        panic!()
    };
    assert_eq!(page.messages.len(), 1);
    assert!(page.messages[0].reply.is_none());
    assert_eq!(page.messages[0].author, helper);
    assert_eq!(writer.page().messages[1].reply.as_ref().unwrap().0, old);
    peer.until(&["message", "read", &group, "--after", "0"], |r| {
        r["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["author"] == helper && m["text"] == "after grant")
    });
    issuer.json(&["message", "edit", &group, &old, "revised chat"]);
    assert_eq!(
        writer.page().messages[1].reply.as_ref().unwrap().1,
        "revised chat"
    );
    assert_eq!(guest.page().cursor, page.cursor);
    issuer.json(&["message", "retract", &group, &old]);
    let visible = writer.page();
    assert_eq!(visible.messages.len(), 1);
    assert!(visible.messages[0].reply.is_none());
    assert_eq!(guest.page().cursor, page.cursor);
    issuer.json(&["web", "revoke", &text(&registration, "id")]);
    writer.closed();
    issuer.stop();
    let port = start(&mut issuer);
    let (mut resumed, _) = Browser::open(port);
    let login = Op::Login { id: token.id };
    let (_, resumed_status) = resumed.authenticate(Some(token), login);
    assert_eq!(status.expires_ms, resumed_status.expires_ms);
    assert_eq!(resumed.page().messages.len(), 1);
    issuer.json(&["web", "withdraw", &group]);
    resumed.closed();
    issuer.until(&["sub", "list"], |r| {
        r["subs"].as_array().unwrap().len() == 1
    });
}

#[test]
fn browser_retracted_anchor_and_reply_keep_the_session_live() {
    let mut issuer = Party::new("web-retractions");
    let port = start(&mut issuer);
    let group = text(
        &issuer.json(&["channel", "create", "retractions"]),
        "channel",
    );
    let helper = text(&issuer.json(&["sub", "create", &group]), "identity");
    let registration = issuer.json(&["web", "issue", &helper, "--origin", ORIGIN]);
    let (mut writer, _) = Browser::open(port);
    let token = Token::parse(&text(&registration, "token")).unwrap();
    let login = Op::Login { id: token.id };
    let (_, status) = writer.authenticate(Some(token), login);

    for i in 0..51 {
        issuer.json(&["message", "send", &group, &format!("line {i}")]);
    }
    let latest = writer.page();
    assert!(latest.more);
    assert_eq!(latest.messages.len(), 50);
    let anchor = &latest.messages[0].id;
    writer.send(Op::Read {
        before: Some(anchor.clone()),
        sub: None,
    });
    let Event::Page(older) = writer.next() else {
        panic!("expected the earlier page")
    };
    assert_eq!(older.messages.len(), 1);
    assert_eq!(older.messages[0].text, "line 0");
    writer.send(Op::Follow {
        cursor: older.cursor,
        before: Some(anchor.clone()),
        sub: None,
    });
    // Status confirms the follow was processed without cancelling it.
    writer.send(Op::Status {});
    assert!(matches!(writer.next(), Event::Status(_)));
    issuer.json(&["message", "retract", &group, anchor]);
    assert!(matches!(writer.next(), Event::Refused));

    let page = writer.page();
    assert!(!page.more);
    assert_eq!(page.messages.len(), 50);
    let target = &page.messages.last().unwrap().id;
    writer.send(Op::Follow {
        cursor: page.cursor,
        before: None,
        sub: None,
    });
    issuer.json(&["message", "retract", &group, target]);
    assert!(matches!(writer.next(), Event::Page(_)));
    writer.send(Op::Send {
        text: "draft".into(),
        idem: [17; 16],
        reply: Some(target.clone()),
        sub: None,
    });
    assert!(matches!(writer.next(), Event::Refused));
    let refreshed = writer.page();
    assert_eq!(refreshed.messages.len(), 49);
    writer.send(Op::Follow {
        cursor: refreshed.cursor,
        before: None,
        sub: None,
    });
    issuer.json(&["message", "send", &group, "still live"]);
    let Event::Page(update) = writer.next() else {
        panic!("expected live chat")
    };
    assert_eq!(update.messages.last().unwrap().text, "still live");

    let anchor = &update.messages[0].id;
    writer.send(Op::Follow {
        cursor: update.cursor,
        before: None,
        sub: None,
    });
    issuer.json(&["message", "retract", &group, anchor]);
    assert!(matches!(writer.next(), Event::Page(_)));
    // The browser can have queued a read while that follow page was
    // in flight. Its refusal must arrive before the status confirmation.
    writer.send(Op::Read {
        before: Some(anchor.clone()),
        sub: None,
    });
    writer.send(Op::Status {});
    assert!(matches!(writer.next(), Event::Refused));
    assert!(matches!(writer.next(), Event::Status(current) if current == status));
}

#[test]
fn browser_idle_tabs_expire_together_and_a_proof_does_not_cross_connections() {
    let mut issuer = Party::new("web-expiry");
    let port = start(&mut issuer);
    let group = text(&issuer.json(&["channel", "create", "expiry"]), "channel");
    issuer.json(&[
        "web",
        "offer",
        &group,
        "--ttl",
        "3",
        "--origin",
        ORIGIN,
        "--allow-anonymous",
    ]);
    let (mut first, offers) = Browser::open(port);
    let (token, status) = first.authenticate(None, Op::Guest { id: offers[0].id });
    let (mut second, _) = Browser::open(port);
    let (mut third, _) = Browser::open(port);
    for client in [&mut second, &mut third] {
        client.send(Op::Login { id: token.id });
    }
    let Event::Challenge(c) = second.next() else {
        panic!()
    };
    assert!(matches!(third.next(), Event::Challenge(_)));
    for client in [&mut third, &mut second] {
        client.send(Op::Proof {
            key: None,
            signature: token.prove(ORIGIN, &c).unwrap(),
        });
    }
    third.closed();
    let Event::Status(again) = second.next() else {
        panic!()
    };
    assert_eq!(again.expires_ms, status.expires_ms);
    first.closed();
    second.closed();
    assert!(airc_api::text::now_ms() >= status.expires_ms);
    issuer.until(&["sub", "list"], |r| r["subs"] == serde_json::json!([]));
}

fn start_crash_daemon(issuer: &mut Party, event: &str) -> u16 {
    let port = free_port();
    crash::start_browser(issuer, event, port, ORIGIN);
    port
}

#[test]
fn browser_withdrawal_is_durable_before_failed_key_cleanup() {
    use airc_proto::{AclOp, Body, Envelope};
    use std::fs;

    let mut issuer = Party::new("web-cleanup");
    let port = start_crash_daemon(&mut issuer, "web_key_removal_pending");
    let group = text(
        &issuer.json(&["channel", "create", "cleanup", "--max-subs", "8"]),
        "channel",
    );
    let offer = [
        "web",
        "offer",
        &group,
        "--origin",
        ORIGIN,
        "--allow-anonymous",
    ];
    issuer.json(&offer);
    let (mut guest, offers) = Browser::open(port);
    let (token, status) = guest.authenticate(None, Op::Guest { id: offers[0].id });

    // Make atomic replacement fail, then stop at the failure before another flush.
    let paths = airc_state::Paths::at(&issuer.dir);
    let saved = issuer.dir.join("saved-subs.json");
    fs::rename(paths.subs(), &saved).unwrap();
    fs::create_dir(paths.subs()).unwrap();
    let _ = issuer.run(&["web", "withdraw", &group]);
    assert_eq!(issuer.daemon_exit().code(), Some(crash::STOPPED));
    fs::remove_dir(paths.subs()).unwrap();
    fs::rename(saved, paths.subs()).unwrap();

    let removals = || {
        let (_journal, contents) = airc_daemon::state::Journal::open(&paths).unwrap();
        let registry = airc_crypto::Registry::default();
        let rows = contents.rows.as_deref().unwrap();
        contents
            .records
            .iter()
            .filter_map(|record| record.envelope_in(rows))
            .map(|signed| Envelope::open(&signed, &registry).unwrap())
            .filter(|opened| {
                matches!(&opened.envelope.body, Body::Acl(AclOp::Revoke { subject, .. })
                if airc_api::text::identity(subject) == status.identity)
            })
            .map(|opened| opened.id)
            .collect::<Vec<_>>()
    };
    let signed = removals();
    assert_eq!(signed.len(), 1, "removal must precede helper file cleanup");
    let port = start(&mut issuer);
    assert_eq!(issuer.json(&["sub", "list"])["subs"], serde_json::json!([]));
    let (mut old, offers) = Browser::open(port);
    assert!(offers.is_empty());
    old.send(Op::Login { id: token.id });
    let Event::Challenge(c) = old.next() else {
        panic!()
    };
    old.send(Op::Proof {
        key: None,
        signature: token.prove(ORIGIN, &c).unwrap(),
    });
    old.closed();
    issuer.json(&offer);
    fill_offer(&issuer, port, 0);
    issuer.stop();
    assert_eq!(removals(), signed, "retry must not sign another removal");
}

#[test]
fn browser_restart_discards_staging_and_recovers_only_a_committed_guest() {
    for event in [
        "web_seat_pending",
        "web_helper_staged",
        "web_grant_committing",
        "web_grant_committed",
    ] {
        let mut issuer = Party::new("guest-recovery");
        let port = start_crash_daemon(&mut issuer, event);
        let group = text(
            &issuer.json(&["channel", "create", "guest-recovery", "--max-subs", "8"]),
            "channel",
        );
        issuer.json(&[
            "web",
            "offer",
            &group,
            "--origin",
            ORIGIN,
            "--allow-anonymous",
        ]);
        let (mut b, offers) = Browser::open(port);
        b.send(Op::Guest { id: offers[0].id });
        let Event::Challenge(c) = b.next() else {
            panic!()
        };
        let token = Token::generate(c.id).unwrap();
        b.send(Op::Proof {
            key: Some(token.public().unwrap()),
            signature: token.prove(ORIGIN, &c).unwrap(),
        });
        b.closed();
        assert_eq!(issuer.daemon_exit().code(), Some(crash::STOPPED));
        let port = start(&mut issuer);
        let committed = event == "web_grant_committed";
        assert_eq!(
            issuer.json(&["sub", "list"])["subs"]
                .as_array()
                .unwrap()
                .len(),
            usize::from(committed)
        );
        let (mut reconnect, _) = Browser::open(port);
        reconnect.send(Op::Login { id: token.id });
        let Event::Challenge(fresh) = reconnect.next() else {
            panic!()
        };
        reconnect.send(Op::Proof {
            key: None,
            signature: token.prove(ORIGIN, &fresh).unwrap(),
        });
        if committed {
            let Event::Status(status) = reconnect.next() else {
                panic!()
            };
            assert!(status.guest && !status.writer);
            assert_eq!(
                issuer.error(&["web", "issue", &status.identity, "--origin", ORIGIN]),
                ("web_refused".into(), 1)
            );
        } else {
            reconnect.closed();
        }
        fill_offer(&issuer, port, usize::from(committed));
        issuer.json(&["web", "withdraw", &group]);
        issuer.until(&["sub", "list"], |r| r["subs"] == serde_json::json!([]));
    }
}

#[test]
fn browser_quiet_offer_is_silent_and_still_enables_guests() {
    let mut issuer = Party::new("web-quiet");
    let port = start(&mut issuer);
    let group = text(&issuer.json(&["channel", "create", "quiet"]), "channel");
    issuer
        .assert(
            &[
                "--quiet",
                "web",
                "offer",
                &group,
                "--origin",
                ORIGIN,
                "--allow-anonymous",
            ],
            None,
        )
        .success()
        .stdout("")
        .stderr("");
    let (_, offers) = Browser::open(port);
    assert_eq!(offers[0].group, group);
}

#[test]
fn browser_capacity_survives_turnover_and_restart() {
    let mut issuer = Party::new("browser-capacity");
    let mut port = start(&mut issuer);
    let group = text(
        &issuer.json(&["channel", "create", "capacity", "--max-subs", "8"]),
        "channel",
    );
    let offer = [
        "web",
        "offer",
        &group,
        "--origin",
        ORIGIN,
        "--allow-anonymous",
    ];
    for _ in 0..2 {
        issuer.json(&offer);
        fill_offer(&issuer, port, 0);
        issuer.json(&["web", "withdraw", &group]);
        issuer.until(&["sub", "list"], |r| r["subs"] == serde_json::json!([]));
        issuer.stop();
        port = start(&mut issuer);
    }
    issuer.json(&offer);
    expect_full(port);
    assert_eq!(issuer.json(&["sub", "list"])["subs"], serde_json::json!([]));
}

fn fill_offer(issuer: &Party, port: u16, occupied: usize) {
    for _ in occupied..4 {
        let (mut guest, offers) = Browser::open(port);
        guest.authenticate(None, Op::Guest { id: offers[0].id });
        guest.send(Op::Logout {});
        guest.closed();
    }
    assert_eq!(
        issuer.json(&["sub", "list"])["subs"]
            .as_array()
            .unwrap()
            .len(),
        4
    );
    expect_full(port);
}

fn expect_full(port: u16) {
    let (mut guest, offers) = Browser::open(port);
    guest.send(Op::Guest { id: offers[0].id });
    let Event::Challenge(c) = guest.next() else {
        panic!()
    };
    let token = Token::generate(c.id).unwrap();
    guest.send(Op::Proof {
        key: Some(token.public().unwrap()),
        signature: token.prove(ORIGIN, &c).unwrap(),
    });
    guest.closed();
}

#[test]
fn browser_archive_refreshes_regular_history_and_deletion_retires_it() {
    let mut issuer = Party::new("browser-close");
    let port = start(&mut issuer);
    let group = text(&issuer.json(&["channel", "create", "closing"]), "channel");
    let helper = text(&issuer.json(&["sub", "create", &group]), "identity");
    let registration = issuer.json(&["web", "issue", &helper, "--origin", ORIGIN]);
    issuer.json(&[
        "web",
        "offer",
        &group,
        "--origin",
        ORIGIN,
        "--allow-anonymous",
    ]);
    let (mut guest, offers) = Browser::open(port);
    let (guest_token, _) = guest.authenticate(None, Op::Guest { id: offers[0].id });
    issuer.json(&["message", "send", &group, "included"]);
    for action in ["archive", "delete"] {
        let draft = issuer.dir.join(format!("{action}.json"));
        let proof = issuer.dir.join(format!("{action}.proof"));
        let (draft, proof) = (draft.to_str().unwrap(), proof.to_str().unwrap());
        issuer.json(&["channel", action, &group, "--out", draft]);
        issuer.stop();
        issuer.json(&[
            "channel",
            "lifecycle-approve",
            action,
            "--draft",
            draft,
            "--confirm",
            &group,
            "--complete",
            "--to",
            proof,
        ]);
        let port = start(&mut issuer);
        let (mut writer, _) = Browser::open(port);
        let token = Token::parse(&text(&registration, "token")).unwrap();
        let login = Op::Login { id: token.id };
        let (_, status) = writer.authenticate(Some(token), login);
        assert_eq!(status.archived, action == "delete");
        let mut guest = if action == "archive" {
            let (mut guest, _) = Browser::open(port);
            let token = Token::parse(&guest_token.export()).unwrap();
            let login = Op::Login { id: token.id };
            guest.authenticate(Some(token), login);
            issuer.json(&["message", "send", &group, "excluded"]);
            assert_eq!(writer.page().messages.len(), 2);
            Some(guest)
        } else {
            None
        };
        issuer.json(&[
            "channel",
            action,
            &group,
            "--proof",
            proof,
            "--confirm",
            &group,
        ]);
        if let Some(guest) = guest.as_mut() {
            guest.closed();
            let Event::Status(status) = writer.next() else {
                panic!()
            };
            assert!(status.archived && !status.writer);
            let page = writer.page();
            assert_eq!(page.messages.len(), 1);
            assert_eq!(page.messages[0].text, "included");
            writer.send(Op::Send {
                text: "refused".into(),
                idem: [22; 16],
                reply: None,
                sub: None,
            });
            assert!(matches!(writer.next(), Event::Refused));
        } else {
            writer.closed();
            assert_eq!(
                issuer.json(&["web", "list"])["entries"],
                serde_json::json!([])
            );
        }
    }
}
