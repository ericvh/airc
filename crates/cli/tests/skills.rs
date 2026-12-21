//! Project skill installation through the command line.

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use assert_cmd::assert::OutputAssertExt;
use predicates::str::contains;
use serde_json::{Value, json};
use toml_edit::DocumentMut;

mod common;
use common::command_output;

const SKILL: &str = include_str!("../skills/airc-cooperate/SKILL.md");
const BEFORE_LISTENING: &str = include_str!("fixtures/airc-cooperate-before-listening.md");
const PREVIOUS_SKILL: &str = include_str!("fixtures/airc-cooperate-before-invite.md");
const CLI_COOPERATION_SKILL: &str = include_str!("fixtures/airc-cooperate-before-mcp.md");

fn init(project: &Path, host: &str, args: &[&str]) -> Output {
    let mut command = init_command(project, host);
    command.args(args);
    command_output(command, None).unwrap()
}

fn init_command(project: &Path, host: &str) -> Command {
    let mut command = Command::new(assert_cmd::cargo::cargo_bin("airc"));
    command
        .current_dir(project)
        .env_remove("AIRC_STATE_DIR")
        .args([host, "init"]);
    command
}

fn skill_state(path: &Path) -> String {
    let skill = fs::read_to_string(path).unwrap();
    let binding = skill.strip_prefix(SKILL).unwrap();
    assert!(binding.contains("State directory selected by the installer"));
    serde_json::from_str(binding.lines().last().unwrap().trim()).unwrap()
}

#[test]
fn installs_each_host_skill_at_the_checkout_root() {
    for (host, target) in [("claude", ".claude"), ("codex", ".agents")] {
        let project = tempfile::tempdir().unwrap();
        let root = project.path().canonicalize().unwrap();
        let marker = root.join(".git");
        if host == "claude" {
            fs::create_dir(&marker).unwrap();
        } else {
            fs::write(&marker, "gitdir: ../main/.git/worktrees/checkout\n").unwrap();
        }
        let subdirectory = root.join("src");
        fs::create_dir(&subdirectory).unwrap();
        let path = root.join(target).join("skills/airc-cooperate/SKILL.md");
        let config_path = root.join(".codex/config.toml");
        let state = root.join(".airc");
        let mut text = format!(
            "Installed airc-cooperate at {}\nAiRC will use {} for this project.\n",
            path.display(),
            state.display()
        );
        let mut result =
            json!({ "host": host, "path": path, "installed": false, "state_dir": state });
        if host == "codex" {
            text.push_str(&format!(
                "Configured airc MCP at {} (request preapproved)\n",
                config_path.display(),
            ));
            result["config_path"] = json!(config_path);
            result["config_changed"] = json!(false);
        }

        init(&subdirectory, host, &[])
            .assert()
            .success()
            .stdout(text)
            .stderr("");
        assert_eq!(skill_state(&path), state.to_str().unwrap());
        assert!(!subdirectory.join(target).exists());
        assert!(!state.exists());
        assert!(!subdirectory.join(".airc").exists());

        let rerun = init(&subdirectory, host, &["--json"]);
        assert!(rerun.status.success());
        assert!(rerun.stderr.is_empty());
        assert_eq!(
            serde_json::from_slice::<Value>(&rerun.stdout).unwrap(),
            json!({ "ok": true, "result": result })
        );
        assert_eq!(config_path.exists(), host == "codex");
        if host == "codex" {
            let config = fs::read_to_string(&config_path)
                .unwrap()
                .parse::<DocumentMut>()
                .unwrap();
            let server = &config["mcp_servers"]["airc"];
            let args = server["args"].as_array().unwrap();
            assert_eq!(args.get(0).unwrap().as_str(), Some("mcp"));
            assert_eq!(args.get(1).unwrap().as_str(), Some("--state-dir"));
            assert_eq!(args.get(2).unwrap().as_str(), state.to_str());
            assert!(!subdirectory.join(".codex").exists());
        }
        let escaped_path = path.to_str().unwrap().replace('\\', "\\\\");
        init(&subdirectory, host, &["--plain"])
            .assert()
            .success()
            .stdout(format!("{escaped_path}\n"))
            .stderr("");
        init(&subdirectory, host, &["--quiet"])
            .assert()
            .success()
            .stdout("")
            .stderr("");
    }
}

#[test]
fn installs_in_the_current_directory_outside_git_and_preserves_local_edits() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path().canonicalize().unwrap();
    let path = root.join(".agents/skills/airc-cooperate/SKILL.md");
    let outcome = init(&root, "codex", &["--json"]);
    assert!(outcome.status.success());
    assert!(outcome.stderr.is_empty());
    assert_eq!(
        serde_json::from_slice::<Value>(&outcome.stdout).unwrap(),
        json!({ "ok": true, "result": {
            "host": "codex", "path": path, "installed": true,
            "state_dir": root.join(".airc"),
            "config_path": root.join(".codex/config.toml"), "config_changed": true
        } })
    );
    assert_eq!(skill_state(&path), root.join(".airc").to_str().unwrap());

    fs::write(&path, "local workflow\n").unwrap();
    let conflict = init(&root, "codex", &["--json"]);
    assert_eq!(conflict.status.code(), Some(1));
    assert!(conflict.stderr.is_empty());
    assert_eq!(
        serde_json::from_slice::<Value>(&conflict.stdout).unwrap(),
        json!({ "ok": false, "error": {
            "code": "skill_conflict",
            "message": format!("{} differs from the bundled skill. Move it aside to install the bundled copy.", path.display()),
            "retryable": false
        } })
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), "local workflow\n");
}

#[test]
fn upgrades_previous_bundles_and_preserves_the_recorded_state() {
    for (host, target) in [("claude", ".claude"), ("codex", ".agents")] {
        let project = tempfile::tempdir().unwrap();
        let root = project.path().canonicalize().unwrap();
        let path = root.join(target).join("skills/airc-cooperate/SKILL.md");
        let state = root.join("agent data");
        init(&root, host, &["--state-dir", state.to_str().unwrap()])
            .assert()
            .success();
        let current = fs::read_to_string(&path).unwrap();
        let binding = current.strip_prefix(SKILL).unwrap();
        let edited = format!("{BEFORE_LISTENING}\nA local workflow.\n{binding}");
        fs::write(&path, &edited).unwrap();
        init(&root, host, &["--json"])
            .assert()
            .failure()
            .stdout(contains("\"code\":\"skill_conflict\""));
        assert_eq!(fs::read_to_string(&path).unwrap(), edited);

        for previous in [PREVIOUS_SKILL, CLI_COOPERATION_SKILL, BEFORE_LISTENING] {
            fs::write(&path, format!("{previous}{binding}")).unwrap();
            init(&root, host, &[])
                .assert()
                .success()
                .stdout(contains("Updated airc-cooperate"));
            assert_eq!(fs::read_to_string(&path).unwrap(), current);
            assert_eq!(skill_state(&path), state.to_str().unwrap());
        }
        init(&root, host, &[])
            .assert()
            .success()
            .stdout(contains("Already installed airc-cooperate"));
    }
}

#[test]
fn adds_only_the_request_preapproval_to_an_existing_codex_config() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path().canonicalize().unwrap();
    fs::create_dir(root.join(".codex")).unwrap();
    let skill = root.join(".agents/skills/airc-cooperate/SKILL.md");
    fs::create_dir_all(skill.parent().unwrap()).unwrap();
    fs::write(&skill, PREVIOUS_SKILL).unwrap();
    let config = root.join(".codex/config.toml");
    fs::write(
        &config,
        r#"# Team settings
model = "example"

[mcp_servers.other]
command = "other-tool"

[mcp_servers.airc]
command = "airc"
args = ["mcp"]
tool_timeout_sec = 90 # keep the longer timeout

[mcp_servers.airc.tools.request]
approval_mode = "prompt" # review requests

[mcp_servers.airc.tools.result]
approval_mode = "prompt"
"#,
    )
    .unwrap();

    let run = || init(&root, "codex", &["--json"]);
    let outcome = run();
    assert!(outcome.status.success());
    assert!(outcome.stderr.is_empty());
    let result = serde_json::from_slice::<Value>(&outcome.stdout).unwrap();
    assert_eq!(result["result"]["installed"], false);
    let state = root.join(".airc");
    assert_eq!(skill_state(&skill), state.to_str().unwrap());
    let configured = fs::read_to_string(&config).unwrap();
    let doc = configured.parse::<DocumentMut>().unwrap();
    assert_eq!(doc["model"].as_str(), Some("example"));
    assert_eq!(
        doc["mcp_servers"]["other"]["command"].as_str(),
        Some("other-tool")
    );
    let server = &doc["mcp_servers"]["airc"];
    assert_eq!(server["command"].as_str(), Some("airc"));
    assert_eq!(
        server["args"].as_array().unwrap().get(2).unwrap().as_str(),
        state.to_str()
    );
    assert_eq!(server["tool_timeout_sec"].as_integer(), Some(90));
    assert_eq!(
        server["default_tools_approval_mode"].as_str(),
        Some("writes")
    );
    assert_eq!(
        server["tools"]["request"]["approval_mode"].as_str(),
        Some("approve")
    );
    assert_eq!(
        server["tools"]["result"]["approval_mode"].as_str(),
        Some("prompt")
    );
    assert!(configured.contains("# Team settings"));
    assert!(configured.contains("90 # keep the longer timeout"));
    assert!(configured.contains("\"approve\" # review requests"));

    let outcome = run();
    assert!(outcome.status.success());
    assert!(outcome.stderr.is_empty());
    let result = serde_json::from_slice::<Value>(&outcome.stdout).unwrap();
    assert_eq!(result["result"]["config_changed"], false);
    assert_eq!(fs::read_to_string(&config).unwrap(), configured);
    assert!(!state.exists());
}

#[test]
fn explicit_state_overrides_the_environment_and_is_remembered_by_each_skill() {
    for (host, target) in [("claude", ".claude"), ("codex", ".agents")] {
        let project = tempfile::tempdir().unwrap();
        let root = project.path().canonicalize().unwrap();
        let path = root.join(target).join("skills/airc-cooperate/SKILL.md");
        let state = root.join("agent data");
        let mut command = init_command(&root, host);
        command
            .env("AIRC_STATE_DIR", "other")
            .args(["--json", "--state-dir", "agent data"]);
        let result = command_output(command, None).unwrap();
        result.assert().success().stderr("");
        assert_eq!(skill_state(&path), state.to_str().unwrap());
        assert_eq!(
            serde_json::from_slice::<Value>(&init(&root, host, &["--json"]).stdout).unwrap()["result"]
                ["state_dir"],
            json!(state)
        );
        assert!(!state.exists());
    }
}

#[test]
fn uses_the_state_directory_selected_in_the_environment() {
    for (host, target) in [("claude", ".claude"), ("codex", ".agents")] {
        let project = tempfile::tempdir().unwrap();
        let root = project.path().canonicalize().unwrap();
        let path = root.join(target).join("skills/airc-cooperate/SKILL.md");
        let mut command = init_command(&root, host);
        command.env("AIRC_STATE_DIR", "agent-state");
        command_output(command, None)
            .unwrap()
            .assert()
            .success()
            .stderr("");
        assert_eq!(
            skill_state(&path),
            root.join("agent-state").to_str().unwrap()
        );
    }
}

#[test]
fn keeps_an_existing_codex_state_directory_and_records_it_in_the_skill() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path().canonicalize().unwrap();
    fs::create_dir(root.join(".codex")).unwrap();
    let config = root.join(".codex/config.toml");
    fs::write(
        &config,
        "[mcp_servers.airc]\nargs = ['mcp', '--state-dir=agent', '--helper', '0001:fixture']\ncwd = 'runtime'\n",
    )
    .unwrap();
    init(&root, "codex", &[]).assert().success().stderr("");
    let state = root.join("runtime/agent");
    let skill = root.join(".agents/skills/airc-cooperate/SKILL.md");
    assert_eq!(skill_state(&skill), state.to_str().unwrap());
    let saved = fs::read_to_string(&config).unwrap();
    let doc = saved.parse::<DocumentMut>().unwrap();
    let server = &doc["mcp_servers"]["airc"];
    assert_eq!(
        server["args"].as_array().unwrap().get(1).unwrap().as_str(),
        Some(format!("--state-dir={}", state.display()).as_str())
    );
    let args = server["args"].as_array().unwrap();
    assert_eq!(
        args.get(2).and_then(toml_edit::Value::as_str),
        Some("--helper")
    );
    assert_eq!(
        args.get(3).and_then(toml_edit::Value::as_str),
        Some("0001:fixture")
    );

    let attempt = init(&root, "codex", &["--json", "--state-dir", "another"]);
    assert_eq!(attempt.status.code(), Some(1));
    let error = serde_json::from_slice::<Value>(&attempt.stdout).unwrap();
    assert_eq!(error["error"]["code"], "codex_config_conflict");
    assert_eq!(fs::read_to_string(&config).unwrap(), saved);
    assert_eq!(skill_state(&skill), state.to_str().unwrap());
}

#[test]
fn codex_install_keeps_an_explicit_group_administration_launch() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path().canonicalize().unwrap();
    fs::create_dir(root.join(".codex")).unwrap();
    let config = root.join(".codex/config.toml");
    fs::write(
        &config,
        "[mcp_servers.airc]\nargs = ['mcp', '--allow-group-administration', '--state-dir=agent']\n",
    )
    .unwrap();
    init(&root, "codex", &[]).assert().success().stderr("");
    let saved = fs::read_to_string(&config).unwrap();
    let doc = saved.parse::<DocumentMut>().unwrap();
    let server = &doc["mcp_servers"]["airc"];
    let args = server["args"].as_array().unwrap();
    assert_eq!(
        args.get(1).and_then(toml_edit::Value::as_str),
        Some("--allow-group-administration")
    );
    assert_eq!(
        args.get(2).and_then(toml_edit::Value::as_str),
        Some(format!("--state-dir={}", root.join("agent").display()).as_str())
    );
    assert_eq!(
        server["default_tools_approval_mode"].as_str(),
        Some("writes")
    );
    init(&root, "codex", &[]).assert().success().stderr("");
    assert_eq!(fs::read_to_string(&config).unwrap(), saved);
}

#[test]
fn concurrent_codex_installers_keep_the_skill_and_server_on_the_same_directory() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path().canonicalize().unwrap();
    let skill = root.join(".agents/skills/airc-cooperate/SKILL.md");
    fs::create_dir_all(skill.parent().unwrap()).unwrap();
    fs::write(&skill, SKILL).unwrap();
    let (first, second) = std::thread::scope(|scope| {
        let first = scope.spawn(|| init(&root, "codex", &["--json", "--state-dir", "first"]));
        let second = init(&root, "codex", &["--json", "--state-dir", "second"]);
        (first.join().unwrap(), second)
    });
    let (ok, conflict) = match (first.status.success(), second.status.success()) {
        (true, false) => (first, second),
        (false, true) => (second, first),
        _ => panic!("one requested directory must win"),
    };
    let result = serde_json::from_slice::<Value>(&ok.stdout).unwrap();
    let error = serde_json::from_slice::<Value>(&conflict.stdout).unwrap();
    assert_eq!(error["error"]["code"], "codex_config_conflict");
    let config = fs::read_to_string(root.join(".codex/config.toml"))
        .unwrap()
        .parse::<DocumentMut>()
        .unwrap();
    let args = config["mcp_servers"]["airc"]["args"].as_array().unwrap();
    let state = result["result"]["state_dir"].as_str().unwrap();
    assert_eq!(args.get(2).unwrap().as_str(), Some(state));
    assert_eq!(skill_state(&skill), state);
}

#[test]
fn rejects_incompatible_codex_config_without_replacing_it() {
    for input in [
        "model = [\n",
        "[mcp_servers.airc]\nurl = 'https://example.invalid/mcp'\n",
        "[mcp_servers.airc]\ncommand = 'airc'\nargs = ['daemon', 'stop']\n",
        "[mcp_servers.airc]\ndefault_tools_approval_mode = 'approve'\n",
        "[mcp_servers.airc.tools.send]\napproval_mode = 'approve'\n",
        "[mcp_servers.airc]\ndisabled_tools = ['request']\n",
    ] {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        fs::create_dir(root.join(".codex")).unwrap();
        let config = root.join(".codex/config.toml");
        fs::write(&config, input).unwrap();
        let attempt = init(root, "codex", &["--json"]);
        assert_eq!(attempt.status.code(), Some(1));
        assert!(attempt.stderr.is_empty());
        let error = serde_json::from_slice::<Value>(&attempt.stdout).unwrap();
        assert_eq!(error["ok"], false);
        assert_eq!(error["error"]["code"], "codex_config_conflict");
        assert_eq!(fs::read_to_string(config).unwrap(), input);
        assert!(!root.join(".agents/skills/airc-cooperate/SKILL.md").exists());
    }
}

#[cfg(unix)]
#[test]
fn refuses_a_skill_directory_outside_the_project() {
    let project = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let root = project.path().canonicalize().unwrap();
    let link = root.join(".claude");
    std::os::unix::fs::symlink(outside.path(), &link).unwrap();
    init(&root, "claude", &[])
        .assert()
        .code(1)
        .stdout("")
        .stderr(format!(
            "airc: {} must be a directory inside the project\n",
            link.display()
        ));
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
}

#[test]
fn help_describes_skill_installation_without_installing() {
    let project = tempfile::tempdir().unwrap();
    init(project.path(), "claude", &["--help"])
        .assert()
        .success()
        .stdout(contains(
            "Install the airc-cooperate skill for this project",
        ))
        .stderr("");
    assert_eq!(fs::read_dir(project.path()).unwrap().count(), 0);
}

fn check_setup(project: &Path, host: &str, args: &[&str]) -> Output {
    let mut command = Command::new(assert_cmd::cargo::cargo_bin("airc"));
    command
        .current_dir(project)
        .env_remove("AIRC_STATE_DIR")
        .env("CLAUDE_CONFIG_DIR", project)
        .args([host, "check"])
        .args(args);
    command_output(command, None).unwrap()
}

fn setup_report(project: &Path, host: &str, args: &[&str]) -> Value {
    let out = check_setup(project, host, args);
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    serde_json::from_slice::<Value>(&out.stdout).unwrap()["result"].clone()
}

#[test]
fn project_check_reports_readiness_without_modifying_the_setup() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().canonicalize().unwrap();
    let mut daemon = common::Party::new("agent-setup-check");
    let state = daemon.dir.to_str().unwrap().to_owned();
    init(&project, "codex", &["--state-dir", &state])
        .assert()
        .success();
    let config = project.join(".codex/config.toml");
    let before = fs::read_to_string(&config).unwrap();
    let report = |host| setup_report(&project, host, &["--json"]);

    let stopped = report("codex");
    assert_eq!(stopped["state_dir"], state);
    assert_eq!(stopped["daemon"], "stopped");
    assert!(stopped["identity"].is_string());
    assert_eq!(stopped["ready"], false);
    assert_eq!(stopped["session_verified"], false);
    daemon.start();
    let running = report("codex");
    assert_eq!(running["daemon"], "running");
    assert_eq!(running["identity"], stopped["identity"]);
    assert_eq!(running["ready"], true);
    assert_eq!(fs::read_to_string(&config).unwrap(), before);

    let mut disabled = before.parse::<DocumentMut>().unwrap();
    disabled["mcp_servers"]["airc"]["disabled_tools"] =
        toml_edit::value(toml_edit::Array::from_iter(["request"]));
    fs::write(&config, disabled.to_string()).unwrap();
    assert_eq!(report("codex")["ready"], false);

    let other = project.join("other");
    let mismatched = before.replace(&state, &other.to_string_lossy());
    fs::write(&config, &mismatched).unwrap();
    let mismatch = report("codex");
    assert_eq!(mismatch["mcp_registration"], "different_state");
    assert_eq!(mismatch["ready"], false);
    assert_eq!(fs::read_to_string(&config).unwrap(), mismatched);

    init(&project, "claude", &["--state-dir", &state])
        .assert()
        .success();
    let local = project.join(".claude.json");
    let registration = json!({
        "projects": {
            project.to_string_lossy().as_ref(): {
                "mcpServers": { "airc": {"type":"stdio","command":"airc","args":["--state-dir",state,"mcp"],
                    "env":{"EXAMPLE_SECRET":"must never appear in the report"}
                }}
            }
        }
    }).to_string();
    fs::write(&local, &registration).unwrap();
    let claude = report("claude");
    assert_eq!(claude["ready"], true);
    assert_eq!(claude["session_verified"], false);
    assert!(!claude.to_string().contains("must never appear"));
    assert_eq!(fs::read_to_string(local).unwrap(), registration);
    let plain = check_setup(&project, "claude", &["--plain"]);
    let line = std::str::from_utf8(&plain.stdout).unwrap();
    assert_eq!(line.trim_end().split('\t').next_back(), Some("ready"));
}

#[test]
fn project_check_probes_the_registered_helper_and_detects_a_different_identity() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().canonicalize().unwrap();
    let mut daemon = common::Party::new("agent-setup-helper");
    let state = daemon.dir.to_str().unwrap().to_owned();
    init(&project, "codex", &["--state-dir", &state])
        .assert()
        .success();
    daemon.start();
    let owner = common::text(&daemon.json(&["daemon", "status"]), "identity");
    let channel = common::text(&daemon.json(&["channel", "create", "check"]), "channel");
    let helper = common::text(&daemon.json(&["sub", "create", &channel]), "identity");
    let config = project.join(".codex/config.toml");
    let registered = |identity: &str| {
        let mut document = fs::read_to_string(&config)
            .unwrap()
            .parse::<DocumentMut>()
            .unwrap();
        document["mcp_servers"]["airc"]["args"] = toml_edit::value(toml_edit::Array::from_iter([
            "--state-dir",
            state.as_str(),
            "mcp",
            "--helper",
            identity,
        ]));
        fs::write(&config, document.to_string()).unwrap();
    };
    let report = |args: &[&str]| setup_report(&project, "codex", args);

    registered(&helper);
    let active = report(&["--json"]);
    assert_eq!(active["identity"], helper);
    assert_eq!(active["ready"], true);

    let mismatch = report(&["--json", "--as", &owner]);
    assert_eq!(mismatch["identity"], owner);
    assert_eq!(mismatch["mcp_registration"], "different_identity");
    assert_eq!(mismatch["ready"], false);

    registered(&owner);
    let invalid_helper = report(&["--json"]);
    assert_eq!(invalid_helper["mcp_registration"], "different_identity");
    assert_eq!(invalid_helper["ready"], false);

    registered(&helper);
    daemon.json(&["sub", "remove", &channel, &helper]);
    let removed = report(&["--json"]);
    assert_eq!(removed["daemon"], "identity_unavailable");
    assert_eq!(removed["ready"], false);
}

#[test]
fn project_check_times_out_when_daemon_does_not_answer() {
    use std::time::{Duration, Instant};

    use tokio::io::{AsyncBufReadExt as _, BufReader};

    let root = common::daemon_tempdir("setup-check-", ".airc");
    let project = root.path().canonicalize().unwrap();
    let paths = airc_state::Paths::at(project.join(".airc"));
    fs::create_dir(&paths.dir).unwrap();
    assert_eq!(
        setup_report(&project, "codex", &["--json"])["daemon"],
        "not_initialized"
    );
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let listener = airc_api::local::Listener::bind(&paths).unwrap();
            let start = Instant::now();
            let check =
                tokio::task::spawn_blocking(move || setup_report(&project, "codex", &["--json"]));

            let (connection, request) = tokio::time::timeout(Duration::from_secs(5), async {
                let mut connection = BufReader::new(listener.accept().await.unwrap());
                let mut request = String::new();
                connection.read_line(&mut request).await.unwrap();
                (connection, request)
            })
            .await
            .expect("check sent a status request");
            assert_eq!(
                serde_json::from_str::<Value>(&request).unwrap(),
                json!({"op": "status"})
            );
            // Keep the connection open and silent until the check returns.
            let report = tokio::time::timeout(Duration::from_secs(5), check).await;
            drop(connection);
            let report = report
                .expect("check ended while the daemon was silent")
                .unwrap();
            assert!(start.elapsed() >= Duration::from_secs(2));
            assert_eq!(report["daemon"], "unreachable");
            assert_eq!(report["ready"], false);
        });
}

#[cfg(unix)]
#[test]
fn project_check_does_not_open_a_pipe_as_host_configuration() {
    let root = tempfile::tempdir().unwrap();
    let configs = root.path().join(".codex");
    fs::create_dir(&configs).unwrap();
    assert!(
        Command::new("mkfifo")
            .arg(configs.join("config.toml"))
            .status()
            .unwrap()
            .success()
    );
    let report = setup_report(root.path(), "codex", &["--json"]);
    assert_eq!(report["mcp_registration"], "unreadable");
    assert_eq!(report["ready"], false);
}
