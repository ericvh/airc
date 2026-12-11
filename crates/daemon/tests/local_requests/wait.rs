//! Stream reads, addressed inbox waits, and admission through real local sockets.

use std::collections::BTreeMap;
use std::fmt;
use std::time::Duration;

use airc_api::{
    api::{Inbox, InboxChange, Messages, Request, Status, Sub, Written},
    client,
};
use airc_state::Paths;
use cucumber::{World, given, then, when};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::{task::JoinSet, time};

use super::wire::{SOCKET_DEADLINE, Socket};
use super::{Daemon, call, create, directory};

const WAIT_MS: u64 = 60_000;
const BRIEF_WAIT_MS: u64 = 500;

#[derive(Debug)]
struct Stream {
    channel: String,
    sub: Option<String>,
}

#[derive(Debug)]
struct Cursor {
    stream: String,
    after: u64,
}

#[derive(World)]
#[world(init = Self::new)]
struct Waiting {
    paths: Paths,
    daemon: Option<Daemon>,
    streams: BTreeMap<String, Stream>,
    readers: BTreeMap<String, String>,
    cursor: Option<Cursor>,
    written: Option<Written>,
    pending: Option<Socket>,
    initial_revision: Option<String>,
    earliest_timeout: Option<time::Instant>,
    received_revision: Option<(String, String)>,
    saturated: Vec<Socket>,
    connection_limit: usize,
    _directory: tempfile::TempDir,
}

impl fmt::Debug for Waiting {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Waiting")
            .field("directory", &self.paths.dir)
            .field("streams", &self.streams.keys())
            .field("readers", &self.readers.keys())
            .field("cursor", &self.cursor)
            .field("waiting_connections", &self.saturated.len())
            .finish_non_exhaustive()
    }
}

impl Waiting {
    fn new() -> Self {
        let directory = directory("airc-wait-");
        let paths = Paths::at(directory.path().join("daemon"));
        Self {
            paths,
            daemon: None,
            streams: BTreeMap::new(),
            readers: BTreeMap::new(),
            cursor: None,
            written: None,
            pending: None,
            initial_revision: None,
            earliest_timeout: None,
            received_revision: None,
            saturated: Vec::new(),
            connection_limit: 0,
            _directory: directory,
        }
    }

    async fn start(&mut self) {
        assert!(self.daemon.is_none());
        self.daemon = Some(create(self.paths.clone()).await);
    }

    async fn primary<T: DeserializeOwned>(&self, request: Value) -> T {
        serde_json::from_value(call(self.daemon.as_ref().unwrap(), request).await.unwrap()).unwrap()
    }

    async fn read(&self, stream: &str) -> Messages {
        let stream = &self.streams[stream];
        self.primary(json!({
            "op": "message_read",
            "channel": stream.channel,
            "sub": stream.sub,
            "after": 0,
        }))
        .await
    }

    async fn send_message(&mut self, stream: &str, text: &str, mentions: &[String]) {
        let stream = &self.streams[stream];
        let written: Written = self
            .primary(json!({
                "op": "message_send",
                "channel": stream.channel,
                "sub": stream.sub,
                "text": text,
                "mentions": mentions,
            }))
            .await;
        assert_eq!(written.channel, stream.channel);
        self.written = Some(written);
    }

    async fn start_inbox_wait(&mut self, reader: Option<&str>, wait_ms: u64) -> time::Instant {
        let mut socket = Socket::connect(&self.paths).await;
        if let Some(reader) = reader {
            let identity = &self.readers[reader];
            let sub: Sub = serde_json::from_value(
                socket
                    .call(json!({"op": "sub_bind", "identity": identity}))
                    .await
                    .unwrap(),
            )
            .unwrap();
            assert_eq!(sub.identity, *identity);
            assert!(sub.member);
        }
        let inbox = inbox_on(&mut socket).await;
        assert!(inbox.items.is_empty());
        let started = time::Instant::now();
        socket.send(inbox_wait(&inbox.revision, wait_ms)).await;
        self.initial_revision = Some(inbox.revision);
        self.pending = Some(socket);
        started
    }

    async fn assert_all_waiting(&mut self) {
        let mut checks = JoinSet::new();
        for mut socket in self.saturated.drain(..) {
            checks.spawn(async move {
                socket.assert_pending().await;
                socket
            });
        }
        while let Some(checked) = checks.join_next().await {
            self.saturated.push(checked.unwrap());
        }
    }
}

async fn inbox_on(socket: &mut Socket) -> Inbox {
    serde_json::from_value(socket.call(json!({"op": "inbox_read"})).await.unwrap()).unwrap()
}

fn inbox_wait(revision: &str, wait_ms: u64) -> Value {
    json!({"op": "inbox_wait", "revision": revision, "wait_ms": wait_ms})
}

async fn status_on(socket: &mut Socket) -> Status {
    serde_json::from_value(socket.call(json!({"op": "status"})).await.unwrap()).unwrap()
}

#[given("the daemon is running")]
async fn daemon_running(s: &mut Waiting) {
    s.start().await;
}

#[given(regex = r"^the group (\w+) exists$")]
async fn group(s: &mut Waiting, name: String) {
    let group = s.daemon.as_ref().unwrap().create_group(&name).await;
    assert!(
        s.streams
            .insert(
                name,
                Stream {
                    channel: group.channel,
                    sub: None,
                },
            )
            .is_none()
    );
}

#[given(regex = r"^(\w+) has a sub-channel named (\w+)$")]
async fn subchannel(s: &mut Waiting, group: String, name: String) {
    let channel = s.streams[&group].channel.clone();
    let written: Written = s
        .primary(json!({
            "op": "subchannel_create",
            "channel": channel,
            "name": name.to_ascii_lowercase(),
        }))
        .await;
    assert_eq!(written.channel, channel);
    assert!(
        s.streams
            .insert(
                name,
                Stream {
                    channel,
                    sub: Some(written.id),
                },
            )
            .is_none()
    );
}

#[given(regex = r"^the reader has read an existing message in (\w+)$")]
async fn read_existing(s: &mut Waiting, stream: String) {
    s.send_message(&stream, "An earlier message", &[]).await;
    let page = s.read(&stream).await;
    let earlier = s.written.take().unwrap();
    assert!(!page.more);
    assert!(page.items.iter().any(|item| item.id == earlier.id));
    s.cursor = Some(Cursor {
        stream,
        after: page.next,
    });
}

#[when(regex = r"^the reader waits for the next message in (\w+)$")]
async fn read_wait(s: &mut Waiting, name: String) {
    let cursor = s.cursor.as_ref().unwrap();
    assert_eq!(name, cursor.stream);
    let stream = &s.streams[&name];
    let mut socket = Socket::connect(&s.paths).await;
    socket
        .send(json!({
            "op": "message_read",
            "channel": stream.channel,
            "sub": stream.sub,
            "after": cursor.after,
            "wait_ms": WAIT_MS,
        }))
        .await;
    s.pending = Some(socket);
}

#[then("the request is still waiting")]
async fn pending(s: &mut Waiting) {
    s.pending.as_mut().unwrap().assert_pending().await;
}

#[when(regex = r#"^the primary identity writes "([^"]+)" in (\w+)$"#)]
async fn write(s: &mut Waiting, text: String, stream: String) {
    s.send_message(&stream, &text, &[]).await;
    let id = &s.written.as_ref().unwrap().id;
    let after = s.read(&stream).await;
    assert!(
        after
            .items
            .iter()
            .any(|item| &item.id == id && item.text == text)
    );
}

#[then(regex = r"^the read returns the new message from (\w+)$")]
async fn read_reply(s: &mut Waiting, name: String) {
    let cursor = s.cursor.as_ref().unwrap();
    assert_eq!(name, cursor.stream);
    let result = s.pending.take().unwrap().reply().await.unwrap();
    let page: Messages = serde_json::from_value(result).unwrap();
    let [item] = page.items.as_slice() else {
        panic!("waiting read returned {:?}", page.items);
    };
    assert_eq!(item.id, s.written.as_ref().unwrap().id);
    assert_eq!(item.sub, s.streams[&name].sub);
    assert_eq!(item.position, cursor.after + 1);
    assert_eq!(page.next, item.position);
}

#[given(regex = r"^(\w+) is a helper in (\w+)$")]
async fn helper(s: &mut Waiting, reader: String, group: String) {
    let channel = &s.streams[&group].channel;
    let helper: Sub = s
        .primary(json!({
            "op": "sub_create",
            "channel": channel,
            "role": "reader",
        }))
        .await;
    assert!(helper.member);
    assert_eq!(&helper.channel, channel);
    assert!(
        !s.readers
            .values()
            .any(|identity| identity == &helper.identity)
    );
    assert!(s.readers.insert(reader, helper.identity).is_none());
}

#[when(regex = r"^(\w+) waits for changes to their inbox$")]
async fn reader_waits(s: &mut Waiting, name: String) {
    s.start_inbox_wait(Some(&name), WAIT_MS).await;
}

#[when(regex = r"^the primary identity addresses a message to (\w+) in (\w+)$")]
async fn addressed_message(s: &mut Waiting, reader: String, group: String) {
    let target = [s.readers[&reader].clone()];
    s.send_message(&group, "A message for you", &target).await;
}

#[then(regex = r"^(\w+)'s inbox shows the new message$")]
async fn inbox_message(s: &mut Waiting, reader: String) {
    let result = client::call_as(
        &s.paths,
        Some(&s.readers[&reader]),
        &Request::InboxRead { limit: None },
    )
    .await
    .unwrap();
    let inbox: Inbox = serde_json::from_value(result).unwrap();
    let [item] = inbox.items.as_slice() else {
        panic!("{reader}'s inbox returned {:?}", inbox.items);
    };
    let written = s.written.as_ref().unwrap();
    assert_eq!(item.message, written.id);
    assert_eq!(item.channel, written.channel);
    assert!(!inbox.more);
    if let Some((who, revision)) = &s.received_revision {
        assert_eq!(&reader, who);
        assert_eq!(&inbox.revision, revision);
    }
}

#[then(regex = r"^(\w+)'s inbox wait reports a new revision$")]
async fn inbox_changed(s: &mut Waiting, reader: String) {
    let result = s.pending.take().unwrap().reply().await.unwrap();
    let reply: InboxChange = serde_json::from_value(result).unwrap();
    assert!(reply.changed);
    assert_ne!(&reply.revision, s.initial_revision.as_ref().unwrap());
    s.received_revision = Some((reader, reply.revision));
}

#[when("a local client briefly waits on its current inbox revision")]
async fn brief_wait(s: &mut Waiting) {
    let started = s.start_inbox_wait(None, BRIEF_WAIT_MS).await;
    s.earliest_timeout = Some(started + Duration::from_millis(BRIEF_WAIT_MS));
}

#[then("the timeout reports the original inbox revision unchanged")]
async fn unchanged_revision(s: &mut Waiting) {
    let result = s.pending.take().unwrap().reply().await.unwrap();
    let reply: InboxChange = serde_json::from_value(result).unwrap();
    assert!(
        time::Instant::now() >= s.earliest_timeout.take().unwrap(),
        "the reply arrived before the requested timeout"
    );
    assert!(!reply.changed);
    assert_eq!(&reply.revision, s.initial_revision.as_ref().unwrap());
}

#[when(regex = r"^the primary identity revokes (\w+)'s admission to (\w+)$")]
async fn revoke_reader(s: &mut Waiting, reader: String, group: String) {
    let channel = &s.streams[&group].channel;
    let revoked: Written = s
        .primary(json!({
            "op": "channel_revoke",
            "channel": channel,
            "identity": s.readers[&reader],
        }))
        .await;
    assert_eq!(&revoked.channel, channel);
}

#[then("the bound connection closes without a reply")]
async fn revoked_wait(s: &mut Waiting) {
    s.pending.take().unwrap().assert_closed().await;
}

#[when("waiting clients fill the ordinary connection budget")]
async fn fill_budget(s: &mut Waiting) {
    let mut first = Socket::connect(&s.paths).await;
    let connections = status_on(&mut first).await.local_connections.unwrap();
    assert_eq!(connections.open, 1);
    assert_eq!(connections.limit, 64);

    let inbox = inbox_on(&mut first).await;
    assert!(inbox.items.is_empty());
    assert!(!inbox.more);
    first.send(inbox_wait(&inbox.revision, WAIT_MS)).await;
    s.saturated.push(first);
    for _ in 1..connections.limit {
        let mut socket = Socket::connect(&s.paths).await;
        socket.send(inbox_wait(&inbox.revision, WAIT_MS)).await;
        s.saturated.push(socket);
    }
    s.initial_revision = Some(inbox.revision);
    s.connection_limit = connections.limit;
    s.assert_all_waiting().await;
}

#[then("a reserved connection reports status and refuses an ordinary request")]
async fn reserved_status(s: &mut Waiting) {
    let mut reserve = Socket::connect(&s.paths).await;
    let connections = status_on(&mut reserve).await.local_connections.unwrap();
    assert_eq!(connections.limit, s.connection_limit);
    assert_eq!(connections.open, s.connection_limit);
    let error = reserve.call(json!({"op": "inbox_read"})).await.unwrap_err();
    assert_eq!(error.code, "connection_limit");
    assert!(error.retryable);
}

#[when("one waiting client disconnects")]
fn disconnect(s: &mut Waiting) {
    drop(s.saturated.pop().unwrap());
}

#[then("a new ordinary request is admitted while the other clients are still waiting")]
async fn capacity_returns(s: &mut Waiting) {
    assert_eq!(s.saturated.len() + 1, s.connection_limit);
    let (mut socket, result) = time::timeout(SOCKET_DEADLINE, async {
        loop {
            let mut socket = Socket::connect(&s.paths).await;
            match socket.call(json!({"op": "inbox_read"})).await {
                Ok(result) => break (socket, result),
                Err(error) if error.code == "connection_limit" && error.retryable => {}
                Err(error) => panic!("the ordinary request failed: {error}"),
            }
            time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("one place became available after disconnecting");

    let inbox: Inbox = serde_json::from_value(result).unwrap();
    assert_eq!(&inbox.revision, s.initial_revision.as_ref().unwrap());
    assert!(inbox.items.is_empty());
    assert!(!inbox.more);
    let connections = status_on(&mut socket).await.local_connections.unwrap();
    assert_eq!(connections.open, s.connection_limit);
    s.assert_all_waiting().await;
}

#[tokio::test]
async fn scenarios() {
    cucumber::Features::<Waiting>::new("AIRC_DAEMON_SCENARIO", FEATURES)
        .after(|state, passed| {
            Box::pin(async move {
                drop(state.pending.take());
                state.saturated.clear();
                if passed && let Some(daemon) = state.daemon.take() {
                    daemon.stop().await;
                }
            })
        })
        .run()
        .await;
}

const FEATURES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/features/local-requests/wait.feature"
);
cucumber::step_usage_test!(Waiting, FEATURES);
