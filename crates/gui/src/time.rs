//! The forms in which the desktop shows a time. Local forms use the
//! reader's time zone and 12- or 24-hour clock. UTC forms use the 24-hour
//! clock and say UTC.

use jiff::Timestamp;
use jiff::tz::TimeZone;

use crate::preferences::Preferences;
use crate::theme::timestamp;

/// The strftime format of a day heading: `Friday, December 5, 2026`.
pub(crate) const DAY: &str = "%A, %B %-d, %Y";

/// How the reader reads a local time: a time zone and a clock.
#[derive(Clone)]
pub(crate) struct Local {
    zone: TimeZone,
    clock: &'static str,
}

impl Local {
    /// The system time zone and the clock of the reader's preferences.
    pub(crate) fn of(ctx: &egui::Context) -> Self {
        Self::in_zone(ctx, TimeZone::system())
    }

    /// `zone` and the clock of the reader's preferences.
    pub(crate) fn in_zone(ctx: &egui::Context, zone: TimeZone) -> Self {
        Self {
            zone,
            clock: Preferences::get(ctx).time_format(),
        }
    }

    /// The time of day, such as `14:30` or `2:30 PM`.
    pub(crate) fn time(&self, ms: u64) -> Option<String> {
        zoned(&self.zone, ms, self.clock)
    }

    /// The date and time of day, such as `Dec 5, 14:30`.
    pub(crate) fn date_time(&self, ms: u64) -> Option<String> {
        zoned(&self.zone, ms, &format!("%b %-d, {}", self.clock))
    }
}

/// The day of `ms` in `zone`, as a heading: `Friday, December 5, 2026`.
pub(crate) fn day(zone: &TimeZone, ms: u64) -> Option<String> {
    zoned(zone, ms, DAY)
}

fn zoned(zone: &TimeZone, ms: u64, format: &str) -> Option<String> {
    timestamp(ms).map(|at| {
        at.to_zoned_datetime(zone.clone())
            .strftime(format)
            .to_string()
    })
}

fn utc(ms: u64, format: &str) -> String {
    timestamp(ms).map_or_else(|| format!("{ms} ms"), |at| at.strftime(format).to_string())
}

/// A deadline or expiry to the minute: `2026-12-05 14:30 UTC`.
pub(crate) fn utc_minute(ms: u64) -> String {
    utc(ms, "%Y-%m-%d %H:%M UTC")
}

/// A recorded moment to the second: `2026-12-05 14:30:05 UTC`.
pub(crate) fn utc_second(ms: u64) -> String {
    utc(ms, "%Y-%m-%d %H:%M:%S UTC")
}

/// A time of day in UTC: `14:30 UTC`.
pub(crate) fn utc_time(ms: u64) -> String {
    utc(ms, "%H:%M UTC")
}

/// A date in UTC: `5 Dec 2026`.
pub(crate) fn utc_date(ms: u64) -> String {
    utc(ms, "%-d %b %Y")
}

/// A date and time in words: `5 Dec 2026 at 14:30 UTC`.
pub(crate) fn utc_long(at: Timestamp) -> String {
    at.strftime("%-d %b %Y at %H:%M UTC").to_string()
}

/// [`utc_long`] of a time in milliseconds.
pub(crate) fn utc_long_ms(ms: u64) -> String {
    timestamp(ms).map_or_else(|| format!("{ms} ms"), utc_long)
}

/// A diagnostic stamp to the millisecond: `14:30:05.123 UTC`.
pub(crate) fn stamp(ms: u64) -> String {
    utc(ms, "%H:%M:%S%.3f UTC")
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: u64 = 1_796_481_005_123;

    #[test]
    fn utc_forms_say_utc_and_use_the_24_hour_clock() {
        assert_eq!(utc_minute(AT), "2026-12-05 14:30 UTC");
        assert_eq!(utc_second(AT), "2026-12-05 14:30:05 UTC");
        assert_eq!(utc_time(AT), "14:30 UTC");
        assert_eq!(utc_date(AT), "5 Dec 2026");
        assert_eq!(utc_long_ms(AT), "5 Dec 2026 at 14:30 UTC");
        assert_eq!(stamp(AT), "14:30:05.123 UTC");
    }

    #[test]
    fn local_forms_follow_the_clock() {
        let twelve = Local {
            zone: TimeZone::UTC,
            clock: "%-I:%M %p",
        };
        assert_eq!(twelve.time(AT).unwrap(), "2:30 PM");
        assert_eq!(twelve.date_time(AT).unwrap(), "Dec 5, 2:30 PM");
        assert_eq!(
            day(&TimeZone::UTC, AT).unwrap(),
            "Saturday, December 5, 2026"
        );
    }
}
