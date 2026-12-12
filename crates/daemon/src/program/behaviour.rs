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
    report: Option<Result<Accepted, String>>,
    #[cfg(unix)]
    programs: Option<Programs>,
}

#[derive(Debug, PartialEq, Eq)]
enum Accepted {
    Version(String),
    Journal,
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

impl Replacement {
    fn observe(&mut self, seen: io::Result<FileIdentity>, verdict: &str) {
        let file = seen.as_ref().ok().copied();
        let outcome = self.watch.observe(seen);
        if let Step::Validate(candidate) = outcome {
            match verdict {
                "accepts" => self.watch.accept(candidate),
                "refuses" => self.watch.reject(candidate),
                "" => {}
                _ => panic!("unknown validation verdict {verdict:?}"),
            }
        }
        self.observations.push(FileCheck {
            file,
            outcome,
            verdict_given: !verdict.is_empty(),
        });
    }
}

#[when("the daemon checks these files in order")]
fn check_files(w: &mut Replacement, #[step] step: &GherkinStep) {
    let mut inodes = BTreeMap::from([("running", RUNNING_FILE.inode)]);
    for [file, size, verdict] in rows(step, ["file", "bytes", "validation"]) {
        assert!(!file.is_empty());
        let seen = if file == "missing" {
            assert!(size.is_empty() && verdict.is_empty());
            Err(io::ErrorKind::NotFound.into())
        } else {
            let next_inode = u64::try_from(inodes.len()).unwrap() + 1;
            Ok(FileIdentity {
                inode: *inodes.entry(file.as_str()).or_insert(next_inode),
                size: size.parse().unwrap(),
                ..RUNNING_FILE
            })
        };
        w.observe(seen, verdict);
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

#[when(regex = r"^the replacement prints this output for (--version|daemon check)$")]
fn output(w: &mut Replacement, command: String, #[step] step: &GherkinStep) {
    let stdout = step.docstring.as_deref().expect("include the output");
    w.report = Some(if command == "--version" {
        judge_version(stdout, &w.running_version).map(Accepted::Version)
    } else {
        judge_check(stdout).map(|()| Accepted::Journal)
    });
}

#[then(regex = r#"^the check (accepts|refuses) (the journal|"[^"]+")$"#)]
fn checked(w: &mut Replacement, outcome: String, value: String) {
    let actual = w.report.take().unwrap();
    if value == "the journal" {
        assert_eq!(outcome, "accepts");
        assert_eq!(actual, Ok(Accepted::Journal));
    } else {
        let expected = value.trim_matches('"');
        if outcome == "accepts" {
            assert_eq!(actual, Ok(Accepted::Version(expected.into())));
        } else {
            let reason = actual.unwrap_err();
            assert!(
                reason.contains(expected),
                "expected {expected:?} in {reason:?}"
            );
        }
    }
}

#[tokio::test]
async fn scenarios() {
    cucumber::Features::<Replacement>::new("AIRC_DAEMON_SCENARIO", FEATURES)
        .run()
        .await;
}

const FEATURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/features/program");
cucumber::step_usage_test!(Replacement, FEATURES);
