//! Helper identity and channel scope on a persistent, bound socket.

use std::collections::BTreeMap;
use std::fmt;
use std::time::Duration;

use airc_api::{
    api::{self, Channel, Member, MessageKind, Messages, Response, Status, Sub, Written},
    client, local,
};
use airc_state::Paths;
use cucumber::{World, given, then, when};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::time;

use super::{Daemon, call, create, directory};

const SOCKET_DEADLINE: Duration = Duration::from_secs(10);

#[derive(World)]
#[world(init = Self::new)]
struct Authority {
    paths: Paths,
    daemon: Option<Daemon>,
    primary: String,
    helper: String,
    allowed: String,
    groups: BTreeMap<String, String>,
    socket: Option<BufReader<local::Stream>>,
    written: Option<Written>,
    answer: Option<Result<Value, api::Error>>,
    _directory: tempfile::TempDir,
}

impl fmt::Debug for Authority {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Authority")
            .field("directory", &self.paths.dir)
            .field("groups", &self.groups.keys())
            .field("bound", &self.socket.is_some())
            .finish_non_exhaustive()
    }
}

impl Authority {
    fn new() -> Self {
        let directory = directory("airc-authority-");
        let paths = Paths::at(directory.path().join("daemon"));
        Self {
            paths,
            daemon: None,
            primary: String::new(),
            helper: String::new(),
            allowed: String::new(),
            groups: BTreeMap::new(),
            socket: None,
            written: None,
            answer: None,
            _directory: directory,
        }
    }

    async fn primary(&self, request: Value) -> Value {
        call(self.daemon.as_ref().unwrap(), request).await.unwrap()
    }

    async fn bound(&mut self, request: Value) {
        self.answer = Some(exchange(self.socket.as_mut().unwrap(), request).await);
    }

    fn take_answer(&mut self) -> Result<Value, api::Error> {
        self.answer.take().unwrap()
    }
}

async fn exchange(
    socket: &mut BufReader<local::Stream>,
    request: Value,
) -> Result<Value, api::Error> {
    let line = format!("{request}\n");
    let mut reply = String::new();
    time::timeout(SOCKET_DEADLINE, async {
        socket.get_mut().write_all(line.as_bytes()).await.unwrap();
        assert!(
            socket.read_line(&mut reply).await.unwrap() > 0,
            "socket open"
        );
    })
    .await
    .expect("the daemon replied over the socket");
    serde_json::from_str::<Response>(&reply)
        .unwrap()
        .into_result()
        .unwrap()
}

#[given(regex = r"^the primary identity belongs to the groups (\w+) and (\w+)$")]
async fn groups(s: &mut Authority, first: String, second: String) {
    assert_ne!(first, second);
    let daemon = create(s.paths.clone()).await;
    for name in [first, second] {
        let channel = daemon.create_group(&name).await;
        s.groups.insert(name, channel.channel);
    }
    s.daemon = Some(daemon);
    let status: Status = serde_json::from_value(s.primary(json!({"op": "status"})).await).unwrap();
    assert_eq!(status.channels, s.groups.len());
    s.primary = status.identity;
}

#[given(regex = r"^the daemon admits a helper to (\w+)$")]
async fn admit(s: &mut Authority, group: String) {
    let token = &s.groups[&group];
    let sub: Sub = serde_json::from_value(
        s.primary(json!({"op": "sub_create", "channel": token, "role": "writer"}))
            .await,
    )
    .unwrap();
    assert!(sub.member);
    assert_eq!(sub.channel, *token);
    assert_eq!(sub.issuer, s.primary);
    s.allowed = group;
    s.helper = sub.identity;
}

#[given("the launcher binds the local connection to that helper")]
async fn bind(s: &mut Authority) {
    let mut socket = BufReader::new(local::connect(&s.paths).await.unwrap());
    let reply = exchange(&mut socket, json!({"op": "sub_bind", "identity": s.helper})).await;
    let sub: Sub = serde_json::from_value(reply.unwrap()).unwrap();
    assert_eq!(sub.identity, s.helper);
    assert!(sub.member);
    s.socket = Some(socket);
}

#[when("the bound client lists its channels")]
async fn list(s: &mut Authority) {
    s.bound(json!({"op": "channel_list"})).await;
}

#[then(regex = r"^the list contains only (\w+)$")]
fn listed(s: &mut Authority, name: String) {
    assert_eq!(name, s.allowed);
    let mut result = s.take_answer().unwrap();
    let channels: Vec<Channel> = serde_json::from_value(result["channels"].take()).unwrap();
    assert_eq!(channels.len(), 1, "{channels:?}");
    assert_eq!(channels[0].channel, s.groups[&name]);
    assert!(channels[0].member);
}

#[given(regex = r"^the primary identity creates another group named (\w+)$")]
async fn duplicate_name(s: &mut Authority, name: String) {
    let duplicate = s.daemon.as_ref().unwrap().create_group(&name).await;
    assert_eq!(duplicate.name.as_deref(), Some(name.as_str()));
    assert_ne!(duplicate.channel, s.groups[&name]);
}

#[when(regex = r"^the (bound client|primary identity) asks for (\w+)'s members by (name|token)$")]
async fn members(s: &mut Authority, actor: String, group: String, address: String) {
    let channel = if address == "token" {
        s.groups[&group].clone()
    } else {
        assert!(s.groups.contains_key(&group));
        group
    };
    let request = json!({"op": "channel_members", "channel": channel});
    if actor == "bound client" {
        s.bound(request).await;
    } else {
        let response = call(s.daemon.as_ref().unwrap(), request).await;
        s.answer = Some(match response {
            Ok(value) => Ok(value),
            Err(client::Error::Api(error)) => Err(error),
            Err(error) => panic!("the primary socket did not answer: {error}"),
        });
    }
}

#[then("the members include the helper")]
fn member(s: &mut Authority) {
    let mut result = s.take_answer().unwrap();
    let members: Vec<Member> = serde_json::from_value(result["members"].take()).unwrap();
    assert!(members.iter().any(|member| member.identity == s.helper));
}

#[given(regex = r"^the primary identity writes a message in (\w+)$")]
async fn write_message(s: &mut Authority, group: String) {
    let channel = &s.groups[&group];
    let written: Written = serde_json::from_value(
        s.primary(json!({"op": "message_send", "channel": channel, "text": "A note"}))
            .await,
    )
    .unwrap();
    assert_eq!(written.channel, *channel);
    s.written = Some(written);
}

#[when(regex = r"^the bound client forwards that message from (\w+) to (\w+)$")]
async fn forward(s: &mut Authority, source: String, destination: String) {
    let written = s.written.take().unwrap();
    assert_eq!(written.channel, s.groups[&source]);
    s.bound(json!({
        "op": "message_forward",
        "from": written.channel,
        "channel": s.groups[&destination],
        "message": written.id,
    }))
    .await;
}

#[then(regex = r"^the daemon writes a forward in (\w+)$")]
async fn forwarded(s: &mut Authority, group: String) {
    let written: Written = serde_json::from_value(s.take_answer().unwrap()).unwrap();
    assert_eq!(written.channel, s.groups[&group]);
    let page: Messages = serde_json::from_value(
        s.primary(json!({"op": "message_read", "channel": written.channel}))
            .await,
    )
    .unwrap();
    let forward = page
        .items
        .iter()
        .find(|item| item.id == written.id)
        .unwrap();
    assert_eq!(forward.kind, MessageKind::Forward);
    assert_eq!(forward.author, s.helper);
}

#[then("neither group contains a forward")]
async fn no_forward(s: &mut Authority) {
    for (group, channel) in &s.groups {
        let page: Messages = serde_json::from_value(
            s.primary(json!({"op": "message_read", "channel": channel}))
                .await,
        )
        .unwrap();
        assert!(
            page.items
                .iter()
                .all(|item| item.kind != MessageKind::Forward),
            "a rejected request wrote a forward in {group}",
        );
    }
}

#[when(
    regex = r"^the bound client asks for (the daemon's peers|the daemon's profile|the daemon-wide changes)$"
)]
async fn primary_only(s: &mut Authority, operation: String) {
    let request = match operation.as_str() {
        "the daemon's peers" => json!({"op": "peer_list"}),
        "the daemon's profile" => json!({"op": "profile_get"}),
        "the daemon-wide changes" => json!({"op": "changes", "after": 0, "wait_ms": 0}),
        _ => unreachable!("the operation matched the step"),
    };
    s.bound(request).await;
}

#[then(regex = r#"^the daemon refuses with "([^"]+)"$"#)]
fn refused(s: &mut Authority, code: String) {
    assert_eq!(s.take_answer().unwrap_err().code, code);
}

#[when("the bound client selects the primary identity in a status request")]
async fn override_identity(s: &mut Authority) {
    s.bound(json!({"op": "status", "as": s.primary})).await;
}

#[when("the bound client asks for its status")]
async fn status(s: &mut Authority) {
    s.bound(json!({"op": "status"})).await;
}

#[then("the status names the helper")]
fn helper_status(s: &mut Authority) {
    let status: Status = serde_json::from_value(s.take_answer().unwrap()).unwrap();
    assert_eq!(status.identity, s.helper);
    assert_eq!(status.sub.unwrap().issuer, s.primary);
}

#[tokio::test]
async fn scenarios() {
    cucumber::Features::<Authority>::new(
        "AIRC_DAEMON_SCENARIO",
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/features/local-requests/helper-authority.feature"
        ),
    )
    .after(|state, passed| {
        Box::pin(async move {
            drop(state.socket.take());
            if passed && let Some(daemon) = state.daemon.take() {
                daemon.stop().await;
            }
        })
    })
    .run()
    .await;
}
