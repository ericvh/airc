//! Embedded daemons driven through the C interface, as the app drives them.

use std::ffi::{CStr, CString, c_char, c_void};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use airc_api::text;
use airc_apple::node::Node;
use airc_daemon::state::Journal;
use serde_json::{Value, json};

const WAIT: Duration = Duration::from_secs(20);

type Answer = (usize, Value);

fn receiver() -> (*mut c_void, Receiver<Answer>) {
    let (send, receive) = channel::<Answer>();
    (Box::into_raw(Box::new(send)).cast(), receive)
}

fn deliver(context: *mut c_void, node: *const Node, reply: *const c_char) {
    // SAFETY: `context` is the box of `receiver`, and each callback runs once.
    let send = unsafe { Box::from_raw(context.cast::<Sender<Answer>>()) };
    // SAFETY: the bridge gives a terminated string.
    let reply = unsafe { CStr::from_ptr(reply) };
    let _ = send.send((
        node as usize,
        serde_json::from_slice(reply.to_bytes()).unwrap(),
    ));
}

extern "C" fn on_reply(context: *mut c_void, reply: *const c_char) {
    deliver(context, std::ptr::null(), reply);
}

extern "C" fn on_start(context: *mut c_void, node: *const Node, reply: *const c_char) {
    deliver(context, node, reply);
}

fn c(text: &str) -> CString {
    CString::new(text).unwrap()
}

struct App(*const Node);

impl App {
    fn create(dir: &Path, passphrase: &str) -> Value {
        let (context, reply) = receiver();
        let (dir, suite, passphrase) = (c(dir.to_str().unwrap()), c("classic"), c(passphrase));
        // SAFETY: terminated strings, and a context that may change thread.
        unsafe {
            airc_apple::airc_create_identity(
                dir.as_ptr(),
                suite.as_ptr(),
                passphrase.as_ptr(),
                context,
                on_reply,
            );
        }
        reply.recv_timeout(WAIT).unwrap().1
    }

    fn start(dir: &Path, passphrase: &str) -> Result<Self, Value> {
        let (context, reply) = receiver();
        let (dir, passphrase) = (c(dir.to_str().unwrap()), c(passphrase));
        // SAFETY: as in `create`.
        unsafe {
            airc_apple::airc_node_start(dir.as_ptr(), passphrase.as_ptr(), true, context, on_start);
        }
        let (node, reply) = reply.recv_timeout(WAIT).unwrap();
        if reply["ok"] == true {
            Ok(Self(node as *const Node))
        } else {
            assert_eq!(node, 0, "a failed start gives no node");
            Err(reply["error"].clone())
        }
    }

    fn reply(&self, request: &Value) -> Value {
        let (context, reply) = receiver();
        let request = c(&request.to_string());
        // SAFETY: the node lives until `self` is dropped.
        unsafe { airc_apple::airc_node_call(self.0, request.as_ptr(), context, on_reply) };
        reply.recv_timeout(WAIT).unwrap().1
    }

    fn call(&self, request: Value) -> Value {
        let reply = self.reply(&request);
        assert_eq!(reply["ok"], true, "{request}: {reply}");
        reply["result"].clone()
    }

    fn until(&self, request: Value, holds: impl Fn(&Value) -> bool) -> Value {
        let deadline = Instant::now() + WAIT;
        loop {
            let result = self.call(request.clone());
            if holds(&result) {
                return result;
            }
            assert!(Instant::now() < deadline, "{request}: {result}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn stop(&self) {
        let (context, reply) = receiver();
        // SAFETY: the node lives until `self` is dropped.
        unsafe { airc_apple::airc_node_stop(self.0, context, on_reply) };
        reply.recv_timeout(WAIT).unwrap();
    }
}

impl Drop for App {
    fn drop(&mut self) {
        self.stop();
        // SAFETY: not used afterwards.
        unsafe { airc_apple::airc_node_free(self.0) };
    }
}

/// An iOS container path, longer than a socket address can hold.
fn container(root: &Path, name: &str) -> std::path::PathBuf {
    root.join(name)
        .join("Containers/Data/Application/0".repeat(6))
}

#[test]
fn two_apps_exchange_messages_and_keep_them_across_a_suspension() {
    let root = tempfile::tempdir().unwrap();
    let (phone_dir, pad_dir) = (
        container(root.path(), "phone"),
        container(root.path(), "pad"),
    );
    assert!(phone_dir.as_os_str().len() > 108);
    for dir in [&phone_dir, &pad_dir] {
        assert_eq!(App::create(dir, "secret")["ok"], true);
    }
    let phone = App::start(&phone_dir, "secret").unwrap();
    let pad = App::start(&pad_dir, "secret").unwrap();

    let channel = phone.call(json!({"op": "channel_create", "name": "general"}))["channel"].clone();
    let invite = phone.call(json!({
        "op": "channel_invite", "channel": channel, "role": "writer",
        "history": "full", "ttl_ms": 600_000, "uses": 1,
    }))["invite"]
        .clone();
    pad.call(json!({"op": "channel_join", "channel": invite}));
    pad.until(json!({"op": "channel_list"}), |list| {
        list["channels"][0]["member"] == true
    });

    phone.call(json!({"op": "message_send", "channel": channel, "text": "before"}));
    let timeline = json!({"op": "message_timeline", "channel": channel});
    let holds = |text: &'static str| {
        move |page: &Value| {
            let items = page["page"]["items"].as_array().unwrap();
            items.iter().any(|item| item["text"] == text)
        }
    };
    pad.until(timeline.clone(), holds("before"));

    // The iPad app leaves the screen, misses a message, and comes back. It
    // knows the address in its invitation; without relays the other side
    // could not find it at its new port.
    drop(pad);
    phone.call(json!({"op": "message_send", "channel": channel, "text": "while suspended"}));
    let pad = App::start(&pad_dir, "secret").unwrap();
    assert!(holds("before")(&pad.call(timeline.clone())));
    pad.until(timeline.clone(), holds("while suspended"));

    pad.call(json!({"op": "message_send", "channel": channel, "text": "back"}));
    phone.until(timeline, holds("back"));
}

/// A push gateway that accepts every request, and the requests it got.
fn gateway() -> (String, Receiver<String>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (send, requests) = channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut request = Vec::new();
            while !request.ends_with(b"}") {
                let mut part = [0; 1024];
                let count = stream.read(&mut part).unwrap();
                assert_ne!(count, 0, "a complete request");
                request.extend(&part[..count]);
            }
            stream
                .write_all(b"HTTP/1.1 204 No Content\r\nconnection: close\r\n\r\n")
                .unwrap();
            if send.send(String::from_utf8(request).unwrap()).is_err() {
                return;
            }
        }
    });
    (url, requests)
}

/// Runs a mailbox that `sponsor` seeds, and gives its address token, with
/// only its loopback route, and its peer authentication key.
fn mailbox(dir: &Path, sponsor: &str, push_gateway: Option<String>) -> (String, String) {
    let options = airc_mailbox::Options {
        paths: airc_state::Paths::at(dir),
        channels: Vec::new(),
        peers: vec![text::parse_peer_addr(sponsor).unwrap()],
        relays: airc_net::Relays::Disabled,
        direct: true,
        require_hybrid: false,
        max_storage: airc_mailbox::DEFAULT_MAX_STORAGE,
        metrics_listen: None,
        push_gateway,
    };
    let (send, ready) = channel();
    airc_apple::node::runtime()
        .spawn(async move { airc_mailbox::run(options, |ready| send.send(ready).unwrap()).await });
    let mut ready = ready.recv_timeout(WAIT).unwrap();
    let port = ready.addr.direct[0].port();
    ready.addr.direct = vec![([127, 0, 0, 1], port).into()];
    (
        text::peer_addr(&ready.addr),
        ready.peer_auth_key.to_string(),
    )
}

/// Whether the mailbox at `dir` recorded the entry `id`.
fn stored(dir: &Path, addr: &str, channel: &Value, id: &Value) -> bool {
    let Ok((_journal, contents)) = Journal::open(&airc_state::Paths::at(dir)) else {
        return false;
    };
    let mut replica = airc_node::Node::new_mailbox(
        airc_crypto::Registry::default(),
        text::parse_peer_addr(addr).unwrap().peer,
        airc_proto::TransportKind::Iroh,
        Box::new(airc_crypto::OsEntropy),
    );
    if let Some(rows) = contents.rows {
        replica.read_saved_rows(rows);
    }
    replica
        .restore_journal(contents.checkpoint.as_ref(), contents.records)
        .unwrap();
    let channel = text::parse_channel(channel.as_str().unwrap()).unwrap();
    let id = text::parse_message(id.as_str().unwrap()).unwrap();
    replica.export(&channel, &id).is_some()
}

/// The iPad app is closed when the iPhone app sends, and the iPhone app is
/// closed when the iPad app opens. Only the mailbox was there for both.
#[test]
fn a_mailbox_delivers_to_an_app_that_was_closed() {
    let root = tempfile::tempdir().unwrap();
    let (phone_dir, pad_dir) = (root.path().join("phone"), root.path().join("pad"));
    for dir in [&phone_dir, &pad_dir] {
        assert_eq!(App::create(dir, "secret")["ok"], true);
    }
    let phone = App::start(&phone_dir, "secret").unwrap();
    let pad = App::start(&pad_dir, "secret").unwrap();
    let channel = phone.call(json!({"op": "channel_create", "name": "general"}))["channel"].clone();
    let invite = phone.call(json!({
        "op": "channel_invite", "channel": channel, "role": "writer",
        "history": "full", "ttl_ms": 600_000, "uses": 1,
    }))["invite"]
        .clone();
    pad.call(json!({"op": "channel_join", "channel": invite}));
    pad.until(json!({"op": "channel_list"}), |list| {
        list["channels"][0]["member"] == true
    });

    let (gateway, pushes) = gateway();
    let mailbox_dir = root.path().join("mailbox");
    let sponsor = phone.call(json!({"op": "status"}))["addr"].clone();
    let (addr, key) = mailbox(&mailbox_dir, sponsor.as_str().unwrap(), Some(gateway));
    phone.call(json!({
        "op": "mailbox_register", "channel": channel, "addr": addr, "key": key,
    }));
    // The iPhone app stays open, so only the iPad app is pushed to.
    phone.call(json!({"op": "push_register", "handle": "phone"}));
    pad.call(json!({"op": "push_register", "handle": "pad"}));
    // The iPad app is told of the mailbox by nothing but channel sync.
    pad.until(json!({"op": "mailbox_list"}), |list| {
        let mailbox = &list["registrations"][0];
        mailbox["active"] == true && mailbox["connected"] == true
    });
    // The mailbox keeps the registration once it knows the endpoint's identity.
    std::thread::sleep(Duration::from_secs(5));
    drop(pad);

    let sent = phone.call(json!({
        "op": "message_send", "channel": channel, "text": "while closed",
    }))["id"]
        .clone();
    let deadline = Instant::now() + WAIT;
    while !stored(&mailbox_dir, &addr, &channel, &sent) {
        assert!(Instant::now() < deadline, "the mailbox stores the message");
        std::thread::sleep(Duration::from_millis(100));
    }
    let push = pushes.recv_timeout(WAIT).unwrap();
    assert!(push.starts_with("POST /v1/push HTTP/1.1\r\n"), "{push}");
    assert!(push.ends_with(r#"{"handle":"pad"}"#), "{push}");
    drop(phone);

    let pad = App::start(&pad_dir, "secret").unwrap();
    pad.until(
        json!({"op": "message_timeline", "channel": channel}),
        |page| {
            let items = page["page"]["items"].as_array().unwrap();
            items.iter().any(|item| item["text"] == "while closed")
        },
    );
    assert!(
        pushes.try_recv().is_err(),
        "one push, and none to the sender"
    );
}

#[test]
fn failures_are_replies() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("state");
    assert_eq!(
        App::start(&dir, "secret").err().unwrap()["code"],
        "not_initialized"
    );
    App::create(&dir, "secret");
    assert_eq!(App::create(&dir, "secret")["ok"], false);
    assert_eq!(
        App::start(&dir, "other").err().unwrap()["code"],
        "wrong_passphrase"
    );

    let app = App::start(&dir, "secret").unwrap();
    assert_eq!(
        App::start(&dir, "secret").err().unwrap()["code"],
        "daemon_already_running"
    );
    assert_eq!(
        app.reply(&json!({"op": "nothing"}))["error"]["code"],
        "invalid_request"
    );
    app.stop();
    assert_eq!(
        app.reply(&json!({"op": "status"}))["error"]["code"],
        "not_running"
    );
}
