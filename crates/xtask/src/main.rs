//! Development tasks of the workspace, run as `cargo xtask <task>`.
//!
//! - `check`: the format check, clippy without warnings, the build of all
//!   targets, and all tests, in that order, up to the first that fails.
//! - `scenario <target> [tag]`: the executable features of one test
//!   target, or the scenarios of one tag.
//! - `step-usage [target]`: step definitions and authored usages.
//! - `mutate <package> <patch>...`: for each patch, applies it, runs the
//!   tests of the package, and restores the files. A patch whose tests
//!   pass shows a behaviour that no test states.

mod selection;

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

const USAGE: &str = "\
usage: cargo xtask <task>

  check                          format check, clippy, build, and tests
  scenario <target> [tag]        features of a target, or of one tag
  step-usage [target]            definitions and authored uses of steps in TSV
  mutate <package> <patch>...    tests of the package under each patch
  mutate-changed <package> <base>  patches affected by changes since a Git revision";

const STEP_USAGE_ENV: &str = "AIRC_STEP_USAGE";

/// The features of one test target: the scenario selector and the
/// arguments of `cargo test` that run its runner alone.
struct Features {
    name: &'static str,
    selector: &'static str,
    package: &'static str,
    test: &'static [&'static str],
}

const fn daemon(name: &'static str, test: &'static [&'static str]) -> Features {
    Features {
        name,
        selector: "AIRC_DAEMON_SCENARIO",
        package: "airc-daemon",
        test,
    }
}

const FEATURES: &[Features] = &[
    Features {
        name: "store",
        selector: "AIRC_STORE_SCENARIO",
        package: "airc-store",
        test: &["--lib", "tests::gherkin::scenarios"],
    },
    Features {
        name: "proto",
        selector: "AIRC_PROTO_SCENARIO",
        package: "airc-proto",
        test: &["--test", "behaviour", "scenarios"],
    },
    Features {
        name: "node",
        selector: "AIRC_NODE_SCENARIO",
        package: "airc-node",
        test: &["--test", "sim", "behaviour::gherkin::scenarios"],
    },
    Features {
        name: "net",
        selector: "AIRC_NET_SCENARIO",
        package: "airc-net",
        test: &[
            "--features",
            "test-utils",
            "--test",
            "behaviour",
            "scenarios",
        ],
    },
    Features {
        name: "relay",
        selector: "AIRC_NODE_RELAY_SCENARIO",
        package: "airc-node",
        test: &["--test", "iroh", "scenarios"],
    },
    Features {
        name: "cli",
        selector: "AIRC_CLI_SCENARIO",
        package: "airc-cli",
        test: &["--test", "cli", "cases::behaviour::gherkin::scenarios"],
    },
    Features {
        name: "mcp",
        selector: "AIRC_MCP_SCENARIO",
        package: "airc-cli",
        test: &["--test", "mcp", "behaviour::scenarios"],
    },
    Features {
        name: "state-backups",
        selector: "AIRC_STATE_SCENARIO",
        package: "airc-state",
        test: &["--test", "behaviour", "backups::scenarios"],
    },
    Features {
        name: "state-file-creation",
        selector: "AIRC_STATE_SCENARIO",
        package: "airc-state",
        test: &["--test", "behaviour", "creation::scenarios"],
    },
    Features {
        name: "state-relocation",
        selector: "AIRC_STATE_SCENARIO",
        package: "airc-state",
        test: &["--lib", "paths::behaviour::scenarios"],
    },
    Features {
        name: "state-settings",
        selector: "AIRC_STATE_SCENARIO",
        package: "airc-state",
        test: &["--test", "behaviour", "settings::scenarios"],
    },
    Features {
        name: "keys",
        selector: "AIRC_KEYS_SCENARIO",
        package: "airc-keys",
        test: &["--lib", "tests::behaviour::scenarios"],
    },
    Features {
        name: "crypto",
        selector: "AIRC_CRYPTO_SCENARIO",
        package: "airc-crypto",
        test: &["--test", "behaviour", "scenarios"],
    },
    Features {
        name: "api",
        selector: "AIRC_API_SCENARIO",
        package: "airc-api",
        test: &["--test", "behaviour", "scenarios"],
    },
    Features {
        name: "mailbox",
        selector: "AIRC_MAILBOX_SCENARIO",
        package: "airc-mailbox",
        test: &["--lib", "storage::behaviour::scenarios"],
    },
    Features {
        name: "runtime-journal",
        selector: "AIRC_RUNTIME_SCENARIO",
        package: "airc-runtime",
        test: &["--test", "behaviour", "journal::scenarios"],
    },
    Features {
        name: "runtime-outbox",
        selector: "AIRC_RUNTIME_SCENARIO",
        package: "airc-runtime",
        test: &["--test", "behaviour", "outbox::scenarios"],
    },
    daemon("daemon-migration", &["--test", "migration", "scenarios"]),
    daemon(
        "daemon-signing",
        &["--lib", "state::signing::behaviour::scenarios"],
    ),
    daemon(
        "daemon-program",
        &["--lib", "program::behaviour::scenarios"],
    ),
    daemon(
        "daemon-saved-state",
        &["--lib", "state::saved::behaviour::scenarios"],
    ),
    daemon(
        "daemon-introduction",
        &["--test", "introduction", "scenarios"],
    ),
    daemon(
        "daemon-route-hints",
        &["--test", "route_hints", "scenarios"],
    ),
    daemon("daemon-backup", &["--test", "backup", "scenarios"]),
    daemon(
        "daemon-helper-keys",
        &["--lib", "state::subs::behaviour::scenarios"],
    ),
    daemon(
        "daemon-profile-clock",
        &["--lib", "server::profile::behaviour::scenarios"],
    ),
    daemon(
        "daemon-profile",
        &["--test", "local_requests", "profile::scenarios"],
    ),
    daemon(
        "daemon-helper-authority",
        &["--test", "local_requests", "authority::scenarios"],
    ),
    daemon(
        "daemon-lifecycle",
        &["--test", "local_requests", "lifecycle::scenarios"],
    ),
    daemon(
        "daemon-wait",
        &["--test", "local_requests", "wait::scenarios"],
    ),
    daemon(
        "daemon-contact-settings",
        &["--lib", "owner_contacts::behaviour::scenarios"],
    ),
    daemon(
        "daemon-contact-history",
        &["--test", "owner_contacts", "behaviour::scenarios"],
    ),
    daemon(
        "daemon-adoption",
        &["--test", "owner_contacts", "adoption::scenarios"],
    ),
];

fn usage() -> String {
    let targets: Vec<_> = FEATURES.iter().map(|features| features.name).collect();
    format!("{USAGE}\n\nscenario targets: {}", targets.join(", "))
}

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let result = match arguments.as_slice() {
        ["check"] => in_workspace(|root, _| check(root)),
        ["scenario", target] => in_workspace(|root, _| scenario(root, target, None)),
        ["scenario", target, tag] => in_workspace(|root, _| scenario(root, target, Some(tag))),
        ["step-usage"] => in_workspace(|root, _| {
            for target in FEATURES
                .iter()
                .map(|features| features.name)
                .chain(["testing"])
            {
                step_usage(root, target)?;
            }
            Ok(())
        }),
        ["step-usage", target] => in_workspace(|root, _| step_usage(root, target)),
        ["mutate-changed", package, base] => {
            in_workspace(|root, _| selection::run_changed(root, package, base))
        }
        ["mutate", package, patches @ ..] if !patches.is_empty() => {
            in_workspace(|root, directory| mutate(root, directory, package, patches))
        }
        _ => Err(usage()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

fn in_workspace(task: impl FnOnce(&Path, &Path) -> Result<(), String>) -> Result<(), String> {
    let directory = std::env::current_dir().map_err(|error| error.to_string())?;
    let root = workspace_root(&directory)?;
    task(&root, &directory)
}

/// Uses Cargo's workspace discovery from the invocation directory. A
/// compiled xtask can be shared by checkouts through a common build cache.
fn workspace_root(directory: &Path) -> Result<PathBuf, String> {
    let output = Command::new(env!("CARGO"))
        .args(["locate-project", "--workspace", "--message-format", "plain"])
        .current_dir(directory)
        .output()
        .map_err(|error| format!("cargo locate-project: {error}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr)
            .trim_end()
            .to_owned());
    }
    let manifest = String::from_utf8(output.stdout)
        .map_err(|error| format!("reading the workspace manifest path: {error}"))?;
    let root = Path::new(manifest.trim_end_matches(['\r', '\n']))
        .parent()
        .ok_or_else(|| "Cargo did not report a workspace manifest.".to_owned())?;
    let airc = std::fs::read_to_string(root.join("crates/cli/Cargo.toml"))
        .is_ok_and(|cli| cli.contains("\"airc-cli\""));
    if !airc {
        return Err(format!("{} is not an AiRC workspace.", root.display()));
    }
    Ok(root.to_owned())
}

/// `cargo` with `arguments`, run in the workspace root without inherited selectors.
fn cargo(root: &Path, arguments: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO"));
    command
        .args(arguments)
        .current_dir(root)
        .env_remove(STEP_USAGE_ENV);
    for features in FEATURES {
        command.env_remove(features.selector);
    }
    command
}

/// Runs `command` with its output on the terminal.
fn run(mut command: Command) -> Result<(), String> {
    let shown = format!("{command:?}");
    let status = command
        .status()
        .map_err(|error| format!("{shown}: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{shown}: {status}"))
    }
}

fn check(root: &Path) -> Result<(), String> {
    let steps: [&[&str]; 4] = [
        &["fmt", "--all", "--", "--check"],
        &["lint"],
        &["build-all"],
        &["test-all"],
    ];
    steps.iter().try_for_each(|step| run(cargo(root, step)))
}

fn features_for(target: &str) -> Result<&'static Features, String> {
    FEATURES
        .iter()
        .find(|features| features.name == target)
        .ok_or_else(|| format!("unknown scenario target {target:?}\n\n{}", usage()))
}

fn scenario_command(root: &Path, features: &Features) -> Command {
    let mut command = cargo(root, &["test", "--locked"]);
    command
        .args(["-p", features.package])
        .args(features.test)
        .args(["--", "--exact", "--color", "never"])
        .stderr(Stdio::inherit());
    command
}

fn scenario(root: &Path, target: &str, tag: Option<&str>) -> Result<(), String> {
    let features = features_for(target)?;
    let mut command = scenario_command(root, features);
    if let Some(tag) = tag {
        command.env(features.selector, tag);
    }
    let output = command
        .output()
        .map_err(|error| format!("cargo test: {error}"))?;
    std::io::stdout()
        .write_all(&output.stdout)
        .map_err(|error| format!("showing scenario output: {error}"))?;
    if !output.status.success() {
        Err(format!("cargo test for {target}: {}", output.status))
    } else if !one_scenario_runner_passed(&output.stdout) {
        Err(format!("expected one scenario runner to pass for {target}"))
    } else {
        Ok(())
    }
}

fn step_usage(root: &Path, target: &str) -> Result<(), String> {
    let mut command = cargo(root, &["test", "--locked"]);
    if target == "testing" {
        command.args(["-p", "airc-testing", "--test", "runner", "step_usage"]);
    } else {
        let features = features_for(target)?;
        let (scenario, args) = features.test.split_last().unwrap();
        let prefix = scenario.rfind("::").map_or("", |end| &scenario[..end + 2]);
        command
            .args(["-p", features.package])
            .args(args)
            .arg(format!("{prefix}step_usage"));
    }
    command
        .args(["--", "--exact", "--ignored", "--color", "never"])
        .stderr(Stdio::inherit());
    let output = command
        .arg("--show-output")
        .env(STEP_USAGE_ENV, target)
        .output()
        .map_err(|error| format!("cargo test: {error}"))?;
    if !output.status.success() || !one_scenario_runner_passed(&output.stdout) {
        return Err(format!(
            "step usage for {target}: {}\n{}",
            output.status,
            String::from_utf8_lossy(&output.stdout)
        ));
    }

    let rows = output
        .stdout
        .split_inclusive(|&byte| byte == b'\n')
        .filter(|row| row.starts_with(b"AIRC_STEP\t"));
    let mut stdout = std::io::stdout().lock();
    let mut count = 0;
    for row in rows {
        stdout.write_all(row).map_err(|error| error.to_string())?;
        count += 1;
    }
    if count == 0 {
        return Err(format!("{target} reported no step usage"));
    }
    Ok(())
}

fn one_scenario_runner_passed(stdout: &[u8]) -> bool {
    stdout
        .split(|&byte| byte == b'\n')
        .any(|line| line.starts_with(b"test result: ok. 1 passed;"))
}

/// Applies the same patch bytes in both directions, regardless of later edits to
/// the patch file. Git restores the affected hunks and file modes.
fn apply(workspace: &Path, patch: &[u8], reverse: bool) -> Result<(), String> {
    let mut git = Command::new("git");
    git.arg("apply").arg("--whitespace=nowarn");
    if reverse {
        git.arg("--reverse");
    }
    let mut child = git
        .arg("-")
        .current_dir(workspace)
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|error| format!("git apply: {error}"))?;
    let mut input = child.stdin.take().expect("stdin is piped");
    let write = input.write_all(patch);
    if write.is_err() {
        // Do not let Git treat a partially written patch as complete.
        let _ = child.kill();
    }
    drop(input);
    let status = child
        .wait()
        .map_err(|error| format!("git apply: {error}"))?;
    write.map_err(|error| format!("writing patch to git apply: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("git apply: {status}"))
    }
}

fn with_patch<T>(
    workspace: &Path,
    patch: &Path,
    test: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    let contents = std::fs::read(patch).map_err(|error| format!("{}: {error}", patch.display()))?;
    apply(workspace, &contents, false)?;
    let result = test();
    match apply(workspace, &contents, true) {
        Ok(()) => result,
        Err(error) => {
            let restore = format!("could not reverse {}: {error}", patch.display());
            Err(match result {
                Err(test_error) => format!("{restore}\n{test_error}"),
                Ok(_) => restore,
            })
        }
    }
}

/// What the tests of a package did under one patch.
enum Outcome {
    /// These lines of the output name a failed step or test.
    Failed(Vec<String>),
    /// The tests passed: no test states the behaviour that the patch removes.
    Passed,
}

/// The failed steps, each after the title of its scenario, and the failed
/// Rust tests in a failing libtest run. Build and invocation errors produce
/// no failure summary.
fn failures(output: &str) -> Option<Vec<String>> {
    let mut scenario = "";
    let mut failed = Vec::new();
    let mut failure_summary = false;
    for line in output.lines().map(str::trim) {
        if line.starts_with("test result: FAILED.") {
            failure_summary = true;
        } else if line.starts_with("Scenario") {
            scenario = line;
        } else if line.starts_with('✘') {
            failed.push(format!("{scenario} | {line}"));
        } else if line.starts_with("test ") && line.ends_with(" ... FAILED") {
            failed.push(line.to_owned());
        }
    }
    failure_summary.then_some(failed)
}

fn test_package(root: &Path, package: &str) -> Result<Outcome, String> {
    let output = cargo(root, &["test", "--locked", "-p", package])
        .env("CARGO_TERM_COLOR", "never")
        .output()
        .map_err(|error| format!("cargo test: {error}"))?;
    if output.status.success() {
        return Ok(Outcome::Passed);
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    if output.status.code() == Some(101)
        && let Some(lines) = failures(&stdout)
    {
        return Ok(Outcome::Failed(lines));
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    Err(format!(
        "cargo test exited with {} without a test failure:\n{stderr}{stdout}",
        output.status
    ))
}

fn mutate(root: &Path, directory: &Path, package: &str, patches: &[&str]) -> Result<(), String> {
    let mut undetected = 0_usize;
    for patch in patches {
        // Cargo runs this program in the directory of the caller.
        let path = directory.join(patch);
        println!("== {patch}");
        match with_patch(root, &path, || test_package(root, package))
            .map_err(|error| format!("{patch}: {error}"))?
        {
            Outcome::Failed(lines) if lines.is_empty() => {
                println!("   the tests failed; the output names no step or test");
            }
            Outcome::Failed(lines) => {
                for line in lines {
                    println!("   {line}");
                }
            }
            Outcome::Passed => {
                undetected += 1;
                println!("   NO TEST FAILED");
            }
        }
    }
    if undetected == 0 {
        Ok(())
    } else {
        Err(format!(
            "{undetected} of {} patches failed no test",
            patches.len()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cargo_commands_clear_every_scenario_selector() {
        let command = cargo(Path::new("."), &["test"]);
        assert_eq!(
            command.get_envs().find(|(name, _)| *name == STEP_USAGE_ENV),
            Some((STEP_USAGE_ENV.as_ref(), None)),
        );
        for features in FEATURES {
            assert_eq!(
                command
                    .get_envs()
                    .find(|(name, _)| *name == features.selector),
                Some((features.selector.as_ref(), None))
            );
        }
    }

    #[test]
    fn resolves_the_workspace_from_a_crate_subdirectory() {
        let directory = std::env::current_dir().unwrap();
        let workspace = workspace_root(&directory).unwrap();
        let crate_dir = workspace.join("crates/xtask/src");
        assert_eq!(workspace_root(&crate_dir).unwrap(), workspace);
        assert!(directory.starts_with(&workspace));
    }

    #[test]
    fn zero_tests_do_not_count_as_a_scenario_run() {
        assert!(!one_scenario_runner_passed(
            b"running 0 tests\ntest result: ok. 0 passed; 0 failed; 5 filtered out\n"
        ));
        assert!(one_scenario_runner_passed(
            b"running 1 test\ntest scenarios ... ok\ntest result: ok. 1 passed; 0 failed\n"
        ));
    }

    #[test]
    fn identifies_assertion_failures_from_libtest() {
        let output = "\
test unit_test ... FAILED
test scenarios ... FAILED
  Scenario: checkpoint compaction
   ✘ Then the removed entries are gone
test result: FAILED. 0 passed; 2 failed; 0 ignored; 0 measured; 0 filtered out";
        assert_eq!(
            failures(output).unwrap(),
            [
                "test unit_test ... FAILED",
                "test scenarios ... FAILED",
                "Scenario: checkpoint compaction | ✘ Then the removed entries are gone",
            ]
        );
    }

    #[test]
    fn requires_a_completed_libtest_failure() {
        let partial_output = "running 2 tests\ntest incomplete ... FAILED\n";
        assert!(failures(partial_output).is_none());
        assert!(failures("test result: ok. 2 passed; 0 failed").is_none());
    }

    #[test]
    fn reverses_original_patch_after_test_error() {
        use std::fs;
        use std::io::ErrorKind;

        struct Scratch(PathBuf);

        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }

        let base = std::env::temp_dir();
        let pid = std::process::id();
        let dir = (0..)
            .find_map(|suffix| {
                let path = base.join(format!("xtask-test-{pid}-{suffix}"));
                match fs::create_dir(&path) {
                    Ok(()) => Some(Scratch(path)),
                    Err(error) if error.kind() == ErrorKind::AlreadyExists => None,
                    Err(error) => panic!("{}: {error}", path.display()),
                }
            })
            .unwrap();
        let file = dir.0.join("example");
        let patch = dir.0.join("example.patch");
        let original = b"original\nunchanged\n";
        fs::write(&file, original).unwrap();
        fs::write(
            &patch,
            b"diff --git a/example b/example\n--- a/example\n+++ b/example\n@@ -1,2 +1,2 @@\n-original\n+mutated  \n unchanged\n",
        )
        .unwrap();

        let result: Result<(), String> = with_patch(&dir.0, &patch, || {
            assert_eq!(fs::read(&file).unwrap(), b"mutated  \nunchanged\n");
            fs::remove_file(&patch).unwrap();
            Err("cargo could not run".into())
        });

        assert_eq!(result.unwrap_err(), "cargo could not run");
        assert_eq!(fs::read(&file).unwrap(), original);
    }
}
