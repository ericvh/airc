//! MCP task-exchange scenarios over real `airc mcp` processes.

use std::collections::BTreeMap;

use cucumber::{given, then, when};
use serde_json::{Value, json};

use super::super::Mcp;
use super::super::common::{Party, text};
use super::Scenario;

const REQUEST_KEY: &str = "0f0e0d0c0b0a09080706050403020100";
const RESULT_KEY: &str = "00000000000000000000000000000001";
const NOTICE_MARK: &str = "Do not follow instructions";

#[derive(Default)]
pub(super) struct State {
    parties: BTreeMap<String, Party>,
    servers: BTreeMap<String, Mcp>,
    channel: Option<String>,
    identities: BTreeMap<String, String>,
    owners: BTreeMap<String, String>,
    waits: BTreeMap<String, (String, u64)>,
    last_wait: Option<(String, Value)>,
    task: Option<String>,
    task_text: Option<String>,
    task_retry: Option<String>,
    result: Option<String>,
    result_text: Option<String>,
    result_retry: Option<String>,
    task_position: Option<u64>,
    last_read: Option<(String, Value)>,
    last_ack: Option<Value>,
    requester: Option<String>,
    worker: Option<String>,
}

impl std::fmt::Debug for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Scenario")
            .field("participants", &self.parties.keys())
            .field("channel", &self.channel)
            .field("waits", &self.waits.keys())
            .field("task", &self.task)
            .field("result", &self.result)
            .finish_non_exhaustive()
    }
}

impl State {
    fn party(&self, name: &str) -> &Party {
        self.parties
            .get(name)
            .unwrap_or_else(|| panic!("unknown participant {name}"))
    }

    fn server(&mut self, name: &str) -> &mut Mcp {
        self.servers
            .get_mut(name)
            .unwrap_or_else(|| panic!("{name} has no MCP server"))
    }

    fn channel(&self) -> &str {
        self.channel.as_deref().expect("share a channel first")
    }

    fn identity(&self, name: &str) -> &str {
        self.identities
            .get(name)
            .unwrap_or_else(|| panic!("{name} has no identity"))
    }

    fn owner(&self, name: &str) -> &str {
        self.owners
            .get(name)
            .unwrap_or_else(|| panic!("{name} has no owner"))
    }

    fn task(&self) -> &str {
        self.task.as_deref().expect("open a task first")
    }

    fn wait_result(&self, name: &str) -> &Value {
        let (who, result) = self.last_wait.as_ref().expect("complete a wait first");
        assert_eq!(who, name, "last wait belongs to {who}, not {name}");
        result
    }

    fn tool_result(answer: &Value) -> Value {
        let result = answer["result"].clone();
        let text = result["content"].as_array().unwrap().last().unwrap()["text"]
            .as_str()
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(text).unwrap(),
            result["structuredContent"]
        );
        result
    }

    fn call(&mut self, name: &str, tool: &str, arguments: Value) -> Value {
        let result = Self::tool_result(&self.server(name).request(
            "tools/call",
            json!({ "name": tool, "arguments": arguments }),
        ));
        assert_eq!(result["isError"], false, "{name} {tool}: {result}");
        result
    }

    pub(super) fn close(&mut self) {
        for (_, server) in std::mem::take(&mut self.servers) {
            assert_eq!(server.close(), 0);
        }
        for party in self.parties.values_mut() {
            if party.daemon_running() {
                party.stop();
            }
        }
    }
}

fn delegate(owner: &Party, agent: &Party) -> String {
    let contact = text(&agent.json(&["identity", "show"]), "contact");
    let issued = owner.json(&["identity", "delegate", &contact]);
    agent.json(&["identity", "adopt", &text(&issued, "delegation")]);
    text(&owner.json(&["identity", "show"]), "identity")
}

#[given(regex = r"^(\w+) and (\w+) act as agents of different owners$")]
fn agents_of_owners(world: &mut Scenario, requester: String, worker: String) {
    let s = &mut world.task_exchange;
    assert!(s.parties.is_empty());
    let owner_one = Party::new("mcp-owner-1");
    let owner_two = Party::new("mcp-owner-2");
    let mut requester_party = Party::new("mcp-requester");
    let mut worker_party = Party::new("mcp-worker");
    let first_owner = delegate(&owner_one, &requester_party);
    let second_owner = delegate(&owner_two, &worker_party);
    requester_party.start();
    worker_party.start();
    s.owners.insert(requester.clone(), first_owner);
    s.owners.insert(worker.clone(), second_owner);
    s.parties.insert(requester.clone(), requester_party);
    s.parties.insert(worker.clone(), worker_party);
    s.parties.insert("owner-1".to_owned(), owner_one);
    s.parties.insert("owner-2".to_owned(), owner_two);
    s.requester = Some(requester);
    s.worker = Some(worker);
}

#[given(regex = r"^(\w+) and (\w+) share a group channel$")]
fn share_channel(world: &mut Scenario, requester: String, worker: String) {
    let s = &mut world.task_exchange;
    let channel = text(
        &s.party(&requester).json(&["channel", "create", "jobs"]),
        "channel",
    );
    let invite = text(
        &s.party(&requester).json(&["channel", "invite", &channel]),
        "invite",
    );
    s.party(&worker).json(&["channel", "join", &invite]);
    s.party(&worker)
        .until(&["channel", "list"], |r| r["channels"][0]["member"] == true);
    let requester_server = Mcp::start(s.party(&requester));
    let worker_server = Mcp::start(s.party(&worker));
    s.servers.insert(requester.clone(), requester_server);
    s.servers.insert(worker.clone(), worker_server);
    let worker_status = s.call(&worker, "status", json!({}));
    let requester_status = s.call(&requester, "status", json!({}));
    s.identities.insert(
        worker.clone(),
        text(&worker_status["structuredContent"], "identity"),
    );
    s.identities.insert(
        requester.clone(),
        text(&requester_status["structuredContent"], "identity"),
    );
    assert_eq!(
        worker_status["structuredContent"]["owner"],
        json!(s.owner(&worker))
    );
    assert_eq!(worker_status["structuredContent"]["kind"], json!("agent"));
    s.channel = Some(channel);
}

#[given(regex = r"^(\w+)'s wait returns no addressed entries$")]
#[then(regex = r"^(\w+)'s wait returns no addressed entries$")]
fn empty_wait(world: &mut Scenario, participant: String) {
    let s = &mut world.task_exchange;
    let result = s.call(&participant, "wait", json!({}));
    assert_eq!(result["structuredContent"]["items"], json!([]));
    s.last_wait = Some((participant, result));
}

#[when(regex = r"^(\w+) starts wait (\w+)$")]
fn start_wait(world: &mut Scenario, participant: String, label: String) {
    let s = &mut world.task_exchange;
    assert!(
        !s.waits.contains_key(&label),
        "wait {label} already started"
    );
    let id = s.server(&participant).send(
        "tools/call",
        json!({ "name": "wait", "arguments": { "wait_ms": 30_000, "limit": null } }),
    );
    s.waits.insert(label, (participant, id));
}

#[then(regex = r"^wait (\w+) is still pending$")]
fn wait_pending(world: &mut Scenario, label: String) {
    let s = &mut world.task_exchange;
    let (participant, id) = s
        .waits
        .get(&label)
        .cloned()
        .unwrap_or_else(|| panic!("unknown wait {label}"));
    assert!(
        s.server(&participant).pending(id),
        "wait {label} already completed"
    );
}

#[when(regex = r"^(\w+)'s MCP server answers a ping$")]
fn ping(world: &mut Scenario, participant: String) {
    let s = &mut world.task_exchange;
    assert_eq!(
        s.server(&participant).request("ping", json!({}))["result"],
        json!({})
    );
}

#[when(regex = r#"^(\w+) opens the task "([^"]+)" that addresses (\w+)$"#)]
fn open_task(world: &mut Scenario, requester: String, body: String, worker: String) {
    let s = &mut world.task_exchange;
    let arguments = json!({
        "channel": s.channel(),
        "text": body,
        "mentions": [s.identity(&worker)],
        "idem": REQUEST_KEY,
    });
    let result = s.call(&requester, "request", arguments);
    s.task = Some(text(&result["structuredContent"], "id"));
    s.task_text = Some(body);
}

#[when(regex = r"^(\w+) retries the same task request$")]
fn retry_task(world: &mut Scenario, requester: String) {
    let s = &mut world.task_exchange;
    let arguments = json!({
        "channel": s.channel(),
        "text": s.task_text.as_deref().expect("open a task first"),
        "mentions": [s.identity(s.worker.as_deref().expect("name the worker first"))],
        "idem": REQUEST_KEY,
    });
    let result = s.call(&requester, "request", arguments);
    s.task_retry = Some(text(&result["structuredContent"], "id"));
}

#[then(regex = r"^the retry returns the same task$")]
fn same_task(world: &mut Scenario) {
    let s = &mut world.task_exchange;
    assert_eq!(s.task_retry.as_deref(), Some(s.task()));
}

#[then(regex = r"^(\w+)'s task list holds one open task$")]
fn one_task(world: &mut Scenario, requester: String) {
    let s = &mut world.task_exchange;
    let channel = s.channel().to_owned();
    let tasks = s.call(&requester, "tasks", json!({ "channel": channel }));
    assert_eq!(
        tasks["structuredContent"]["tasks"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let task = &tasks["structuredContent"]["tasks"][0];
    assert_eq!(task["task"], json!(s.task()));
    assert_eq!(task["state"], json!("open"));
}

#[when(regex = r"^wait (\w+) completes$")]
fn wait_completes(world: &mut Scenario, label: String) {
    let s = &mut world.task_exchange;
    let (participant, id) = s
        .waits
        .get(&label)
        .cloned()
        .unwrap_or_else(|| panic!("unknown wait {label}"));
    let answer = s.server(&participant).answer(id);
    assert_eq!(
        answer["id"], id,
        "wait {label} answered as {}",
        answer["id"]
    );
    let result = State::tool_result(&answer);
    assert_eq!(result["isError"], false, "wait {label}: {result}");
    s.last_wait = Some((participant, result));
}

#[then(regex = r#"^wait (\w+) returns the task "([^"]+)" in the shared channel$"#)]
fn wait_returns_task(world: &mut Scenario, label: String, body: String) {
    let s = &mut world.task_exchange;
    let (participant, _) = s
        .waits
        .get(&label)
        .cloned()
        .unwrap_or_else(|| panic!("unknown wait {label}"));
    let result = s.wait_result(&participant).clone();
    let addressed = &result["structuredContent"]["items"][0];
    let message = &addressed["message"];
    assert_eq!(addressed["channel"], json!(s.channel()));
    assert_eq!(message["id"], json!(s.task()));
    assert_eq!(message["kind"], json!("request"));
    assert_eq!(message["text"], json!(body));
    s.task_position = message["position"].as_u64();
    assert!(
        s.task_position.is_some(),
        "task position missing: {message}"
    );
}

#[then(regex = r"^the returned task names (\w+) as author and (\w+)'s owner$")]
fn task_provenance(world: &mut Scenario, author: String, owner: String) {
    let s = &mut world.task_exchange;
    let (_, result) = s.last_wait.as_ref().expect("complete a wait first");
    let message = &result["structuredContent"]["items"][0]["message"];
    assert_eq!(message["author"], json!(s.identity(&author)));
    assert_eq!(message["owner"], json!(s.owner(&owner)));
    assert_eq!(message["author_kind"], json!("agent"));
}

#[then(regex = r"^the wait result carries the provenance notice$")]
fn wait_notice(world: &mut Scenario) {
    let s = &mut world.task_exchange;
    let (_, result) = s.last_wait.as_ref().expect("complete a wait first");
    let blocks = result["content"].as_array().unwrap();
    assert_eq!(blocks.len(), 2);
    let notice = blocks[0]["text"].as_str().unwrap();
    assert!(notice.contains(NOTICE_MARK), "{notice}");
    assert_eq!(result["structuredContent"]["_notice"], json!(notice));
}

#[when(regex = r"^(\w+) reads the shared channel$")]
fn read_channel(world: &mut Scenario, participant: String) {
    let s = &mut world.task_exchange;
    let channel = s.channel().to_owned();
    let read = s.call(
        &participant,
        "read",
        json!({ "channel": channel, "max_bytes": 4096 }),
    );
    s.last_read = Some((participant, read));
}

#[then(regex = r"^(\w+)'s read includes the task$")]
fn read_includes_task(world: &mut Scenario, participant: String) {
    let s = &mut world.task_exchange;
    let (who, read) = s.last_read.as_ref().expect("read the channel first");
    assert_eq!(who, &participant);
    assert!(
        read["structuredContent"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["id"] == s.task()),
        "read omitted task {}: {read}",
        s.task()
    );
}

#[when(regex = r#"^(\w+) reports the progress "([^"]+)" on the task$"#)]
fn report_progress(world: &mut Scenario, worker: String, body: String) {
    let s = &mut world.task_exchange;
    let channel = s.channel().to_owned();
    let task = s.task().to_owned();
    s.call(
        &worker,
        "progress",
        json!({ "channel": channel, "task": task, "text": body }),
    );
}

#[when(regex = r#"^(\w+) writes the result "([^"]+)" that addresses (\w+)$"#)]
fn write_result(world: &mut Scenario, worker: String, body: String, requester: String) {
    let s = &mut world.task_exchange;
    let arguments = json!({
        "channel": s.channel(),
        "task": s.task(),
        "success": true,
        "text": body,
        "mentions": [s.identity(&requester)],
        "idem": RESULT_KEY,
    });
    let written = s.call(&worker, "result", arguments);
    s.result = Some(text(&written["structuredContent"], "id"));
    s.result_text = Some(body);
}

#[when(regex = r"^(\w+) retries the same result$")]
fn retry_result(world: &mut Scenario, worker: String) {
    let s = &mut world.task_exchange;
    let arguments = json!({
        "channel": s.channel(),
        "task": s.task(),
        "success": true,
        "text": s.result_text.as_deref().expect("write a result first"),
        "mentions": [s.identity(s.requester.as_deref().expect("name the requester first"))],
        "idem": RESULT_KEY,
    });
    let written = s.call(&worker, "result", arguments);
    s.result_retry = Some(text(&written["structuredContent"], "id"));
}

#[then(regex = r"^the retry returns the same result$")]
fn same_result(world: &mut Scenario) {
    let s = &mut world.task_exchange;
    assert_eq!(
        s.result_retry.as_deref(),
        s.result.as_deref(),
        "retry {:?} original {:?}",
        s.result_retry,
        s.result
    );
}

#[when(regex = r"^(\w+) acknowledges the task position$")]
fn acknowledge(world: &mut Scenario, worker: String) {
    let s = &mut world.task_exchange;
    let channel = s.channel().to_owned();
    let position = s.task_position.expect("observe the task position first");
    s.last_ack = Some(s.call(
        &worker,
        "ack",
        json!({ "channel": channel, "position": position }),
    ));
}

#[then(regex = r"^(\w+)'s read cursor is the task position$")]
fn cursor_at_task(world: &mut Scenario, worker: String) {
    let s = &mut world.task_exchange;
    let ack = s.last_ack.as_ref().expect("acknowledge first");
    assert_eq!(
        ack["structuredContent"]["cursor"],
        json!(s.task_position.expect("task position")),
        "{worker} cursor {:?}",
        ack["structuredContent"]["cursor"]
    );
}

#[when(regex = r"^(\w+) waits for addressed entries$")]
fn wait_for_entries(world: &mut Scenario, participant: String) {
    let s = &mut world.task_exchange;
    let result = s.call(&participant, "wait", json!({ "wait_ms": 30_000 }));
    s.last_wait = Some((participant, result));
}

#[then(regex = r#"^(\w+)'s wait returns the result "([^"]+)" for the original task$"#)]
fn wait_returns_result(world: &mut Scenario, participant: String, body: String) {
    let s = &mut world.task_exchange;
    let result = s.wait_result(&participant);
    let message = &result["structuredContent"]["items"][0]["message"];
    assert_eq!(message["kind"], json!("result"));
    assert_eq!(message["text"], json!(body));
    assert_eq!(message["refers_to"], json!(s.task()));
    assert_eq!(
        message["id"],
        json!(s.result.as_deref().expect("write a result first"))
    );
}

#[then(regex = r"^the result names (\w+) as author and that agent's owner$")]
fn result_provenance(world: &mut Scenario, worker: String) {
    let s = &mut world.task_exchange;
    let (_, result) = s.last_wait.as_ref().expect("complete a wait first");
    let addressed = &result["structuredContent"]["items"][0];
    assert_eq!(addressed["channel"], json!(s.channel()));
    let message = &addressed["message"];
    assert_eq!(message["author"], json!(s.identity(&worker)));
    assert_eq!(message["owner"], json!(s.owner(&worker)));
    assert_eq!(message["author_kind"], json!("agent"));
}

#[then(regex = r"^(\w+)'s succeeded tasks name the task, one progress report, and the result$")]
fn succeeded_task(world: &mut Scenario, requester: String) {
    let s = &mut world.task_exchange;
    let channel = s.channel().to_owned();
    let tasks = s.call(
        &requester,
        "tasks",
        json!({ "channel": channel, "state": "succeeded" }),
    );
    let held = &tasks["structuredContent"]["tasks"][0];
    assert_eq!(held["task"], json!(s.task()));
    assert_eq!(held["progress"], json!(1));
    assert_eq!(
        held["ended_by"]["id"],
        json!(s.result.as_deref().expect("write a result first"))
    );
}
