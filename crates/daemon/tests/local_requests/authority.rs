//! Helper identity and channel scope on a persistent, bound socket.

use std::collections::BTreeMap;

use airc_api::{
    api::{self, Channel, Member, MessageKind, Messages, Status, Written},
    client,
};
use cucumber::{World, given, then, when};
use serde_json::{Value, json};

use super::{Local, wire::Socket};

#[derive(Debug, Default, World)]
struct Authority {
    primary: String,
    helper: String,
    name: String,
    allowed: String,
    groups: BTreeMap<String, String>,
    socket: Option<Socket>,
    written: Option<Written>,
    answer: Option<Result<Value, api::Error>>,
    local: Local,
}

impl Authority {
    async fn bound(&mut self, request: Value) {
        self.answer = Some(self.socket.as_mut().unwrap().call(request).await);
    }

    fn take_answer(&mut self) -> Result<Value, api::Error> {
        self.answer.take().unwrap()
    }
}

#[given(regex = r"^the primary identity belongs to the groups (\w+) and (\w+)$")]
async fn groups(s: &mut Authority, first: String, second: String) {
    s.groups = s.local.two_groups(first, second).await;
    let status = s.local.running().status().await;
    assert_eq!(status.channels, s.groups.len());
    s.primary = status.identity;
}

#[given(regex = r"^(\w+) is a (reader|writer) helper in (\w+)$")]
async fn admit(s: &mut Authority, name: String, role: String, group: String) {
    let sub = s.local.admit(&s.groups[&group], &role).await;
    s.name = name;
    assert_eq!(sub.issuer, s.primary);
    s.allowed = group;
    s.helper = sub.identity;
}

#[given(regex = r"^the launcher binds the local connection to (\w+)$")]
async fn bind(s: &mut Authority, name: String) {
    assert_eq!(name, s.name);
    let mut socket = Socket::connect(&s.local.running().paths).await;
    socket.bind(&s.helper).await;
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
    let duplicate = s.local.running().create_group(&name).await;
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
        let response = s.local.running().try_call(request).await;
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

#[given(regex = r#"^the primary identity writes "([^"]+)" in (\w+)$"#)]
async fn write_message(s: &mut Authority, text: String, group: String) {
    s.written = Some(s.local.send(&s.groups[&group], None, &text, &[]).await);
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

#[then(regex = r"^(\w+) contains (the helper's forward|no forward)$")]
async fn forwarded(s: &mut Authority, group: String, expected: String) {
    let channel = &s.groups[&group];
    let page: Messages = s
        .local
        .primary(json!({"op":"message_read","channel":channel}))
        .await;
    if expected == "no forward" {
        assert!(
            page.items
                .iter()
                .all(|item| item.kind != MessageKind::Forward),
            "a rejected request wrote a forward in {group}"
        );
        return;
    }
    let written: Written = serde_json::from_value(s.answer.take().unwrap().unwrap()).unwrap();
    assert_eq!(written.channel, *channel);
    let forward = page
        .items
        .iter()
        .find(|item| item.id == written.id)
        .unwrap();
    assert_eq!(forward.kind, MessageKind::Forward);
    assert_eq!(forward.author, s.helper);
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

#[when(regex = r"^the bound client asks for its status( as the primary identity)?$")]
async fn status(s: &mut Authority, identity: String) {
    let mut request = json!({"op": "status"});
    if !identity.is_empty() {
        request["as"] = json!(s.primary);
    }
    s.bound(request).await;
}

#[then("the status names the helper")]
fn helper_status(s: &mut Authority) {
    let status: Status = serde_json::from_value(s.take_answer().unwrap()).unwrap();
    assert_eq!(status.identity, s.helper);
    assert_eq!(status.sub.unwrap().issuer, s.primary);
}

#[tokio::test]
async fn scenarios() {
    cucumber::Features::<Authority>::new("AIRC_DAEMON_SCENARIO", FEATURES)
        .after(|state, passed| {
            Box::pin(async move {
                drop(state.socket.take());
                state.local.finish(passed).await;
            })
        })
        .run()
        .await;
}

const FEATURES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/features/local-requests/helper-authority.feature"
);
cucumber::step_usage_test!(Authority, FEATURES);
