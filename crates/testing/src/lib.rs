//! Runs executable Gherkin features for the workspace's test targets.
//!
//! A consumer takes this crate as a development dependency under the name
//! `cucumber`:
//!
//! ```toml
//! [dev-dependencies]
//! cucumber = { package = "airc-testing", path = "../testing" }
//! ```
//!
//! The root re-exports `cucumber`, so the absolute `::cucumber::` paths that
//! `#[derive(World)]`, `#[given]`, `#[when]`, and `#[then]` generate resolve
//! here. [`Features`] holds the runner contract and [`arguments`] the
//! step-argument parsing that more than one test target uses. Step definitions, scenario state,
//! and fixtures stay in the owning crate. See ADR 0047.

pub use cucumber::*;

pub mod arguments;

mod features;
mod step_usage;

pub use features::Features;

#[doc(hidden)]
pub use step_usage::report as report_step_usage;

/// Adds the ignored discovery test for a feature runner's world and input path.
#[macro_export]
macro_rules! step_usage_test {
    ($world:ty, $features:expr) => {
        #[test]
        #[ignore = "invoked by cargo xtask step-usage"]
        fn step_usage() {
            $crate::report_step_usage::<$world>($features.as_ref());
        }
    };
}
