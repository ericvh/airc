//! Pacing shared by the detached-evidence exchanges: owner histories and
//! cutover evidence.

/// A pull with no new page for this long is dropped.
pub(super) const PULL_TIMEOUT_MS: u64 = 60_000;
/// Evidence transfers one exchange holds in flight at once, across every
/// peer.
pub(super) const MAX_PULLS: usize = 2;
/// Pages one peer is answered in each window.
pub(super) const PAGES_PER_WINDOW: u8 = 8;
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

/// One page of evidence as an exchange frame carries it.
pub(super) struct Page {
    /// Where the page begins in the evidence.
    pub(super) offset: u32,
    /// The length of the complete evidence.
    pub(super) total: u32,
    /// The page's bytes.
    pub(super) bytes: Vec<u8>,
}

/// What a pull does after accepting a page.
pub(super) enum Progress {
    /// Read the page beginning at this offset next.
    Next(u32),
    /// The evidence is complete.
    Complete(Vec<u8>),
}

/// The evidence received so far by one pull.
#[derive(Default)]
pub(super) struct Received {
    bytes: Vec<u8>,
    total: Option<u32>,
}

impl Received {
    /// The offset of the next page to read.
    pub(super) fn offset(&self) -> u32 {
        u32::try_from(self.bytes.len()).expect("bounded by the total")
    }

    /// Appends `page` if it continues the evidence. None when the page is
    /// empty, begins elsewhere, or names another total: the pull is then
    /// abandoned.
    pub(super) fn accept(&mut self, page: Page) -> Option<Progress> {
        if page.bytes.is_empty()
            || page.offset as usize != self.bytes.len()
            || self.total.is_some_and(|known| known != page.total)
        {
            return None;
        }
        self.total = Some(page.total);
        self.bytes.extend(page.bytes);
        Some(if self.bytes.len() < page.total as usize {
            Progress::Next(self.offset())
        } else {
            Progress::Complete(std::mem::take(&mut self.bytes))
        })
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

    fn page(offset: u32, total: u32, bytes: &[u8]) -> Page {
        Page {
            offset,
            total,
            bytes: bytes.to_vec(),
        }
    }

    #[test]
    fn a_pull_accepts_only_the_page_that_continues_it() {
        let mut received = Received::default();
        assert!(received.accept(page(0, 6, b"")).is_none());
        assert!(received.accept(page(3, 6, b"def")).is_none());
        assert!(matches!(
            received.accept(page(0, 6, b"abc")),
            Some(Progress::Next(3))
        ));
        assert!(received.accept(page(3, 7, b"def")).is_none());
        assert!(received.accept(page(0, 6, b"abc")).is_none());
        assert!(matches!(
            received.accept(page(3, 6, b"def")),
            Some(Progress::Complete(bytes)) if bytes == b"abcdef"
        ));
    }

    #[test]
    fn a_window_admits_its_limit_and_restarts() {
        let mut window = RateWindow::default();
        assert!((0..3).all(|_| window.allow(5_000, 3)));
        assert!(!window.allow(5_999, 3));
        assert!(window.allow(6_000, 3));
    }
}
