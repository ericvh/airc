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

fn init(project: &Path, host: &str, args: &[&str]) -> Output {
    let mut command = Command::new(assert_cmd::cargo::cargo_bin("airc"));
    command
        .current_dir(project)
        .args([host, "init", "--state-dir"])
        .arg(project.join("unused-state"))
        .args(args);
    command_output(command, None).unwrap()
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
        let mut text = format!("Installed airc-cooperate at {}\n", path.display());
        let mut result = json!({ "host": host, "path": path, "installed": false });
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
        assert_eq!(fs::read_to_string(&path).unwrap(), SKILL);
        assert!(!subdirectory.join(target).exists());
        assert!(!subdirectory.join("unused-state").exists());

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
            assert_eq!(
                args.get(2).unwrap().as_str(),
                subdirectory.join("unused-state").to_str()
            );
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
            "config_path": root.join(".codex/config.toml"), "config_changed": true
        } })
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), SKILL);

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
fn adds_only_the_request_preapproval_to_an_existing_codex_config() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path().canonicalize().unwrap();
    fs::create_dir(root.join(".codex")).unwrap();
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

    // No state directory is named, so the default one is resolved. It is
    // looked up under a home of the test's own: resolving it moves a state
    // directory found at the location of earlier versions.
    let home = tempfile::tempdir().unwrap();
    let run = || {
        let mut command = Command::new(assert_cmd::cargo::cargo_bin("airc"));
        command
            .current_dir(&root)
            .env("HOME", home.path())
            .args(["codex", "init", "--json"]);
        for name in [
            "AIRC_STATE_DIR",
            "XDG_STATE_HOME",
            "XDG_DATA_HOME",
            "XDG_CONFIG_HOME",
        ] {
            command.env_remove(name);
        }
        command_output(command, None).unwrap()
    };
    let outcome = run();
    assert!(outcome.status.success());
    assert!(outcome.stderr.is_empty());
    let configured = fs::read_to_string(&config).unwrap();
    let doc = configured.parse::<DocumentMut>().unwrap();
    assert_eq!(doc["model"].as_str(), Some("example"));
    assert_eq!(
        doc["mcp_servers"]["other"]["command"].as_str(),
        Some("other-tool")
    );
    let server = &doc["mcp_servers"]["airc"];
    assert_eq!(server["command"].as_str(), Some("airc"));
    assert_eq!(server["args"].as_array().unwrap().len(), 1);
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
    // Setup creates no state directory.
    assert_eq!(fs::read_dir(home.path()).unwrap().count(), 0);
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
