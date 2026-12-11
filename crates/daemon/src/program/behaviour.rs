//! Program replacement scenarios at file observation and subprocess boundaries.

use std::collections::BTreeMap;
use std::io;

use cucumber::{World, arguments::rows, gherkin::Step as GherkinStep, given, then, when};

use super::{FileIdentity, Step, Watch, judge_check, judge_version};

#[cfg(unix)]
mod process;
#[cfg(unix)]
use process::Programs;

const RUNNING_FILE: FileIdentity = FileIdentity {
    device: 1,
    inode: 1,
    size: 100,
    modified: None,
};

#[derive(Debug, Default, World)]
struct Replacement {
    watch: Watch,
    observations: Vec<FileCheck>,
    running_version: String,
    version: Option<Result<String, String>>,
    journal: Option<Result<(), String>>,
    #[cfg(unix)]
    programs: Option<Programs>,
}

#[derive(Debug)]
struct FileCheck {
    file: Option<FileIdentity>,
    outcome: Step,
    verdict_given: bool,
}

#[given(regex = r"^the daemon starts with its executable (present|missing)$")]
fn start(w: &mut Replacement, presence: String) {
    w.watch = Watch::new((presence == "present").then_some(RUNNING_FILE));
}

fn identities<'a>(
    inputs: impl Iterator<Item = &'a [String; 3]>,
) -> impl Iterator<Item = (Option<FileIdentity>, &'a str)> {
    let mut inodes = BTreeMap::from([("running", RUNNING_FILE.inode)]);
    inputs.map(move |[file, size, verdict]| {
        if file == "missing" {
            assert!(size.is_empty() && verdict.is_empty());
            return (None, verdict.as_str());
        }
        let next_inode = u64::try_from(inodes.len()).unwrap() + 1;
        let inode = *inodes.entry(file.as_str()).or_insert(next_inode);
        let identity = FileIdentity {
            inode,
            size: size.parse().unwrap(),
            ..RUNNING_FILE
        };
        (Some(identity), verdict.as_str())
    })
}

#[when("the daemon checks these files in order")]
fn check_files(w: &mut Replacement, #[step] step: &GherkinStep) {
    for (identity, verdict) in identities(rows(step, ["file", "bytes", "validation"])) {
        let outcome = w
            .watch
            .observe(identity.ok_or_else(|| io::ErrorKind::NotFound.into()));
        if let Step::Validate(candidate) = outcome {
            match verdict {
                "accepts" => w.watch.accept(candidate),
                "refuses" => w.watch.reject(candidate),
                "" => {}
                _ => panic!("unknown validation verdict {verdict:?}"),
            }
        }
        w.observations.push(FileCheck {
            file: identity,
            outcome,
            verdict_given: !verdict.is_empty(),
        });
    }
}

#[then("the program checks report these outcomes in order")]
fn file_outcomes(w: &mut Replacement, #[step] step: &GherkinStep) {
    let expected: Vec<_> = rows(step, ["outcome"]).collect();
    assert_eq!(w.observations.len(), expected.len());
    for (index, (check, [outcome])) in w.observations.iter().zip(expected).enumerate() {
        let expected = match outcome.as_str() {
            "candidate" => Step::Candidate,
            "missing" => Step::Missing,
            "reverted" => Step::Reverted,
            "unchanged" => Step::Unchanged,
            "validate" => Step::Validate(check.file.expect("validation needs a file")),
            _ => panic!("unknown file check outcome {outcome:?}"),
        };
        assert_eq!(
            check.verdict_given,
            matches!(expected, Step::Validate(_)),
            "file check {} supplies a verdict exactly when validation runs",
            index + 1,
        );
        assert_eq!(check.outcome, expected, "file check {}", index + 1);
    }
}

#[given(regex = r#"^the running version is "([^"]+)"$"#)]
fn running_version(w: &mut Replacement, version: String) {
    w.running_version = version;
}

#[when(regex = r#"^the replacement prints "([^"]*)" for --version$"#)]
fn version_output(w: &mut Replacement, stdout: String) {
    w.version = Some(judge_version(&stdout, &w.running_version));
}

#[then(regex = r#"^the version check (accepts|refuses) "([^"]+)"$"#)]
fn version_result(w: &mut Replacement, outcome: String, expected: String) {
    let result = w.version.take().unwrap();
    if outcome == "accepts" {
        assert_eq!(result, Ok(expected));
    } else {
        refused(result, &expected);
    }
}

#[when("the replacement prints this result for daemon check")]
fn journal_output(w: &mut Replacement, #[step] step: &GherkinStep) {
    let report = step.docstring.as_deref().expect("include the output");
    w.journal = Some(judge_check(report));
}

#[then("the journal check accepts the journal")]
fn journal_accepted(w: &mut Replacement) {
    assert_eq!(w.journal.take().unwrap(), Ok(()));
}

#[then(regex = r#"^the journal check refuses "([^"]+)"$"#)]
fn journal_refused(w: &mut Replacement, reason: String) {
    refused(w.journal.take().unwrap(), &reason);
}

fn refused(result: Result<impl std::fmt::Debug, String>, reason: &str) {
    let actual = result.unwrap_err();
    assert!(actual.contains(reason), "expected {reason:?} in {actual:?}");
}

#[tokio::test]
async fn scenarios() {
    cucumber::Features::<Replacement>::new("AIRC_DAEMON_SCENARIO", FEATURES)
        .run()
        .await;
}

const FEATURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/features/program");
cucumber::step_usage_test!(Replacement, FEATURES);
