//! Stream reads, addressed inbox waits, and admission through real local sockets.

use std::collections::BTreeMap;
use std::time::Duration;

use airc_api::{
    api::{HistoryPage, Inbox, InboxChange, Messages, Request, Status, Written, op},
    client, text,
};
use cucumber::{World, given, then, when};
use serde_json::{Value, json};
use tokio::{task::JoinSet, time};

use super::Local;
use super::wire::{SOCKET_DEADLINE, Socket};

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

#[derive(Debug, Default, World)]
struct Waiting {
    streams: BTreeMap<String, Stream>,
    readers: BTreeMap<String, String>,
    cursor: Option<Cursor>,
    written: Option<Written>,
    /// The wall-clock interval, in Unix milliseconds, of the last write.
    written_during: Option<(u64, u64)>,
    pending: Option<Socket>,
    initial_revision: Option<String>,
    waiting_reader: Option<(String, time::Instant)>,
    received_revision: Option<(String, String)>,
    saturated: Vec<Socket>,
    connection_limit: usize,
    local: Local,
}

impl Waiting {
    fn add_stream(&mut self, name: String, channel: String, sub: Option<String>) {
        let stream = Stream { channel, sub };
        assert!(
            self.streams.insert(name.clone(), stream).is_none(),
            "duplicate stream {name}"
        );
    }

    async fn read(&self, stream: &str) -> Messages {
        let stream = &self.streams[stream];
        self.local
            .primary(json!({
                "op": "message_read",
                "channel": stream.channel,
                "sub": stream.sub,
                "after": 0,
            }))
            .await
    }

    async fn send_message(&mut self, stream: &str, text: &str, mentions: &[String]) {
        let stream = &self.streams[stream];
        self.written = Some(
            self.local
                .send(&stream.channel, stream.sub.as_deref(), text, mentions)
                .await,
        );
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
    s.local.start().await;
}

#[given(regex = r"^the group (\w+) exists$")]
async fn group(s: &mut Waiting, name: String) {
    let group = s.local.running().create_group(&name).await;
    s.add_stream(name, group.channel, None);
}

#[given(regex = r"^(\w+) has a sub-channel named (\w+)$")]
async fn subchannel(s: &mut Waiting, group: String, name: String) {
    let channel = s.streams[&group].channel.clone();
    let written: Written = s
        .local
        .primary(json!({
            "op": "subchannel_create",
            "channel": channel,
            "name": name.to_ascii_lowercase(),
        }))
        .await;
    assert_eq!(written.channel, channel);
    s.add_stream(name, channel, Some(written.id));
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
    let mut socket = Socket::connect(&s.local.running().paths).await;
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
    let before = text::now_ms();
    s.send_message(&stream, &text, &[]).await;
    s.written_during = Some((before, text::now_ms()));
    let id = &s.written.as_ref().unwrap().id;
    let after = s.read(&stream).await;
    assert!(
        after
            .items
            .iter()
            .any(|item| &item.id == id && item.text == text)
    );
}

#[then(regex = r"^the history of (\w+) records the message's arrival during the write$")]
async fn history_arrival(s: &mut Waiting, name: String) {
    let stream = &s.streams[&name];
    let page: HistoryPage = s
        .local
        .primary(json!({
            "op": "message_history",
            "channel": stream.channel,
            "sub": stream.sub,
        }))
        .await;
    let id = &s.written.as_ref().unwrap().id;
    let item = page.items.iter().find(|item| &item.id == id).unwrap();
    let (before, after) = s.written_during.unwrap();
    let arrived = item.arrived_ms.expect("a recorded local arrival");
    assert!(
        (before..=after).contains(&arrived),
        "{before} <= {arrived} <= {after}"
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

#[given(regex = r"^(\w+) is a (reader|writer) helper in (\w+)$")]
async fn helper(s: &mut Waiting, reader: String, role: String, group: String) {
    let channel = &s.streams[&group].channel;
    let helper = s.local.admit(channel, &role).await;
    assert!(
        !s.readers
            .values()
            .any(|identity| identity == &helper.identity)
    );
    assert!(s.readers.insert(reader, helper.identity).is_none());
}

#[when(regex = r"^(the primary identity|\w+) (briefly )?waits for inbox changes$")]
async fn reader_waits(s: &mut Waiting, reader: String, brief: String) {
    let mut socket = Socket::connect(&s.local.running().paths).await;
    if reader != "the primary identity" {
        socket.bind(&s.readers[&reader]).await;
    }
    let inbox = inbox_on(&mut socket).await;
    assert!(inbox.items.is_empty());
    let wait_ms = if brief.is_empty() {
        WAIT_MS
    } else {
        BRIEF_WAIT_MS
    };
    let deadline = time::Instant::now() + Duration::from_millis(wait_ms);
    socket.send(inbox_wait(&inbox.revision, wait_ms)).await;
    s.waiting_reader = Some((reader, deadline));
    s.initial_revision = Some(inbox.revision);
    s.pending = Some(socket);
}

#[when(regex = r"^the primary identity addresses a message to (\w+) in (\w+)$")]
async fn addressed_message(s: &mut Waiting, reader: String, group: String) {
    let target = [s.readers[&reader].clone()];
    s.send_message(&group, "A message for you", &target).await;
}

#[then(regex = r"^(\w+)'s inbox shows the new message$")]
async fn inbox_message(s: &mut Waiting, reader: String) {
    let result = client::call_as(
        &s.local.running().paths,
        Some(&s.readers[&reader]),
        &Request::InboxRead(op::InboxRead { limit: None }),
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

#[then(
    regex = r"^(the primary identity|\w+)'s inbox wait reports (a new revision|the original revision at timeout)$"
)]
async fn inbox_reply(s: &mut Waiting, reader: String, expected: String) {
    let (who, deadline) = s.waiting_reader.take().unwrap();
    assert_eq!(reader, who);
    let result = s.pending.take().unwrap().reply().await.unwrap();
    let reply: InboxChange = serde_json::from_value(result).unwrap();
    let original = s.initial_revision.take().unwrap();
    let changed = expected == "a new revision";
    assert_eq!(reply.changed, changed, "{reader}: {reply:?}");
    if changed {
        assert_ne!(reply.revision, original);
        s.received_revision = Some((reader, reply.revision));
    } else {
        assert!(
            time::Instant::now() >= deadline,
            "the reply arrived before the requested timeout"
        );
        assert_eq!(reply.revision, original);
    }
}

#[when(regex = r"^the primary identity revokes (\w+)'s admission to (\w+)$")]
async fn revoke_reader(s: &mut Waiting, reader: String, group: String) {
    let channel = &s.streams[&group].channel;
    let revoked: Written = s
        .local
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
    let mut first = Socket::connect(&s.local.running().paths).await;
    let connections = status_on(&mut first).await.local_connections.unwrap();
    assert_eq!(connections.open, 1);
    assert_eq!(connections.limit, 64);

    let inbox = inbox_on(&mut first).await;
    assert!(inbox.items.is_empty());
    assert!(!inbox.more);
    first.send(inbox_wait(&inbox.revision, WAIT_MS)).await;
    s.saturated.push(first);
    for _ in 1..connections.limit {
        let mut socket = Socket::connect(&s.local.running().paths).await;
        socket.send(inbox_wait(&inbox.revision, WAIT_MS)).await;
        s.saturated.push(socket);
    }
    s.initial_revision = Some(inbox.revision);
    s.connection_limit = connections.limit;
    s.assert_all_waiting().await;
}

#[then("a reserved connection reports status and refuses an ordinary request")]
async fn reserved_status(s: &mut Waiting) {
    let mut reserve = Socket::connect(&s.local.running().paths).await;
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
            let mut socket = Socket::connect(&s.local.running().paths).await;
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
                state.local.finish(passed).await;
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
