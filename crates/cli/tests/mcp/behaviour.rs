//! MCP protocol scenarios over real `airc mcp` processes.

use std::collections::BTreeMap;

use cucumber::{given, then, when};
use serde_json::{Value, json};

use super::Mcp;
use super::common::Party;

#[path = "behaviour/task_exchange.rs"]
mod task_exchange;

const FEATURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/features/mcp");

#[derive(cucumber::World, Default)]
struct Scenario {
    party: Option<Party>,
    server: Option<Mcp>,
    requests: BTreeMap<String, u64>,
    answers: BTreeMap<String, Value>,
    tools: Option<Vec<String>>,
    exit: Option<i32>,
    task_exchange: task_exchange::State,
}

impl std::fmt::Debug for Scenario {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Scenario")
            .field("requests", &self.requests.keys())
            .field("tools", &self.tools.as_ref().map(Vec::len))
            .field("exit", &self.exit)
            .finish_non_exhaustive()
    }
}

impl Scenario {
    fn server(&mut self) -> &mut Mcp {
        self.server.as_mut().expect("start the MCP server first")
    }

    fn remember(&mut self, label: &str, id: u64, answer: Value) {
        assert!(
            !self.requests.contains_key(label),
            "request {label} already named"
        );
        self.requests.insert(label.to_owned(), id);
        self.answers.insert(label.to_owned(), answer);
    }

    fn answer(&self, label: &str) -> &Value {
        self.answers
            .get(label)
            .unwrap_or_else(|| panic!("unknown request {label}"))
    }

    fn request_id(&self, label: &str) -> u64 {
        *self
            .requests
            .get(label)
            .unwrap_or_else(|| panic!("unknown request {label}"))
    }

    fn initialize(&mut self, version: &str, label: &str) {
        let id = self.server().send(
            "initialize",
            json!({
                "protocolVersion": version,
                "capabilities": {},
                "clientInfo": { "name": "test", "version": "0" },
            }),
        );
        let answer = self.server().answer(id);
        assert_eq!(
            answer["id"], id,
            "initialize {label} answered as {}",
            answer["id"]
        );
        self.remember(label, id, answer);
    }

    fn close(&mut self) {
        if let Some(server) = self.server.take() {
            let status = server.close();
            if self.exit.is_none() {
                self.exit = Some(status);
            }
        }
    }
}

fn arguments_for(case: &str) -> Value {
    match case {
        "no arguments" => json!({}),
        "a missing lease duration" => json!({ "channel": "ch", "contract": "msg" }),
        "a channel that is a number" => json!({ "channel": 7 }),
        "a misspelt wait argument" => json!({ "timeout_ms": 5 }),
        "an argument that names another operation" => json!({ "op": "stop" }),
        "arguments that read does not list" => {
            json!({ "channel": "ch:00", "wait_ms": 10, "ack": true })
        }
        other => panic!("unknown argument case {other}"),
    }
}

#[given(regex = r"^a participant whose daemon is not running$")]
fn participant_without_daemon(s: &mut Scenario) {
    assert!(s.party.is_none());
    s.party = Some(Party::new("mcp-protocol"));
}

#[given(regex = r"^that participant's MCP server starts$")]
fn start_server(s: &mut Scenario) {
    let party = s.party.as_ref().expect("create the participant first");
    assert!(s.server.is_none());
    s.server = Some(Mcp::spawn(party, &["mcp"], None));
}

#[given(regex = r#"^the client has initialized with protocol version "([^"]+)"$"#)]
fn already_initialized(s: &mut Scenario, version: String) {
    s.initialize(&version, "I1");
    s.server()
        .write(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
}

#[when(regex = r#"^the client initializes with protocol version "([^"]+)" as (\w+)$"#)]
fn initialize(s: &mut Scenario, version: String, label: String) {
    s.initialize(&version, &label);
}

#[when(regex = r"^the client sends the initialized notification$")]
fn initialized_notification(s: &mut Scenario) {
    s.server()
        .write(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
}

#[when(regex = r"^the client sends ping (\w+)$")]
fn send_ping(s: &mut Scenario, label: String) {
    let id = s.server().send("ping", json!({}));
    let answer = s.server().answer(id);
    assert_eq!(
        answer["id"], id,
        "ping {label} answered as {}",
        answer["id"]
    );
    s.remember(&label, id, answer);
}

#[when(regex = r#"^the client calls method "([^"]+)" as (\w+)$"#)]
fn call_method(s: &mut Scenario, method: String, label: String) {
    let id = s.server().send(&method, json!({}));
    let answer = s.server().answer(id);
    assert_eq!(
        answer["id"], id,
        "request {label} answered as {}",
        answer["id"]
    );
    s.remember(&label, id, answer);
}

#[when(regex = r#"^the client calls tool "([^"]+)" as (\w+)$"#)]
fn call_unknown_tool(s: &mut Scenario, tool: String, label: String) {
    let id = s
        .server()
        .send("tools/call", json!({ "name": tool, "arguments": {} }));
    let answer = s.server().answer(id);
    assert_eq!(
        answer["id"], id,
        "request {label} answered as {}",
        answer["id"]
    );
    s.remember(&label, id, answer);
}

#[when(regex = r#"^the client calls tool "([^"]+)" whose arguments are a list as (\w+)$"#)]
fn call_tool_with_list(s: &mut Scenario, tool: String, label: String) {
    let id = s
        .server()
        .send("tools/call", json!({ "name": tool, "arguments": [1] }));
    let answer = s.server().answer(id);
    assert_eq!(
        answer["id"], id,
        "request {label} answered as {}",
        answer["id"]
    );
    s.remember(&label, id, answer);
}

#[when(regex = r#"^the client calls tool "([^"]+)" with (.+) as (\w+)$"#)]
fn call_tool(s: &mut Scenario, tool: String, case: String, label: String) {
    let arguments = arguments_for(&case);
    let id = s.server().send(
        "tools/call",
        json!({ "name": tool, "arguments": arguments }),
    );
    let answer = s.server().answer(id);
    assert_eq!(
        answer["id"], id,
        "request {label} answered as {}",
        answer["id"]
    );
    let result = answer["result"].clone();
    let text = result["content"].as_array().unwrap().last().unwrap()["text"]
        .as_str()
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(text).unwrap(),
        result["structuredContent"]
    );
    s.remember(&label, id, answer);
}

#[when(regex = r"^the client lists resources as (\w+)$")]
fn list_resources(s: &mut Scenario, label: String) {
    let id = s.server().send("resources/list", json!({}));
    let answer = s.server().answer(id);
    assert_eq!(
        answer["id"], id,
        "request {label} answered as {}",
        answer["id"]
    );
    s.remember(&label, id, answer);
}

#[when(regex = r"^the client lists tools as (\w+)$")]
fn list_tools(s: &mut Scenario, label: String) {
    let id = s.server().send("tools/list", json!({}));
    let answer = s.server().answer(id);
    assert_eq!(
        answer["id"], id,
        "request {label} answered as {}",
        answer["id"]
    );
    let names = answer["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap().to_owned())
        .collect();
    s.tools = Some(names);
    s.remember(&label, id, answer);
}

#[when(regex = r"^the client writes a JSON value that is no object$")]
fn write_non_object(s: &mut Scenario) {
    s.server().write(&json!("not an object"));
}

#[when(regex = r"^the client writes a line that is no JSON$")]
fn write_non_json(s: &mut Scenario) {
    s.server().write_bytes(b"{not json\n");
}

#[when(regex = r"^the client writes a line that is no UTF-8$")]
fn write_non_utf8(s: &mut Scenario) {
    s.server().write_bytes(b"\xff\xfe\n");
}

#[when(regex = r"^the client sends a cancelled notification$")]
fn cancelled_notification(s: &mut Scenario) {
    s.server().write(&json!({
        "jsonrpc": "2.0",
        "method": "notifications/cancelled",
        "params": {}
    }));
}

#[when(regex = r"^the client closes the server input$")]
fn close_input(s: &mut Scenario) {
    s.close();
}

#[then(regex = r#"^initialize (\w+) answers with protocol version "([^"]+)"$"#)]
fn initialize_version(s: &mut Scenario, label: String, version: String) {
    let answer = s.answer(&label);
    assert_eq!(answer["id"], s.request_id(&label), "initialize {label} id");
    assert_eq!(
        answer["result"]["protocolVersion"], version,
        "initialize {label}: {answer}"
    );
}

#[then(regex = r"^initialize (\w+) names the server airc$")]
fn initialize_name(s: &mut Scenario, label: String) {
    let answer = s.answer(&label);
    assert_eq!(
        answer["result"]["serverInfo"]["name"], "airc",
        "initialize {label}: {answer}"
    );
}

#[then(regex = r"^initialize (\w+) advertises tools$")]
fn initialize_tools(s: &mut Scenario, label: String) {
    let answer = s.answer(&label);
    assert!(
        answer["result"]["capabilities"]["tools"].is_object(),
        "initialize {label}: {answer}"
    );
}

#[then(regex = r"^ping (\w+) returns an empty result$")]
fn ping_empty(s: &mut Scenario, label: String) {
    let answer = s.answer(&label);
    assert_eq!(answer["id"], s.request_id(&label), "ping {label} id");
    assert_eq!(answer["result"], json!({}), "ping {label}: {answer}");
}

#[then(regex = r"^request (\w+) fails with JSON-RPC code (-?\d+)$")]
fn jsonrpc_code(s: &mut Scenario, label: String, code: i64) {
    let answer = s.answer(&label);
    assert_eq!(answer["id"], s.request_id(&label), "request {label} id");
    assert_eq!(answer["error"]["code"], code, "request {label}: {answer}");
}

#[then(regex = r"^request (\w+) fails with a JSON-RPC error$")]
fn jsonrpc_error(s: &mut Scenario, label: String) {
    let answer = s.answer(&label);
    assert_eq!(answer["id"], s.request_id(&label), "request {label} id");
    assert!(
        answer["error"]["code"].is_i64(),
        "request {label}: {answer}"
    );
}

#[then(regex = r"^request (\w+) returns an empty resource list$")]
fn empty_resources(s: &mut Scenario, label: String) {
    let answer = s.answer(&label);
    assert_eq!(answer["id"], s.request_id(&label), "request {label} id");
    assert_eq!(
        answer["result"]["resources"],
        json!([]),
        "request {label}: {answer}"
    );
}

#[then(regex = r#"^the tool list omits "([^"]+)"$"#)]
fn tool_omitted(s: &mut Scenario, tool: String) {
    let names = s.tools.as_ref().expect("list tools first");
    assert!(
        !names.iter().any(|name| name == &tool),
        "tool list includes {tool}: {names:?}"
    );
}

#[then(regex = r#"^request (\w+) fails with tool error "([^"]+)"$"#)]
fn tool_error(s: &mut Scenario, label: String, code: String) {
    let answer = s.answer(&label);
    assert_eq!(answer["id"], s.request_id(&label), "request {label} id");
    let result = &answer["result"];
    assert_eq!(result["isError"], true, "request {label}: {result}");
    assert!(result["structuredContent"]["retryable"].is_boolean());
    assert_eq!(
        result["structuredContent"]["code"], code,
        "request {label}: {result}"
    );
}

#[then(regex = r"^the error for (\w+) names no path$")]
fn error_names_no_path(s: &mut Scenario, label: String) {
    let result = &s.answer(&label)["result"];
    let message = result["structuredContent"]["message"]
        .as_str()
        .expect("tool error message");
    assert!(!message.contains('/'), "tool error names a path: {message}");
}

#[then(regex = r"^the server exits with status (\d+)$")]
fn exit_status(s: &mut Scenario, status: i32) {
    assert_eq!(s.exit, Some(status), "exit status {:?}", s.exit);
}

#[test]
fn scenarios() {
    cucumber::Features::<Scenario>::new("AIRC_MCP_SCENARIO", FEATURES)
        .after(|world, _passed| {
            world.close();
            world.task_exchange.close();
            Box::pin(async {})
        })
        .run_blocking();
}

cucumber::step_usage_test!(Scenario, FEATURES);
