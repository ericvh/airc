use crate::common::{
    Party, WAIT, command_output, items, pair,
    process::{spawn_child, wait_for_child},
    text,
};
use serde_json::Value;
use std::process::Command;

#[test]
fn lease_commands_survive_restart_and_retry_after_release() {
    let mut party = Party::new("lease");
    party.start();
    let arbiter = text(&party.json(&["identity", "show"]), "identity");
    let channel = text(&party.json(&["channel", "create", "ops"]), "channel");
    let listing = ["contract", "list", &channel];
    assert_eq!(party.json(&listing)["contracts"], serde_json::json!([]));
    assert_eq!(
        party.plain(&listing, None),
        (String::new(), String::new(), 0)
    );
    let declare = [
        "contract",
        "declare",
        &channel,
        "build",
        "--arbiter",
        &arbiter,
        "--lease-ms",
        "8000",
        "--idem",
        "00000000000000000000000000000001",
    ];
    let contract = text(&party.json(&declare), "id");
    let mut repeat = vec!["--plain"];
    repeat.extend(declare);
    assert_eq!(
        party.plain(&repeat, None),
        (format!("{contract}\n"), String::new(), 0)
    );
    let declaration = format!(
        "{contract}  build\n  declared by {arbiter}  owner {arbiter}  kind -\n  arbiter {arbiter}  1 slot(s)  8000 ms  margin 0 ms\n"
    );
    assert_eq!(party.plain(&listing, None), (declaration, String::new(), 0));
    let mut result = vec!["--plain"];
    result.extend(listing);
    assert_eq!(
        party.plain(&result, None),
        (
            format!(
                "{contract}\t{arbiter}\t{arbiter}\t-\t{arbiter}\t1\t8000\t0\tyes\tyes\tbuild\n"
            ),
            String::new(),
            0,
        )
    );
    assert_eq!(
        party.error(&["lease", "request", &channel, "bad", "worker"]),
        ("invalid_argument".into(), 1)
    );
    assert_eq!(
        party.error(&["lease", "request", &channel, &contract, ""]),
        ("invalid_argument".into(), 1)
    );
    let request_args = [
        "lease",
        "request",
        &channel,
        &contract,
        "worker",
        "--auto-renew",
        "--idem",
        "00000000000000000000000000000002",
    ];
    let request = text(&party.json(&request_args), "id");
    let before = party.until(&listing, |value| {
        value["contracts"][0]["tokens"]["worker"]["leases"][0]["request"] == request
    });
    let fence = before["contracts"][0]["tokens"]["worker"]["counter"].clone();
    let before = before["contracts"][0]["tokens"]["worker"]["leases"][0]["deadline_ms"]
        .as_u64()
        .unwrap();
    party.stop();
    party.start();
    let state = party.until(&listing, |value| {
        value["contracts"][0]["tokens"]["worker"]["leases"][0]["deadline_ms"]
            .as_u64()
            .is_some_and(|deadline| deadline > before)
    });
    assert_eq!(state["contracts"][0]["tokens"]["worker"]["counter"], fence);
    let renew = [
        "lease",
        "renew",
        &channel,
        &contract,
        &request,
        "--idem",
        "00000000000000000000000000000003",
    ];
    let renewal = text(&party.json(&renew), "id");
    let release = [
        "lease",
        "release",
        &channel,
        &contract,
        &request,
        "--idem",
        "00000000000000000000000000000004",
    ];
    let released = text(&party.json(&release), "id");
    party.until(&listing, |value| {
        value["contracts"][0]["tokens"]["worker"]["leases"]
            .as_array()
            .is_some_and(Vec::is_empty)
    });
    assert_eq!(text(&party.json(&release), "id"), released);
    assert_eq!(text(&party.json(&renew), "id"), renewal);
    assert_eq!(text(&party.json(&request_args), "id"), request);
    assert_eq!(
        party.error(&["lease", "renew", &channel, &contract, &request]),
        ("not_found".into(), 1)
    );
    party.stop();
}

#[test]
fn tasks_are_requested_reported_and_listed() {
    let (alice, bob, channel) = pair(("task-a", "task-b"));
    let me = |party: &Party| text(&party.json(&["daemon", "status"]), "identity");
    let (alice_id, bob_id) = (me(&alice), me(&bob));

    // Nothing yet, in each output mode.
    assert_eq!(
        alice.json(&["task", "list", &channel])["tasks"],
        Value::Array(vec![])
    );
    assert_eq!(
        alice.plain(&["task", "list", &channel], None),
        (String::new(), String::new(), 0)
    );
    assert_eq!(
        alice.plain(&["--plain", "task", "list", &channel], None),
        (String::new(), String::new(), 0)
    );
    assert_eq!(
        bob.json(&["message", "wait"])["items"],
        Value::Array(vec![])
    );

    // A request addressed to Bob. Repeating it with its key writes once.
    let key = "00112233445566778899aabbccddeeff";
    let request = [
        "task",
        "request",
        &channel,
        "count the words",
        "--mention",
        &bob_id,
        "--deadline-in",
        "3600",
        "--idem",
        key,
    ];
    let task = text(&alice.json(&request), "id");
    assert_eq!(text(&alice.json(&request), "id"), task);
    assert_eq!(
        items(&alice.json(&["task", "list", &channel]), "tasks").len(),
        1
    );

    // Bob is woken by it and by nothing else.
    alice.json(&["message", "send", &channel, "not for anyone"]);
    let woken = bob.json(&["message", "wait", "--timeout", "30"]);
    let addressed = items(&woken, "items");
    assert_eq!(addressed.len(), 1);
    assert_eq!(
        (&addressed[0]["channel"], &addressed[0]["channel_kind"]),
        (&channel.clone().into(), &"group".into())
    );
    let message = &addressed[0]["message"];
    assert_eq!(
        (
            &message["kind"],
            &message["id"],
            &message["text"],
            &message["addressed"]
        ),
        (
            &"request".into(),
            &task.clone().into(),
            &"count the words".into(),
            &true.into()
        )
    );
    // An author that is its own owner names no other owner.
    assert_eq!(
        (&message["author"], message.get("owner")),
        (&alice_id.clone().into(), None)
    );
    assert_eq!(message["author_kind"], Value::Null);
    // A plain record names the requester's owner: itself here.
    let (plain, _, _) = alice.plain(&["--plain", "task", "list", &channel], None);
    let fields: Vec<&str> = plain.lines().next().unwrap().split('\t').collect();
    assert_eq!(
        (fields[2], fields[3]),
        (alice_id.as_str(), alice_id.as_str())
    );
    // Waiting moves no cursor: the entry is still unread.
    assert_eq!(items(&bob.json(&["message", "wait"]), "items").len(), 1);
    let position = message["position"].as_u64().unwrap();
    bob.json(&["message", "ack", &channel, &position.to_string()]);
    assert_eq!(
        bob.json(&["message", "wait"])["items"],
        Value::Array(vec![])
    );
    // Marking it unread moves the cursor back to just before it, in every
    // output form, and the entry addresses bob again.
    let before = (position - 1).to_string();
    assert_eq!(
        bob.json(&["message", "unread", &channel, &task]),
        serde_json::json!({ "cursor": position - 1 })
    );
    assert_eq!(
        bob.plain(&["--plain", "message", "unread", &channel, &task], None),
        (format!("{before}\t-\n"), String::new(), 0)
    );
    assert_eq!(
        bob.plain(&["message", "unread", &channel, &task], None),
        (format!("Read cursor at {before}\n"), String::new(), 0)
    );
    assert_eq!(items(&bob.json(&["message", "wait"]), "items").len(), 1);
    assert_eq!(
        bob.error(&["message", "unread", &channel, &alice_id]),
        ("invalid_argument".into(), 1)
    );
    // A well-formed token of no held message.
    let last = if task.ends_with('0') { '1' } else { '0' };
    let unknown = format!("{}{last}", &task[..task.len() - 1]);
    assert_eq!(
        bob.error(&["message", "unread", &channel, &unknown]),
        ("not_found".into(), 1)
    );
    bob.json(&["message", "ack", &channel, &position.to_string()]);

    // Progress, then a result that ends the task.
    bob.json(&["task", "progress", &channel, &task, "halfway"]);
    let result = text(
        &bob.json(&[
            "task",
            "result",
            &channel,
            &task,
            "three words",
            "--mention",
            &alice_id,
        ]),
        "id",
    );
    let listed = alice.until(&["task", "list", &channel], |r| {
        r["tasks"][0]["state"] == "succeeded"
    });
    let held = &listed["tasks"][0];
    assert_eq!(
        (&held["task"], &held["channel"]),
        (&task.clone().into(), &channel.clone().into())
    );
    assert_eq!(
        (&held["progress"], &held["latest_progress"]["text"]),
        (&1.into(), &"halfway".into())
    );
    assert_eq!(
        (
            &held["ended_by"]["id"],
            &held["ended_by"]["kind"],
            &held["ended_by"]["refers_to"]
        ),
        (&result.into(), &"result".into(), &task.clone().into())
    );
    assert!(held["deadline_ms"].is_u64());
    assert_eq!(
        items(&alice.json(&["message", "wait"]), "items")[0]["message"]["text"],
        "three words"
    );
    // Later events do not reopen or change it.
    bob.json(&[
        "task",
        "result",
        &channel,
        &task,
        "changed my mind",
        "--failed",
    ]);
    alice.json(&["task", "cancel", &channel, &task]);

    // Only the requester withdraws a request; a result may report failure.
    let second = text(&alice.json(&["task", "request", &channel, "second"]), "id");
    let third = text(&alice.json(&["task", "request", &channel, "third"]), "id");
    bob.until(&["task", "list", &channel], |r| {
        r["tasks"].as_array().unwrap().len() == 3
    });
    assert_eq!(
        bob.error(&["task", "cancel", &channel, &second]),
        ("not_found".into(), 1)
    );
    alice.json(&["task", "cancel", &channel, &second]);
    bob.json(&["task", "result", &channel, &third, "could not", "--failed"]);
    let listed = alice.until(&["task", "list", &channel], |r| {
        r["tasks"][2]["state"] == "failed"
    });
    let states: Vec<&str> = listed["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["state"].as_str().unwrap())
        .collect();
    assert_eq!(states, ["succeeded", "cancelled", "failed"]);
    let open = alice.json(&["task", "list", &channel, "--state", "open"]);
    assert_eq!(open["tasks"], Value::Array(vec![]));
    let cancelled = alice.json(&["task", "list", &channel, "--state", "cancelled"]);
    assert_eq!(cancelled["tasks"][0]["task"], second);

    // Text, plain, and quiet forms.
    let (out, err, exit) = alice.plain(&["task", "list", &channel, "--state", "failed"], None);
    assert!(out.starts_with("failed ") && out.contains("third") && out.contains(&third));
    assert_eq!((err.as_str(), exit), ("", 0));
    let (out, _, _) = alice.plain(&["--plain", "task", "list", &channel], None);
    let rows: Vec<Vec<&str>> = out.lines().map(|line| line.split('\t').collect()).collect();
    assert_eq!(rows.len(), 3);
    assert!(rows.iter().all(|row| row.len() == 10));
    // Who ended each task: the worker, the requester, the worker.
    assert_eq!(
        (rows[0][9], rows[1][9], rows[2][9]),
        (bob_id.as_str(), alice_id.as_str(), bob_id.as_str())
    );
    assert_eq!(
        (rows[0][0], rows[0][1], rows[0][2], rows[0][6], rows[0][8]),
        (
            task.as_str(),
            "succeeded",
            alice_id.as_str(),
            "1",
            "count the words"
        )
    );
    assert_eq!((rows[1][5], rows[1][7] != "-"), ("-", true));
    let (out, _, exit) = alice.plain(&["--plain", "task", "request", &channel, "fourth"], None);
    assert!(out.starts_with("msg:") && out.lines().count() == 1 && exit == 0);
    assert_eq!(
        alice.plain(&["--quiet", "task", "request", &channel, "fifth"], None),
        (String::new(), String::new(), 0)
    );

    // Errors.
    assert_eq!(
        bob.error(&["task", "progress", &channel, "msg:zz", "x"]),
        ("invalid_argument".into(), 1)
    );
    assert_eq!(bob.error(&["task", "list", "ch:00"]).0, "invalid_argument");
    let other = text(&alice.json(&["channel", "create", "elsewhere"]), "channel");
    assert_eq!(
        bob.error(&["task", "list", &other]),
        ("unknown_channel".into(), 1)
    );
    let usage = bob.run(&["task", "request", &channel]);
    assert_eq!((usage.status.code(), usage.stdout.len()), (Some(2), 0));
    // With --json a usage error is a result object too.
    assert_eq!(
        bob.error(&["task", "request", &channel]),
        ("usage".into(), 2)
    );
    assert_eq!(bob.error(&["no-such-command"]), ("usage".into(), 2));
    // A report needs a task: a chat entry is none.
    let chat = text(
        &alice.json(&["message", "send", &channel, "plain talk"]),
        "id",
    );
    bob.until(&["message", "read", &channel, "--after", "0"], |r| {
        r["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["id"] == chat.as_str())
    });
    assert_eq!(
        bob.error(&["task", "progress", &channel, &chat, "x"]),
        ("not_found".into(), 1)
    );
    assert_eq!(
        bob.error(&["task", "result", &channel, &chat, "x"]),
        ("not_found".into(), 1)
    );
    // A reader that closes the pipe early is no failure.
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let stderr = tempfile::NamedTempFile::new().unwrap();
    let mut command = bob.command(&["schema"]);
    command.stdout(writer).stderr(stderr.reopen().unwrap());
    let mut child = spawn_child(command).unwrap();
    let status = wait_for_child(&mut child, WAIT).unwrap();
    assert_eq!(status.code(), Some(0));
    assert_eq!(stderr.as_file().metadata().unwrap().len(), 0);
    let (_, err, exit) = bob.plain(&["task", "cancel", &channel, &third], None);
    assert!(err.starts_with("airc: ") && exit == 1);
}

#[test]
fn two_agents_of_different_owners_exchange_a_task_under_an_observer() {
    let scripts = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/examples");
    let human = Party::new("x-human");
    let (owner_one, owner_two) = (Party::new("x-owner-1"), Party::new("x-owner-2"));
    let mut requester = Party::new("x-requester");
    let mut worker = Party::new("x-worker");
    let delegate = |owner: &Party, agent: &Party| {
        let contact = text(&agent.json(&["identity", "show"]), "contact");
        let issued = owner.json(&["identity", "delegate", &contact]);
        agent.json(&["identity", "adopt", &text(&issued, "delegation")]);
    };
    delegate(&owner_one, &requester);
    delegate(&owner_two, &worker);
    let mut human = human;
    human.start();
    requester.start();
    worker.start();

    // The requester's channel has the human as observer; the worker joins
    // by invitation.
    let human_status = human.json(&["daemon", "status"]);
    let channel = text(
        &requester.json(&[
            "channel",
            "create",
            "jobs",
            "--observer",
            &text(&human_status, "contact"),
        ]),
        "channel",
    );
    let invite = text(&requester.json(&["channel", "invite", &channel]), "invite");
    worker.json(&["channel", "join", &invite]);
    worker.until(&["channel", "list"], |r| r["channels"][0]["member"] == true);
    human.json(&[
        "peer",
        "add",
        &text(&requester.json(&["daemon", "status"]), "addr"),
    ]);
    human.json(&["channel", "join", &channel]);
    let worker_id = text(&worker.json(&["daemon", "status"]), "identity");

    let script = |name: &str, args: &[&str]| {
        let mut command = Command::new("sh");
        command
            .arg(scripts.join(name))
            .args(args)
            .env("AIRC", env!("CARGO_BIN_EXE_airc"));
        command
    };
    let serving = script("worker.sh", &[worker.dir.to_str().unwrap()]);
    let asking = script(
        "requester.sh",
        &[
            requester.dir.to_str().unwrap(),
            &channel,
            &worker_id,
            "shout this",
        ],
    );
    let (asked, served) = std::thread::scope(|scope| {
        let worker = scope.spawn(move || command_output(serving, None).unwrap());
        let asked = command_output(asking, None).unwrap();
        (asked, worker.join().unwrap())
    });
    assert_eq!(
        (
            String::from_utf8_lossy(&asked.stdout).trim(),
            asked.status.code()
        ),
        ("SHOUT THIS", Some(0)),
        "{}",
        String::from_utf8_lossy(&asked.stderr)
    );
    assert!(served.status.success(), "{served:?}");

    // The human reads both entries, each with the owner that answers for
    // its author.
    let owner = |party: &Party| text(&party.json(&["identity", "show"]), "identity");
    let read = human.until(&["message", "read", &channel, "--after", "0"], |r| {
        r["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["kind"] == "result")
    });
    let entry = |kind: &str| {
        items(&read, "items")
            .into_iter()
            .find(|i| i["kind"] == kind)
            .unwrap()
    };
    let (request, result) = (entry("request"), entry("result"));
    assert_eq!(
        (&request["text"], &request["owner"], &request["author_kind"]),
        (
            &"shout this".into(),
            &owner(&owner_one).into(),
            &"agent".into()
        )
    );
    assert_eq!(
        (
            &result["text"],
            &result["owner"],
            &result["author_kind"],
            &result["refers_to"]
        ),
        (
            &"SHOUT THIS".into(),
            &owner(&owner_two).into(),
            &"agent".into(),
            &request["id"]
        )
    );
    let members = human.json(&["channel", "members", &channel]);
    let observer = items(&members, "members")
        .into_iter()
        .find(|m| m["me"] == true)
        .unwrap();
    assert_eq!(
        (&observer["permanent"], &observer["role"]),
        (&true.into(), &"reader".into())
    );
    let tasks = human.json(&["task", "list", &channel]);
    assert_eq!(tasks["tasks"][0]["state"], "succeeded");
}
