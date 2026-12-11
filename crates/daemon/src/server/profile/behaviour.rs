//! The exact expiry boundary and clear semantics with a fixed reader clock.

use airc_api::api::StatusText;
use cucumber::{World, given, then, when};

use super::current;

#[derive(Debug, Default, World)]
struct Status {
    status: StatusText,
    current: Option<bool>,
}

#[given(regex = r#"^a status with text "([^"]*)", emoji "([^"]*)", and expiry (none|\d+)$"#)]
fn status(s: &mut Status, text: String, emoji: String, expiry: String) {
    s.status = StatusText {
        emoji: (!emoji.is_empty()).then_some(emoji),
        text,
        until_ms: (expiry != "none").then(|| expiry.parse().unwrap()),
    };
}

#[when(regex = r"^the reader checks it at Unix millisecond (\d+)$")]
fn read_status(s: &mut Status, at: u64) {
    s.current = Some(current(&s.status, at));
}

#[then(regex = r"^the status is (current|not current)$")]
fn is_current(s: &mut Status, expected: String) {
    assert_eq!(s.current.take(), Some(expected == "current"));
}

#[test]
fn scenarios() {
    cucumber::Features::<Status>::new("AIRC_DAEMON_SCENARIO", FEATURES).run_blocking();
}

const FEATURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/features/profile");
cucumber::step_usage_test!(Status, FEATURES);
