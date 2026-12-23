//! Launcher stdio and admission lifetime against a real shared daemon.

use std::io::ErrorKind;
use std::process::Stdio;
use std::time::{Duration, Instant};

use crate::common::{Party, WAIT, eventually, process::LineProcess, text};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt, BufReader};

struct HelperRelay(LineProcess);

impl HelperRelay {
    fn start(parent: &Party, helper: &str) -> Self {
        let mut command = parent.command(&["sub", "connect", helper]);
        command.stdin(Stdio::piped());
        let mut relay = Self(LineProcess::spawn(command));
        assert_eq!(
            relay.call(json!({"op": "status"}))["result"]["identity"],
            helper
        );
        relay
    }

    fn send(&mut self, request: Value) {
        self.0
            .write_before(format!("{request}\n").as_bytes(), Instant::now() + WAIT)
            .unwrap();
    }

    fn call(&mut self, request: Value) -> Value {
        self.send(request);
        serde_json::from_str(&self.0.read_before(Instant::now() + WAIT).unwrap()).unwrap()
    }

    fn expect_waiting(&mut self, until: Instant) {
        assert_eq!(
            self.0.read_before(until).unwrap_err().kind(),
            ErrorKind::TimedOut
        );
    }

    fn expect_closed(mut self, deadline: Instant) {
        assert_eq!(
            self.0.read_before(deadline).unwrap_err().kind(),
            ErrorKind::UnexpectedEof
        );
        assert!(self.0.wait().unwrap().success());
        assert!(self.0.stderr().unwrap().is_empty());
    }
}

fn create_channel(parent: &Party, name: &str) -> String {
    text(&parent.json(&["channel", "create", name]), "channel")
}

fn wait_for_chat(channel: &str) -> Value {
    json!({"op": "message_read", "channel": channel, "after": 100_000, "wait_ms": 60_000})
}

#[test]
fn bound_helpers_share_the_daemon_and_revocation_closes_only_their_connection() {
    let mut parent = Party::new("bound-parent");
    parent.start();
    let first_group = create_channel(&parent, "build");
    let second_group = create_channel(&parent, "review");
    let a = text(&parent.json(&["sub", "create", &first_group]), "identity");
    let b = text(&parent.json(&["sub", "create", &second_group]), "identity");
    let primary = text(&parent.json(&["daemon", "status"]), "identity");
    assert_eq!(
        parent.error(&["sub", "connect", &primary]),
        ("unknown_identity".into(), 1)
    );
    assert_eq!(
        parent.error(&["--as", &a, "sub", "connect", &b]),
        ("invalid_argument".into(), 1)
    );

    let mut first = HelperRelay::start(&parent, &a);
    let mut second = HelperRelay::start(&parent, &b);
    for (relay, helper, group, outside) in [
        (&mut first, &a, &first_group, &second_group),
        (&mut second, &b, &second_group, &first_group),
    ] {
        let inspection = relay.call(json!({"op": "daemon_activity"}));
        assert_eq!(inspection["error"]["code"], "sub_identity");
        let listed = relay.call(json!({"op": "channel_list"}));
        let channels = listed["result"]["channels"].as_array().unwrap();
        assert_eq!(channels.len(), 1);
        assert_eq!(channels[0]["channel"], *group);
        let write =
            relay.call(json!({"op": "message_send", "channel": group, "text": "from the helper"}));
        assert_eq!(write["ok"], true, "{write}");
        let id = text(&write["result"], "id");
        assert_eq!(
            parent.json(&["message", "fetch", group, &id])["author"],
            *helper
        );
        assert_eq!(
            relay.call(json!({"op": "message_read", "channel": group, "limit": 101}))["error"]["code"],
            "invalid_argument"
        );
        assert_eq!(
            relay.call(json!({"op": "channel_members", "channel": outside}))["error"]["code"],
            "unknown_channel"
        );
        for identity in [&primary, &a, &b] {
            assert_eq!(
                relay.call(json!({"op": "status", "as": identity}))["error"]["code"],
                "invalid_request"
            );
        }
        for privileged in [
            json!({"op": "stop"}),
            json!({"op": "sub_bind", "identity": &b}),
            json!({"op": "sub_create", "channel": group}),
        ] {
            assert_eq!(relay.call(privileged)["error"]["code"], "sub_identity");
        }
    }

    first.send(wait_for_chat(&first_group));
    first.expect_waiting(Instant::now() + Duration::from_millis(100));
    let keys = parent.dir.join("subs.json");
    let stale_keys = std::fs::read(&keys).unwrap();
    parent.json(&["sub", "remove", &first_group, &a]);
    first.expect_closed(Instant::now() + Duration::from_secs(3));
    assert_eq!(
        parent.error(&["sub", "connect", &a]),
        ("unknown_identity".into(), 1)
    );
    assert_eq!(
        second.call(json!({"op": "status"}))["result"]["identity"],
        b
    );
    assert_eq!(parent.json(&["daemon", "status"])["identity"], primary);
    drop(second);
    parent.stop();

    // A crash can leave the old key file beside a committed removal.
    std::fs::write(&keys, stale_keys).unwrap();
    parent.start();
    let held = parent.json(&["sub", "list"]);
    assert_eq!(held["subs"].as_array().unwrap().len(), 1);
    assert_eq!(held["subs"][0]["identity"], b);
    assert_eq!(
        parent.error(&["sub", "connect", &a]),
        ("unknown_identity".into(), 1)
    );
    parent.stop();
}

#[test]
fn a_bound_connection_follows_renewal_then_closes_at_expiry() {
    let mut parent = Party::new("bound-expiry");
    parent.start();
    let group = create_channel(&parent, "expiry");
    let granted = parent.json(&["sub", "create", &group, "--ttl", "6"]);
    let old_end = Instant::now() + Duration::from_millis(granted["remaining_ms"].as_u64().unwrap());
    let helper = text(&granted, "identity");
    let mut bound = HelperRelay::start(&parent, &helper);
    let renewed = parent.json(&["sub", "renew", &group, &helper, "--ttl", "9"]);
    let new_end = Instant::now() + Duration::from_millis(renewed["remaining_ms"].as_u64().unwrap());
    assert!(renewed["expires_ms"].as_u64() > granted["expires_ms"].as_u64());
    bound.send(wait_for_chat(&group));
    bound.expect_waiting(old_end + Duration::from_millis(200));
    bound.expect_waiting(new_end.checked_sub(Duration::from_millis(500)).unwrap());
    bound.expect_closed(new_end + Duration::from_secs(2));
    assert_eq!(
        parent.error(&["sub", "connect", &helper]),
        ("unknown_identity".into(), 1)
    );
    assert!(parent.json(&["daemon", "status"])["identity"].is_string());
    parent.stop();
}

#[test]
fn removal_ends_the_relay_even_when_the_helper_leaves_output_unread() {
    let mut parent = Party::new("blocked-output");
    parent.start();
    let group = create_channel(&parent, "blocked");
    let helper = text(&parent.json(&["sub", "create", &group]), "identity");
    let paths = airc_state::Paths::at(&parent.dir);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let (mut input, requests) = tokio::io::duplex(128);
        let (responses, mut output) = tokio::io::duplex(1);
        let identity = helper.clone();
        let relay_paths = paths.clone();
        let relay = tokio::spawn(async move {
            airc_api::client::relay_helper(
                &relay_paths,
                &identity,
                BufReader::new(requests),
                responses,
            )
            .await
        });
        input.write_all(b"{\"op\":\"status\"}\n").await.unwrap();
        assert_eq!(
            tokio::time::timeout(WAIT, output.read_u8())
                .await
                .unwrap()
                .unwrap(),
            b'{'
        );
        tokio::time::timeout(
            WAIT,
            airc_api::client::call(
                &paths,
                &airc_api::api::Request::ChannelRevoke(airc_api::api::op::ChannelRevoke {
                    channel: group,
                    identity: helper,
                    idem: None,
                }),
            ),
        )
        .await
        .unwrap()
        .unwrap();
        tokio::time::timeout(Duration::from_secs(3), relay)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
    });
    parent.stop();
}

#[test]
fn a_disconnected_helper_cannot_acknowledge_messages_that_arrive_later() {
    let mut parent = Party::new("helper-disconnect");
    parent.start();
    let group = create_channel(&parent, "disconnect");
    let helper = text(&parent.json(&["sub", "create", &group]), "identity");
    let mut relay = HelperRelay::start(&parent, &helper);
    let initial = relay.call(json!({"op": "message_read", "channel": &group}));
    assert_eq!(initial["ok"], true);
    relay.send(json!({
        "op": "message_read", "channel": &group, "after": initial["result"]["next"],
        "ack": true, "wait_ms": 60_000,
    }));
    relay.expect_waiting(Instant::now() + Duration::from_millis(250));
    drop(relay);

    let sent = parent.json(&["message", "send", &group, "after disconnect"]);
    let until = Instant::now() + Duration::from_millis(300);
    // An abandoned wait must neither consume the new entry nor move its cursor.
    loop {
        let read = parent.json(&["--as", &helper, "message", "read", &group]);
        assert_eq!(read["cursor"], initial["result"]["cursor"]);
        assert!(
            read["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["id"] == sent["id"]),
            "{read}"
        );
        if Instant::now() >= until {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    parent.stop();
}

#[test]
fn an_oversized_frame_ends_the_relay_before_the_next_request() {
    let mut parent = Party::new("large-helper-frame");
    parent.start();
    let group = create_channel(&parent, "large-frame");
    let helper = text(&parent.json(&["sub", "create", &group]), "identity");
    let mut input = " ".repeat(9 * 1024 * 1024);
    input.push_str("\n{\"op\":\"status\"}\n");
    let (stdout, stderr, exit) = parent.plain(&["sub", "connect", &helper], Some(&input));
    assert_eq!((stdout.as_str(), exit), ("", 1));
    assert!(
        stderr.contains("the helper request exceeds the local API line limit"),
        "{stderr}"
    );
    parent.stop();
}

/// The local API request line limit, newline included.
#[cfg(unix)]
const MAX_REQUEST_LINE: usize = 9 * 1024 * 1024;

/// A `status` request padded with spaces to `length` bytes, newline included.
#[cfg(unix)]
fn padded_status(length: usize) -> Vec<u8> {
    let mut line = br#"{"op":"status"}"#.to_vec();
    line.resize(length - 1, b' ');
    line.push(b'\n');
    line
}

#[cfg(unix)]
#[test]
fn an_owner_connection_accepts_a_line_of_the_limit_and_closes_on_a_longer_one() {
    use std::io::{BufRead, Read, Write};
    use std::os::unix::net::UnixStream;

    let mut parent = Party::new("owner-line-limit");
    parent.start();
    let socket = airc_state::Paths::at(&parent.dir).socket();
    let mut stream = UnixStream::connect(&socket).unwrap();
    stream.set_read_timeout(Some(WAIT)).unwrap();
    stream.write_all(&padded_status(MAX_REQUEST_LINE)).unwrap();
    let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
    let mut answer = String::new();
    reader.read_line(&mut answer).unwrap();
    let answer: Value = serde_json::from_str(&answer).unwrap();
    assert_eq!(answer["ok"], true, "{answer}");

    let mut over = padded_status(MAX_REQUEST_LINE + 1);
    over.extend_from_slice(b"{\"op\":\"status\"}\n");
    // The daemon closes the connection without reading the rest.
    let _ = stream.write_all(&over);
    let mut rest = Vec::new();
    match reader.read_to_end(&mut rest) {
        Ok(_) => assert!(rest.is_empty(), "{}", String::from_utf8_lossy(&rest)),
        Err(error) => assert_eq!(error.kind(), ErrorKind::ConnectionReset),
    }
    // The daemon keeps serving other connections.
    parent.json(&["daemon", "status"]);
    parent.stop();
}

#[test]
fn a_newer_secret_file_cannot_extend_the_last_durable_admission() {
    let mut parent = Party::new("renewal-recovery");
    parent.start();
    let group = create_channel(&parent, "renewal");
    let grant = parent.json(&["sub", "create", &group, "--ttl", "20"]);
    let helper = text(&grant, "identity");
    parent.stop();
    let journal = airc_state::Paths::at(&parent.dir).journal();
    let older_journal = std::fs::read(&journal).unwrap();

    parent.start();
    let renewal = parent.json(&["sub", "renew", &group, &helper, "--ttl", "60"]);
    assert!(renewal["expires_ms"].as_u64() > grant["expires_ms"].as_u64());
    parent.stop();

    // Reproduce a crash after persisting the newer chain but before its
    // grant reached the journal. The previous admission is still usable.
    std::fs::write(&journal, older_journal).unwrap();
    parent.start();
    let mut relay = HelperRelay::start(&parent, &helper);
    assert_eq!(
        relay.call(json!({"op": "status"}))["result"]["sub"]["expires_ms"],
        grant["expires_ms"]
    );
    drop(relay);
    parent.stop();
}

/// Open connections and the budget, as `daemon status` reports them.
#[cfg(unix)]
fn local_connections(parent: &Party) -> (u64, u64) {
    let status = parent.json(&["daemon", "status"]);
    let budget = &status["local_connections"];
    (
        budget["open"].as_u64().unwrap(),
        budget["limit"].as_u64().unwrap(),
    )
}

#[cfg(unix)]
fn wait_for_local_connections(parent: &Party, expected: (u64, u64), what: &str) {
    eventually(
        what,
        || local_connections(parent) == expected,
        || {
            format!(
                "expected {expected:?}, found {:?}",
                local_connections(parent)
            )
        },
    );
}

/// A connection that keeps its place and reads the connection count over
/// itself. A `daemon status` process has a connection of its own, which the
/// daemon may still count after the process has exited. A connection opened
/// in that moment as the 64th gets a place of the reserve instead.
#[cfg(unix)]
struct Observer(std::io::BufReader<std::os::unix::net::UnixStream>);

#[cfg(unix)]
impl Observer {
    fn connect(socket: &std::path::Path) -> Self {
        let stream = std::os::unix::net::UnixStream::connect(socket).unwrap();
        stream.set_read_timeout(Some(WAIT)).unwrap();
        Self(std::io::BufReader::new(stream))
    }

    /// Open connections, this one included.
    fn open(&mut self) -> u64 {
        use std::io::{BufRead, Write};

        self.0
            .get_mut()
            .write_all(b"{\"op\":\"status\"}\n")
            .unwrap();
        let mut answer = String::new();
        self.0.read_line(&mut answer).unwrap();
        let answer: Value = serde_json::from_str(&answer).unwrap();
        answer["result"]["local_connections"]["open"]
            .as_u64()
            .unwrap()
    }

    fn wait_for_open(&mut self, expected: u64, what: &str) {
        let last = std::cell::Cell::new(0);
        eventually(
            what,
            || {
                last.set(self.open());
                last.get() == expected
            },
            || format!("expected {expected} open, found {}", last.get()),
        );
    }
}

#[cfg(unix)]
#[test]
fn status_and_stop_answer_with_the_connection_budget_used_up() {
    use std::io::Write;
    use std::os::unix::net::UnixStream;

    let mut parent = Party::new("budget");
    parent.start();
    let group = create_channel(&parent, "budget");
    let helper = text(&parent.json(&["sub", "create", &group]), "identity");
    let relay = HelperRelay::start(&parent, &helper);
    let socket = parent.dir.join("daemon.sock");
    let mut observer = Observer::connect(&socket);
    // The relay's bound connection and the observer's. The connections of
    // the commands above are gone, so each one opened next takes a place.
    observer.wait_for_open(2, "the first helper was not counted alone");

    // A connection that sends one request and reads no answer keeps its
    // place; one that sends none gives it back after 5 s.
    let connect = || {
        let mut stream = UnixStream::connect(&socket).unwrap();
        stream.write_all(b"{\"op\":\"status\"}\n").unwrap();
        stream
    };
    let mut idle: Vec<UnixStream> = (0..62).map(|_| connect()).collect();
    observer.wait_for_open(64, "idle connections were not counted");
    // Every place is taken: status still answers, other requests fail.
    assert_eq!(local_connections(&parent), (64, 64));
    assert_eq!(
        parent.error(&["channel", "list"]),
        ("connection_limit".into(), 1)
    );
    let (stdout, _, code) = parent.plain(&["--plain", "channel", "list"], None);
    assert_eq!((stdout.as_str(), code), ("", 1));

    // Revoking the helper closes its connection and frees its place.
    idle.pop();
    observer.wait_for_open(63, "the closed connection's place was not freed");
    parent.json(&["sub", "remove", &group, &helper]);
    relay.expect_closed(Instant::now() + Duration::from_secs(3));
    observer.wait_for_open(62, "the helper's place was not freed");
    drop(idle);
    observer.wait_for_open(1, "closed connections were not freed");

    // With every place taken again, stop still stops the daemon.
    let _idle: Vec<UnixStream> = (0..63).map(|_| connect()).collect();
    observer.wait_for_open(64, "idle connections were not counted again");
    assert_eq!(
        parent.error(&["channel", "list"]),
        ("connection_limit".into(), 1)
    );
    parent.json(&["daemon", "stop"]);
    assert!(parent.daemon_exit().success());
}

#[cfg(unix)]
#[test]
fn a_silent_connection_and_extra_bound_connections_take_no_place() {
    use std::io::Read;
    use std::os::unix::net::UnixStream;

    let mut parent = Party::new("budget-silent");
    parent.start();
    let group = create_channel(&parent, "silent");
    let helper = text(&parent.json(&["sub", "create", &group]), "identity");

    // A connection that sends no request is closed after 5 s.
    let opened = Instant::now();
    let mut silent = UnixStream::connect(parent.dir.join("daemon.sock")).unwrap();
    silent
        .set_read_timeout(Some(Duration::from_secs(15)))
        .unwrap();
    let mut byte = [0u8; 1];
    assert_eq!(silent.read(&mut byte).unwrap(), 0);
    let waited = opened.elapsed();
    assert!(
        waited >= Duration::from_secs(4) && waited < Duration::from_secs(10),
        "{waited:?}"
    );
    wait_for_local_connections(
        &parent,
        (1, 64),
        "the silent connection's place was not freed",
    );

    // A helper holds at most four bound connections.
    let relays: Vec<_> = (0..4)
        .map(|_| HelperRelay::start(&parent, &helper))
        .collect();
    wait_for_local_connections(
        &parent,
        (5, 64),
        "the four helper connections were not counted",
    );
    assert_eq!(
        parent.error(&["sub", "connect", &helper]),
        ("connection_limit".into(), 1)
    );
    drop(relays);
    wait_for_local_connections(&parent, (1, 64), "the bound connections were not freed");
    let relays: Vec<_> = (0..4)
        .map(|_| HelperRelay::start(&parent, &helper))
        .collect();
    wait_for_local_connections(&parent, (5, 64), "all four helper places were not reusable");
    drop(relays);
    parent.stop();
}

#[test]
fn browser_registration_is_private_durable_and_scoped_to_a_helper() {
    let mut parent = Party::new("browser");
    parent.start();
    let group = create_channel(&parent, "browser");
    let helper = text(&parent.json(&["sub", "create", &group]), "identity");
    let origin = "https://chat.example";
    assert_eq!(
        parent.plain(&["--plain", "web", "list"], None),
        (String::new(), String::new(), 0)
    );
    assert_eq!(
        parent.error(&["web", "issue", &helper, "--origin", "http://chat.example"]),
        ("web_refused".into(), 1)
    );
    assert_eq!(
        parent.error(&["--as", &helper, "web", "list"]),
        ("sub_identity".into(), 1)
    );
    let first = parent.json(&["web", "issue", &helper, "--origin", origin]);
    let id = text(&first, "id");
    let token = text(&first, "token");
    assert_eq!(
        airc_api::text::hex(&airc_web::Token::parse(&token).unwrap().id),
        id
    );
    let second = parent.json(&[
        "web",
        "issue",
        &helper,
        "--origin",
        origin,
        "--replace",
        &id,
    ]);
    let replacement = text(&second, "id");
    assert_ne!(replacement, id);
    parent.stop();
    assert!(!parent.daemon_log().contains(&token));
    parent.start();
    let list = parent.json(&["web", "list"]);
    assert_eq!(
        list["entries"],
        json!([{"kind":"login","id":replacement,"channel":group,"origin":origin}])
    );
    for _ in 0..2 {
        assert_eq!(
            parent.plain(&["web", "revoke", &replacement], None),
            ("Login revoked\n".into(), String::new(), 0)
        );
    }
    assert_eq!(parent.json(&["sub", "list"])["subs"][0]["identity"], helper);
    parent.json(&[
        "web",
        "offer",
        &group,
        "--origin",
        origin,
        "--allow-anonymous",
    ]);
    parent.json(&["web", "issue", &helper, "--origin", origin]);
    parent.stop();
    parent.start_with(&["--restored"]);
    assert_eq!(parent.json(&["web", "list"])["entries"], json!([]));
}
