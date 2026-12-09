//! Read pacing: the byte allowance that bounds how fast one connection is
//! read.

use std::time::{Duration, Instant};

use crate::Limits;

/// Paces reads from one connection with a byte allowance that refills
/// over time. Not reading is what slows a sender: its streams stay open
/// and it runs out of them.
pub(super) struct ReadPacer {
    limits: Limits,
    allowance: u64,
    /// Refill earned since `refilled` and not yet a whole byte, in
    /// byte-nanoseconds per second: always below one billion.
    fraction: u128,
    refilled: Instant,
}

const NANOS_PER_SECOND: u128 = 1_000_000_000;

impl ReadPacer {
    pub(super) fn new(limits: Limits, now: Instant) -> Self {
        Self {
            limits,
            allowance: limits.burst_bytes,
            fraction: 0,
            refilled: now,
        }
    }

    /// Counts `size` bytes read at `now`; the pause owed before the next
    /// read, if the allowance does not cover them.
    pub(super) fn after(&mut self, size: u64, now: Instant) -> Option<Duration> {
        let rate = u128::from(self.limits.bytes_per_second);
        let elapsed = now.saturating_duration_since(self.refilled).as_nanos();
        self.refilled = self.refilled.max(now);
        let earned = elapsed.saturating_mul(rate).saturating_add(self.fraction);
        let regained = u64::try_from(earned / NANOS_PER_SECOND).unwrap_or(u64::MAX);
        self.fraction = earned % NANOS_PER_SECOND;
        self.allowance = self.allowance.saturating_add(regained);
        if self.allowance >= self.limits.burst_bytes {
            self.allowance = self.limits.burst_bytes;
            self.fraction = 0;
        }
        if self.allowance < size && rate > 0 {
            // The pause earns the missing bytes; what it earns beyond them
            // stays in `fraction`.
            let owed = u128::from(size - self.allowance) * NANOS_PER_SECOND - self.fraction;
            let wait = owed.div_ceil(rate);
            self.fraction = wait * rate - owed;
            self.allowance = 0;
            let wait = Duration::from_nanos(u64::try_from(wait).unwrap_or(u64::MAX));
            self.refilled = now + wait;
            Some(wait)
        } else {
            self.allowance = self.allowance.saturating_sub(size);
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Limits;

    #[test]
    fn reads_beyond_the_burst_wait_for_the_refill() {
        let limits = Limits {
            burst_bytes: 1_000,
            bytes_per_second: 1_000,
            ..Limits::default()
        };
        let start = Instant::now();
        let mut pacer = ReadPacer::new(limits, start);
        assert_eq!(pacer.after(600, start), None);
        // 400 bytes left: 200 more are owed, a fifth of a second.
        assert_eq!(pacer.after(600, start), Some(Duration::from_millis(200)));
        // Half a second after the pause, 500 bytes have come back.
        let later = start + Duration::from_millis(700);
        assert_eq!(pacer.after(500, later), None);
        assert_eq!(pacer.after(1, later), Some(Duration::from_millis(1)));
    }

    #[test]
    fn sub_millisecond_reads_sustain_the_configured_rate() {
        let limits = Limits {
            burst_bytes: 10_000,
            bytes_per_second: 1_000_000,
            ..Limits::default()
        };
        let start = Instant::now();
        let mut pacer = ReadPacer::new(limits, start);
        let mut now = start;
        let mut read = 0u64;
        // 100-byte reads every 30 microseconds ask for 3.3 MB/s.
        while now < start + Duration::from_secs(10) {
            read += 100;
            now += pacer.after(100, now).unwrap_or_default() + Duration::from_micros(30);
        }
        let seconds = now.duration_since(start).as_secs_f64();
        let rate = (read - limits.burst_bytes) as f64 / seconds;
        assert!(
            (rate - 1_000_000.0).abs() < 1_000.0,
            "{rate} bytes per second"
        );
    }

    #[test]
    fn reads_slower_than_the_rate_never_wait() {
        let limits = Limits {
            burst_bytes: 1_000,
            bytes_per_second: 1_000_000,
            ..Limits::default()
        };
        let start = Instant::now();
        let mut pacer = ReadPacer::new(limits, start);
        // 400 bytes every 500 microseconds: 800 kB/s, below the rate.
        for step in 1..10_000u32 {
            let now = start + Duration::from_micros(500) * step;
            assert_eq!(pacer.after(400, now), None, "read {step}");
        }
    }
}
