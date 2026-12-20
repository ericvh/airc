//! Discover step usage with the same parser and matcher as the runner.

use cucumber::codegen::{StepConstructor, WorldInventory, inventory};
use cucumber::feature::Ext as _;
use cucumber::gherkin::{Feature, GherkinEnv, Step, StepType};
use cucumber::step::Location;
use std::collections::BTreeSet;
use std::fmt::Debug;
use std::fs;
use std::path::{Path, PathBuf};

const ENV: &str = "AIRC_STEP_USAGE";
const PREFIX: &str = "AIRC_STEP";

fn register<W, T>(rows: &mut BTreeSet<String>, runner: &str, phase: &str)
where
    T: StepConstructor<W> + inventory::Collect,
{
    for definition in inventory::iter::<T> {
        let (location, regex, _) = definition.inner();
        rows.insert(format!(
            "{PREFIX}\t{runner}\tdefinition\t{phase}\t{}\t{}\t{}\t{:?}",
            location.path,
            location.line,
            location.column,
            regex().as_str(),
        ));
    }
}

fn feature_files(path: &Path, excluded: Option<&Path>, out: &mut Vec<PathBuf>) {
    if excluded == Some(path) {
        return;
    }
    if path.is_file() {
        if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("feature"))
        {
            out.push(path.to_owned());
        }
        return;
    }

    for entry in fs::read_dir(path).unwrap_or_else(|error| panic!("{}: {error}", path.display())) {
        let entry = entry.unwrap();
        if !entry.file_type().unwrap().is_symlink() {
            feature_files(&entry.path(), excluded, out);
        }
    }
}

fn feature_steps(feature: &Feature) -> impl Iterator<Item = (&Step, bool)> {
    std::iter::once((None, &feature.scenarios))
        .chain(
            feature
                .rules
                .iter()
                .map(|rule| (Some(rule), &rule.scenarios)),
        )
        .flat_map(move |(rule, scenarios)| {
            scenarios.iter().flat_map(move |scenario| {
                let on_host = crate::features::runs_here(feature, rule, scenario);
                feature
                    .background
                    .iter()
                    .flat_map(|background| &background.steps)
                    .chain(
                        rule.and_then(|rule| rule.background.as_ref())
                            .into_iter()
                            .flat_map(|background| &background.steps),
                    )
                    .chain(&scenario.steps)
                    .map(move |step| (step, on_host))
            })
        })
}

fn phase(step: &Step) -> &'static str {
    match step.ty {
        StepType::Given => "Given",
        StepType::When => "When",
        StepType::Then => "Then",
    }
}

/// Emits distinct authored usages after expanding outline examples. The
/// world, hooks, and step bodies are never run in this mode.
pub fn report<W: WorldInventory + Debug>(directory: &Path) {
    report_excluding::<W>(directory, None);
}

pub(crate) fn report_excluding<W: WorldInventory + Debug>(
    directory: &Path,
    excluded: Option<&Path>,
) {
    let Ok(runner) = std::env::var(ENV) else {
        return;
    };
    let mut rows = BTreeSet::new();
    register::<W, W::Given>(&mut rows, &runner, "Given");
    register::<W, W::When>(&mut rows, &runner, "When");
    register::<W, W::Then>(&mut rows, &runner, "Then");
    assert!(!rows.is_empty(), "{runner} has no registered steps");

    let mut files = Vec::new();
    feature_files(directory, excluded, &mut files);
    assert!(!files.is_empty(), "{} has no features", directory.display());

    let collection = W::collection();
    for path in files {
        let feature = Feature::parse_path(&path, GherkinEnv::default())
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
            .expand_examples()
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        let feature_path = path.display();
        for (step, on_host) in feature_steps(&feature) {
            let phase = phase(step);
            let line = step.position.line;
            let column = step.position.col;
            let binding = match collection.find(step) {
                Ok(Some((_, _, Some(location), _))) => location,
                Ok(Some(_)) => panic!("missing binding location for {:?}", step.value),
                Ok(None) => {
                    let kind = if on_host { "undefined" } else { "unavailable" };
                    rows.insert(format!(
                        "{PREFIX}\t{runner}\t{kind}\t{phase}\t{feature_path}\t{line}\t{column}\t{:?}",
                        step.value,
                    ));
                    continue;
                }
                Err(error) => {
                    rows.insert(format!(
                        "{PREFIX}\t{runner}\tambiguous\t{phase}\t{feature_path}\t{line}\t{column}\t{:?}\t{:?}",
                        step.value, error.to_string(),
                    ));
                    continue;
                }
            };
            let Location {
                path,
                line: binding_line,
                column: binding_column,
            } = binding;
            rows.insert(format!(
                "{PREFIX}\t{runner}\tuse\t{phase}\t{path}\t{binding_line}\t{binding_column}\t{feature_path}\t{line}\t{column}",
            ));
        }
    }

    for row in rows {
        println!("{row}");
    }
}
