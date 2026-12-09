//! Timing and settings of the release benchmarks, which are ignored tests
//! that print one line of results.

use std::str::FromStr;
use std::time::{Duration, Instant};

/// The value of environment variable `name`, else `default`. Panics when
/// the variable is set and does not parse.
pub fn setting<T: FromStr>(name: &str, default: T) -> T {
    std::env::var(name).map_or(default, |value| {
        value
            .parse()
            .unwrap_or_else(|_| panic!("{name} is not a valid value: {value}"))
    })
}

/// The result of `f` and the time it took.
pub fn timed<T>(f: impl FnOnce() -> T) -> (T, Duration) {
    let start = Instant::now();
    let value = f();
    (value, start.elapsed())
}

/// Microseconds per item of `elapsed` over `count` items, or over one when
/// `count` is zero.
pub fn micros_per(elapsed: Duration, count: usize) -> f64 {
    elapsed.as_secs_f64() * 1e6 / count.max(1) as f64
}

/// Milliseconds of `elapsed`.
pub fn millis(elapsed: Duration) -> f64 {
    elapsed.as_secs_f64() * 1e3
}
