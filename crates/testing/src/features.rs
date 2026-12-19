//! The runner contract shared by every test target that runs features.

use cucumber::{
    StatsWriter as _, World, codegen::WorldInventory, event::ScenarioFinished, gherkin,
};
use std::{env, fmt::Debug, future::Future, path::PathBuf, pin::Pin};

/// Work run after each scenario on its state: the state and whether every
/// step passed.
type After<W> = Box<dyn for<'a> Fn(&'a mut W, bool) -> Pin<Box<dyn Future<Output = ()> + 'a>>>;

/// The features of one test target and how a run selects and judges them.
///
/// A run executes one scenario at a time, without retries. When the
/// environment variable named by `selector` is set, it runs only the
/// scenarios whose feature, rule, or scenario carries that tag, written
/// without `@`. The run fails when a step fails, is undefined, or is skipped,
/// when a hook fails or a feature does not parse, and when no step runs, as
/// for a tag that no scenario carries.
///
/// A scenario whose feature, rule, scenario, or examples carry a platform
/// tag (`linux`, `macos`, `unix`, or `windows`) runs only on a host of each
/// platform it names. On other hosts it is left out, as if unselected.
/// [`Features::skip_directory`] leaves out features under a named directory.
pub struct Features<W> {
    selector: &'static str,
    features: PathBuf,
    skip_directory: Option<&'static str>,
    after: Option<After<W>>,
}

impl<W> Features<W>
where
    W: World + WorldInventory + Debug,
{
    /// Features under `features`, selected by the variable `selector`.
    pub fn new(selector: &'static str, features: impl Into<PathBuf>) -> Self {
        Self {
            selector,
            features: features.into(),
            skip_directory: None,
            after: None,
        }
    }

    /// Leaves out features whose path contains the directory `name`.
    ///
    /// Two runners can share one features tree when each owns a different
    /// subdirectory.
    #[must_use]
    pub fn skip_directory(mut self, name: &'static str) -> Self {
        self.skip_directory = Some(name);
        self
    }

    /// Runs `after` once each scenario ends, with its state and whether every
    /// step passed. A scenario whose state was never built is skipped.
    #[must_use]
    pub fn after<F>(mut self, after: F) -> Self
    where
        F: for<'a> Fn(&'a mut W, bool) -> Pin<Box<dyn Future<Output = ()> + 'a>> + 'static,
    {
        self.after = Some(Box::new(after));
        self
    }

    /// Runs the features on the caller's executor, such as inside
    /// `#[tokio::test]`.
    ///
    /// # Panics
    ///
    /// When the selector is malformed or the run fails; see [`Features`].
    pub async fn run(self) {
        let Self {
            selector,
            features,
            skip_directory,
            after,
        } = self;
        let tag = selected_tag(selector);
        let filter_tag = tag.clone();
        let place = features.display().to_string();
        // On the heap: a scenario's state and steps, kept inline, fill the
        // 2 MiB stack of a test thread in debug builds.
        let result = Box::pin(
            W::cucumber()
                .with_default_cli()
                .max_concurrent_scenarios(1)
                .retry_options(|_, _, _, _| None)
                .fail_on_skipped()
                .after(move |_, _, _, finished, world| match (&after, world) {
                    (Some(after), Some(world)) => {
                        after(world, matches!(finished, ScenarioFinished::StepPassed))
                    }
                    _ => Box::pin(async {}),
                })
                .filter_run(features, move |feature, rule, scenario| {
                    runs_here(feature, rule, scenario)
                        && skip_directory.is_none_or(|name| !in_directory(feature, name))
                        && filter_tag
                            .as_deref()
                            .is_none_or(|tag| tagged(feature, rule, scenario, tag))
                }),
        )
        .await;
        assert!(
            !result.execution_has_failed(),
            "{place}: {} failed or undefined steps, {} skipped steps, {} parse errors, {} hook errors",
            result.failed_steps(),
            result.skipped_steps(),
            result.parsing_errors(),
            result.hook_errors(),
        );
        if let Some(tag) = &tag {
            assert!(
                result.passed_steps() > 0,
                "{place}: no scenario matches {selector}={tag}"
            );
        } else {
            assert!(result.passed_steps() > 0, "{place}: no step ran");
        }
    }

    /// Runs the features on its own executor, for a synchronous `#[test]`.
    /// Must not be called from inside an async runtime.
    ///
    /// # Panics
    ///
    /// As [`Features::run`].
    pub fn run_blocking(self) {
        futures_lite::future::block_on(self.run());
    }
}

/// Gives the tag in `selector`, or `None` when the variable is unset.
fn selected_tag(selector: &str) -> Option<String> {
    let tag = match env::var(selector) {
        Ok(tag) => tag,
        Err(env::VarError::NotPresent) => return None,
        Err(err) => panic!("{selector}: {err}"),
    };
    assert!(
        !tag.is_empty() && !tag.starts_with('@') && !tag.contains(char::is_whitespace),
        "{selector}={tag:?}: name one tag, without @ or spaces"
    );
    Some(tag)
}

/// Platform tags and whether the host is that platform.
const PLATFORMS: [(&str, bool); 4] = [
    ("linux", cfg!(target_os = "linux")),
    ("macos", cfg!(target_os = "macos")),
    ("unix", cfg!(unix)),
    ("windows", cfg!(windows)),
];

/// Whether the host is every platform the scenario's tags name.
pub(crate) fn runs_here(
    feature: &gherkin::Feature,
    rule: Option<&gherkin::Rule>,
    scenario: &gherkin::Scenario,
) -> bool {
    PLATFORMS
        .iter()
        .all(|(platform, host)| *host || !tagged(feature, rule, scenario, platform))
}

/// Whether the feature file sits under a directory named `name`.
fn in_directory(feature: &gherkin::Feature, name: &str) -> bool {
    feature.path.as_ref().is_some_and(|path| {
        path.components()
            .any(|component| component.as_os_str() == name)
    })
}

/// Whether the scenario, its rule, or its feature carries `tag`.
fn tagged(
    feature: &gherkin::Feature,
    rule: Option<&gherkin::Rule>,
    scenario: &gherkin::Scenario,
    tag: &str,
) -> bool {
    feature
        .tags
        .iter()
        .chain(rule.into_iter().flat_map(|rule| &rule.tags))
        .chain(&scenario.tags)
        .any(|candidate| candidate == tag)
}
