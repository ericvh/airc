//! Pacing shared by the detached-evidence exchanges: owner histories and
//! cutover evidence.

/// A pull with no new page for this long is dropped.
pub(super) const PULL_TIMEOUT_MS: u64 = 60_000;
/// The window over which answers to one peer are counted.
pub(super) const ANSWER_WINDOW_MS: u64 = 1_000;

/// Answers sent to one peer in its current window.
#[derive(Default, Clone, Copy)]
pub(super) struct RateWindow {
    start_ms: u64,
    sent: u8,
}

impl RateWindow {
    /// Counts one answer at `now_ms`; false once `limit` answers were sent
    /// in the window, which restarts [`ANSWER_WINDOW_MS`] after it began.
    pub(super) fn allow(&mut self, now_ms: u64, limit: u8) -> bool {
        if now_ms.saturating_sub(self.start_ms) >= ANSWER_WINDOW_MS {
            self.start_ms = now_ms;
            self.sent = 0;
        }
        if self.sent >= limit {
            return false;
        }
        self.sent += 1;
        true
    }

    /// Whether the window has ended by `now_ms`.
    pub(super) fn ended(&self, now_ms: u64) -> bool {
        now_ms.saturating_sub(self.start_ms) >= ANSWER_WINDOW_MS
    }
}

/// A page beginning at `offset` together with its complete evidence length.
pub(super) fn evidence_page(
    bytes: &[u8],
    offset: u32,
    page_bytes: usize,
) -> Option<(u32, Vec<u8>)> {
    let total = u32::try_from(bytes.len()).ok()?;
    let start = offset as usize;
    if start >= bytes.len() {
        return None;
    }
    let end = start.saturating_add(page_bytes).min(bytes.len());
    Some((total, bytes[start..end].to_vec()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_admits_its_limit_and_restarts() {
        let mut window = RateWindow::default();
        assert!((0..3).all(|_| window.allow(5_000, 3)));
        assert!(!window.allow(5_999, 3));
        assert!(window.allow(6_000, 3));
    }
}
