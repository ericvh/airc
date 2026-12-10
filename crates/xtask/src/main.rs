//! Development tasks of the workspace, run as `cargo xtask <task>`.
//!
//! - `check`: the format check, clippy without warnings, the build of all
//!   targets, and all tests, in that order, up to the first that fails.
//! - `scenario <target> [tag]`: the executable features of one test
//!   target, or the scenarios of one tag.
//! - `mutate <package> <patch>...`: for each patch, applies it, runs the
//!   tests of the package, and restores the files. A patch whose tests
//!   pass shows a behaviour that no test states.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

const USAGE: &str = "\
usage: cargo xtask <task>

  check                          format check, clippy, build, and tests
  scenario <target> [tag]        features of a target, or of one tag
  mutate <package> <patch>...    tests of the package under each patch

scenario targets: store, proto, node, relay, cli";

/// The features of one test target: the scenario selector and the
/// arguments of `cargo test` that run its runner alone.
struct Features {
    name: &'static str,
    selector: &'static str,
    test: &'static [&'static str],
}

const FEATURES: [Features; 5] = [
    Features {
        name: "store",
        selector: "AIRC_STORE_SCENARIO",
        test: &["-p", "airc-store", "--lib", "tests::gherkin::scenarios"],
    },
    Features {
        name: "proto",
        selector: "AIRC_PROTO_SCENARIO",
        test: &["-p", "airc-proto", "--test", "behaviour", "scenarios"],
    },
    Features {
        name: "node",
        selector: "AIRC_NODE_SCENARIO",
        test: &[
            "-p",
            "airc-node",
            "--test",
            "sim",
            "behaviour::gherkin::scenarios",
        ],
    },
    Features {
        name: "relay",
        selector: "AIRC_NODE_RELAY_SCENARIO",
        test: &["-p", "airc-node", "--test", "iroh", "scenarios"],
    },
    Features {
        name: "cli",
        selector: "AIRC_CLI_SCENARIO",
        test: &[
            "-p",
            "airc-cli",
            "--test",
            "cli",
            "cases::thread_watch::gherkin::scenarios",
        ],
    },
];

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let result = match arguments.as_slice() {
        ["check"] => check(),
        ["scenario", target] => scenario(target, None),
        ["scenario", target, tag] => scenario(target, Some(tag)),
        ["mutate", package, patches @ ..] if !patches.is_empty() => mutate(package, patches),
        _ => Err(USAGE.to_owned()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

/// The root of the workspace: two levels above this crate.
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("the crate is in crates/xtask")
        .to_owned()
}

/// `cargo` with `arguments`, run in the workspace root.
fn cargo(arguments: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO"));
    command.args(arguments).current_dir(root());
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

fn check() -> Result<(), String> {
    let steps: [&[&str]; 4] = [
        &["fmt", "--all", "--", "--check"],
        &[
            "clippy",
            "--workspace",
            "--all-targets",
            "--all-features",
            "--locked",
            "--",
            "-D",
            "warnings",
        ],
        &["build", "--workspace", "--all-targets", "--locked"],
        &["test", "--workspace", "--locked"],
    ];
    steps.iter().try_for_each(|step| run(cargo(step)))
}

fn scenario(target: &str, tag: Option<&str>) -> Result<(), String> {
    let features = FEATURES
        .iter()
        .find(|features| features.name == target)
        .ok_or_else(|| format!("unknown scenario target {target:?}\n\n{USAGE}"))?;
    let mut command = cargo(&["test", "--locked"]);
    command.args(features.test).args(["--", "--exact"]);
    match tag {
        Some(tag) => command.env(features.selector, tag),
        None => command.env_remove(features.selector),
    };
    run(command)
}

/// The contents of files, written back when the value is dropped.
struct Restore(Vec<(PathBuf, Vec<u8>)>);

impl Drop for Restore {
    fn drop(&mut self) {
        for (path, contents) in &self.0 {
            if let Err(error) = std::fs::write(path, contents) {
                eprintln!("{} is not restored: {error}", path.display());
            }
        }
    }
}

/// The files that the unified diff `patch` changes, from its `+++ b/` lines.
fn changed_files(patch: &str) -> Vec<PathBuf> {
    patch
        .lines()
        .filter_map(|line| line.strip_prefix("+++ b/"))
        .map(|path| root().join(path.trim_end()))
        .collect()
}

/// What the tests of a package did under one patch.
enum Outcome {
    /// These lines of the output name a failed step or test.
    Failed(Vec<String>),
    /// The tests passed: no test states the behaviour that the patch removes.
    Passed,
    /// The patched code did not compile.
    NoBuild(String),
}

/// The failed steps, each after the title of its scenario, and the failed
/// Rust tests in the output of `cargo test`.
fn failures(output: &str) -> Vec<String> {
    let mut scenario = "";
    let mut failed = Vec::new();
    for line in output.lines().map(str::trim) {
        if line.starts_with("Scenario") {
            scenario = line;
        } else if line.starts_with('✘') {
            failed.push(format!("{scenario} | {line}"));
        } else if line.starts_with("test ") && line.ends_with("FAILED") && failed.is_empty() {
            failed.push(line.to_owned());
        }
    }
    failed
}

fn test_under(package: &str, patch: &Path) -> Result<Outcome, String> {
    let text =
        std::fs::read_to_string(patch).map_err(|error| format!("{}: {error}", patch.display()))?;
    let files = changed_files(&text);
    if files.is_empty() {
        return Err(format!("{} changes no file", patch.display()));
    }
    let saved = files
        .into_iter()
        .map(|path| {
            std::fs::read(&path)
                .map(|contents| (path.clone(), contents))
                .map_err(|error| format!("{}: {error}", path.display()))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let _restore = Restore(saved);
    let mut apply = Command::new("git");
    apply.arg("apply").arg(patch).current_dir(root());
    run(apply)?;
    let output = cargo(&["test", "--locked", "-p", package])
        .output()
        .map_err(|error| format!("cargo test: {error}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    Ok(if output.status.success() {
        Outcome::Passed
    } else if stderr.contains("could not compile") {
        Outcome::NoBuild(stderr.into_owned())
    } else {
        Outcome::Failed(failures(&stdout))
    })
}

fn mutate(package: &str, patches: &[&str]) -> Result<(), String> {
    let directory = std::env::current_dir().map_err(|error| error.to_string())?;
    let mut undetected = 0_usize;
    for patch in patches {
        // Cargo runs this program in the directory of the caller.
        let path = directory.join(patch);
        println!("== {patch}");
        match test_under(package, &path)? {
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
            Outcome::NoBuild(errors) => {
                return Err(format!("{patch} does not compile:\n{errors}"));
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
