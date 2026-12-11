//! Bounds attempts per source and separately for each admission class.

use std::collections::HashMap;
use std::hash::Hash;
use std::time::{Duration, Instant};

pub(super) struct RateBudget<Source> {
    window: Option<Instant>,
    attempts: [usize; 2],
    by_source: HashMap<Source, usize>,
}

impl<Source> Default for RateBudget<Source> {
    fn default() -> Self {
        Self {
            window: None,
            attempts: [0; 2],
            by_source: HashMap::new(),
        }
    }
}

impl<Source: Eq + Hash> RateBudget<Source> {
    pub(super) fn take(
        &mut self,
        source: Source,
        reserved: bool,
        now: Instant,
        limit: [usize; 2],
        per_source: usize,
    ) -> bool {
        if self
            .window
            .is_none_or(|start| now.saturating_duration_since(start) >= Duration::from_secs(1))
        {
            self.window = Some(now);
            self.attempts = [0; 2];
            self.by_source.clear();
        }
        let class = usize::from(reserved);
        if self.attempts[class] >= limit[class] {
            return false;
        }
        let count = self.by_source.entry(source).or_default();
        if *count >= per_source {
            return false;
        }
        *count += 1;
        self.attempts[class] += 1;
        true
    }
}
