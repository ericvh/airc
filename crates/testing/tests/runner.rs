//! Runs the crate's own features through each entry point, and checks in a
//! child process that each failure the runner contract names fails the test.

// Binds `cucumber` to this crate, as a consumer's renamed dependency does, so
// the `::cucumber::` paths the macros generate resolve through the re-export.
extern crate airc_testing as cucumber;

use cucumber::{Features, World, given, then, when};
use std::{cell::Cell, env, path::PathBuf, process::Command};

/// The selector of the child runs, which set it.
const SELECTOR: &str = "AIRC_TESTING_SCENARIO";
/// The selector of the runs in this process, distinct from [`SELECTOR`] so
/// that a value left in the developer's shell does not narrow them.
const IN_PROCESS_SELECTOR: &str = "AIRC_TESTING_IN_PROCESS_SCENARIO";
/// Names the feature directory the child test runs.
const CHILD_FEATURES: &str = "AIRC_TESTING_CHILD_FEATURES";

thread_local! {
    /// Scenarios whose `after` work ran on this thread, and how many passed.
    static FINISHED: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
}

#[derive(Debug, Default, World)]
struct Count(i64);

#[given(expr = "the count is {int}")]
fn start(count: &mut Count, value: i64) {
    count.0 = value;
}

#[when(expr = "{int} is added")]
fn add(count: &mut Count, amount: i64) {
    count.0 += amount;
}

#[then(expr = "the count is {int}")]
fn total(count: &mut Count, expected: i64) {
    assert_eq!(count.0, expected);
}

#[then("the step fails on its first attempt")]
fn fails_once(_count: &mut Count) {
    thread_local! {
        static ATTEMPTED: Cell<bool> = const { Cell::new(false) };
    }
    assert!(ATTEMPTED.replace(true), "the first attempt failed");
}

/// The features in `tests/features/<directory>`, counting finished scenarios
/// and printing whether each passed.
fn features_in(selector: &'static str, directory: &str) -> Features<Count> {
    let path: PathBuf = [env!("CARGO_MANIFEST_DIR"), "tests/features", directory]
        .iter()
        .collect();
    Features::new(selector, path).after(|_, passed| {
        println!("after: passed={passed}");
        FINISHED.with(|finished| {
            let (all, passes) = finished.get();
            finished.set((all + 1, passes + usize::from(passed)));
        });
        Box::pin(async {})
    })
}

#[test]
fn blocking_entry_point_runs_every_scenario() {
    FINISHED.set((0, 0));
    features_in(IN_PROCESS_SELECTOR, "runner").run_blocking();
    assert_eq!(FINISHED.get(), (4, 4));
}

#[tokio::test]
async fn tokio_entry_point_runs_every_scenario() {
    FINISHED.set((0, 0));
    features_in(IN_PROCESS_SELECTOR, "runner").run().await;
    assert_eq!(FINISHED.get(), (4, 4));
}

/// Runs the directory named by [`CHILD_FEATURES`]; started by [`child`].
/// Without that variable, as under `--include-ignored`, it does nothing.
#[test]
#[ignore = "started in a child process by the other tests"]
fn child_run() {
    if let Ok(directory) = env::var(CHILD_FEATURES) {
        features_in(SELECTOR, &directory).run_blocking();
    }
}

cucumber::step_usage_test!(
    Count,
    concat!(env!("CARGO_MANIFEST_DIR"), "/tests/features")
);

/// The result of one child run.
struct Child {
    passed: bool,
    /// Standard output and standard error.
    output: String,
}

impl Child {
    /// Runs [`child_run`] on `directory` with `tag` selected.
    fn run(directory: &str, tag: Option<&str>) -> Self {
        let mut command = Command::new(env::current_exe().unwrap());
        command
            .args(["--exact", "child_run", "--ignored", "--nocapture"])
            .env(CHILD_FEATURES, directory)
            .env_remove(SELECTOR);
        if let Some(tag) = tag {
            command.env(SELECTOR, tag);
        }
        let result = command.output().unwrap();
        let output = String::from_utf8_lossy(&result.stdout).into_owned()
            + &String::from_utf8_lossy(&result.stderr);
        if !result.status.success() {
            assert_eq!(result.status.code(), Some(101), "{output}");
        }
        Self {
            passed: result.status.success(),
            output,
        }
    }

    /// Checks that the run passed and printed each of `lines`.
    #[track_caller]
    fn passes_with(&self, lines: &[&str]) {
        assert!(self.passed, "the run failed:\n{}", self.output);
        self.printed(lines);
    }

    /// Checks that the run failed and printed each of `lines`.
    #[track_caller]
    fn fails_with(&self, lines: &[&str]) {
        assert!(!self.passed, "the run passed:\n{}", self.output);
        self.printed(lines);
    }

    #[track_caller]
    fn printed(&self, lines: &[&str]) {
        for line in lines {
            assert!(
                self.output.contains(line),
                "expected {line:?} in:\n{}",
                self.output
            );
        }
    }
}

#[test]
fn a_scenario_tag_selects_its_outline() {
    Child::run("runner", Some("addition")).passes_with(&["2 scenarios (2 passed)"]);
}

#[test]
fn a_rule_tag_selects_its_scenarios() {
    Child::run("runner", Some("subtraction")).passes_with(&["1 scenario (1 passed)"]);
}

#[test]
fn a_feature_tag_selects_its_scenarios() {
    Child::run("runner", Some("negation")).passes_with(&["1 scenario (1 passed)"]);
}

#[test]
fn a_tag_no_scenario_carries_fails() {
    Child::run("runner", Some("absent"))
        .fails_with(&["no scenario matches AIRC_TESTING_SCENARIO=absent"]);
}

#[test]
fn a_malformed_tag_fails() {
    for tag in ["", "@addition", "addition subtraction"] {
        Child::run("runner", Some(tag)).fails_with(&["name one tag, without @ or spaces"]);
    }
}

#[test]
fn an_undefined_step_fails() {
    Child::run("undefined", None).fails_with(&[
        "Step doesn't match any function",
        "1 failed or undefined steps, 0 skipped steps, 0 parse errors, 0 hook errors",
        "after: passed=false",
    ]);
}

#[test]
fn a_failing_step_fails() {
    Child::run("failing", None).fails_with(&[
        "3 steps (2 passed, 1 failed)",
        "1 failed or undefined steps, 0 skipped steps, 0 parse errors, 0 hook errors",
        "after: passed=false",
    ]);
}

#[test]
fn a_retry_tag_cannot_hide_a_failing_step() {
    Child::run("retrying", None).fails_with(&[
        "the first attempt failed",
        "1 failed or undefined steps, 0 skipped steps, 0 parse errors, 0 hook errors",
    ]);
}

#[test]
fn a_directory_without_features_fails() {
    Child::run("absent", None)
        .fails_with(&["0 failed or undefined steps, 0 skipped steps, 1 parse errors"]);
}

#[test]
fn platform_tags_leave_out_scenarios_for_other_hosts() {
    // The Unix or Windows scenario, and the Linux or macOS examples row.
    let expected = if cfg!(any(target_os = "linux", target_os = "macos")) {
        "2 scenarios (2 passed)"
    } else {
        "1 scenario (1 passed)"
    };
    Child::run("platform", None).passes_with(&[expected]);
}
