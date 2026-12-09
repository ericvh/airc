//! The precedence of local requests over datagrams for the core (ADR 0038).
//!
//! The daemon's loop calls [`Precedence::yield_to_requests`] before each
//! datagram. It lets go first the requests being dispatched and the callers
//! blocked on the core lock, for a bounded time. A request writing its
//! answer, or waiting for an entry, does not count: a client that does not
//! read its replies holds back no datagram.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use tokio::sync::Notify;

/// Callers that go before the next datagram.
#[derive(Default)]
pub(super) struct Precedence {
    /// Callers blocked on the core lock.
    contending: AtomicUsize,
    /// Requests being dispatched that do not wait for an entry.
    dispatching: AtomicUsize,
    /// Woken when either count falls.
    fell: Notify,
}

/// A request counted as being dispatched until dropped.
pub(super) struct Dispatching<'a>(&'a Precedence);

impl Drop for Dispatching<'_> {
    fn drop(&mut self) {
        self.0.dispatching.fetch_sub(1, Ordering::AcqRel);
        self.0.fell.notify_waiters();
    }
}

impl Precedence {
    /// Locks `mutex`, counted among the callers that go first while blocked.
    pub(super) fn lock<'a, T>(&self, mutex: &'a Mutex<T>) -> MutexGuard<'a, T> {
        self.contending.fetch_add(1, Ordering::AcqRel);
        let guard = mutex.lock().expect("lock");
        self.contending.fetch_sub(1, Ordering::AcqRel);
        self.fell.notify_waiters();
        guard
    }

    /// Counts a request as being dispatched until the guard is dropped.
    pub(super) fn dispatching(&self) -> Dispatching<'_> {
        self.dispatching.fetch_add(1, Ordering::AcqRel);
        Dispatching(self)
    }

    fn pending(&self) -> bool {
        self.contending.load(Ordering::Acquire) > 0 || self.dispatching.load(Ordering::Acquire) > 0
    }

    /// Waits, for at most `limit`, until no request is being dispatched and
    /// no caller is blocked on the core lock.
    pub(super) async fn yield_to_requests(&self, limit: Duration) {
        let deadline = tokio::time::Instant::now() + limit;
        loop {
            let fell = self.fell.notified();
            tokio::pin!(fell);
            fell.as_mut().enable();
            if !self.pending() {
                return;
            }
            if tokio::time::timeout_at(deadline, fell).await.is_err() {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Instant;

    use super::*;

    const LIMIT: Duration = Duration::from_secs(5);

    #[tokio::test]
    async fn nothing_pending_yields_nothing() {
        let precedence = Precedence::default();
        let start = Instant::now();
        precedence.yield_to_requests(LIMIT).await;
        assert!(start.elapsed() < Duration::from_secs(1));
    }

    #[tokio::test]
    async fn a_dispatch_goes_first_until_it_returns() {
        let precedence = Arc::new(Precedence::default());
        let guard = Arc::clone(&precedence);
        let request = tokio::spawn(async move {
            let _dispatching = guard.dispatching();
            tokio::time::sleep(Duration::from_millis(100)).await;
        });
        tokio::time::sleep(Duration::from_millis(10)).await;
        let start = Instant::now();
        precedence.yield_to_requests(LIMIT).await;
        let waited = start.elapsed();
        assert!(waited >= Duration::from_millis(50), "{waited:?}");
        assert!(waited < Duration::from_secs(2), "{waited:?}");
        request.await.unwrap();
    }

    #[tokio::test]
    async fn a_long_dispatch_holds_datagrams_back_for_the_limit_only() {
        let precedence = Precedence::default();
        let _dispatching = precedence.dispatching();
        let start = Instant::now();
        precedence
            .yield_to_requests(Duration::from_millis(20))
            .await;
        assert!(start.elapsed() < Duration::from_secs(1));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_caller_blocked_on_the_lock_goes_first() {
        let precedence = Arc::new(Precedence::default());
        let core = Arc::new(Mutex::new(0u32));
        // Another thread holds the lock until told to release it.
        let (release, released) = std::sync::mpsc::channel::<()>();
        let (locked, is_locked) = std::sync::mpsc::channel::<()>();
        let holder = {
            let core = Arc::clone(&core);
            std::thread::spawn(move || {
                let _held = core.lock().unwrap();
                locked.send(()).unwrap();
                released.recv().unwrap();
            })
        };
        is_locked.recv().unwrap();
        let waiter = {
            let (precedence, core) = (Arc::clone(&precedence), Arc::clone(&core));
            std::thread::spawn(move || *precedence.lock(&core) += 1)
        };
        while !precedence.pending() {
            std::thread::yield_now();
        }
        let yielded = {
            let precedence = Arc::clone(&precedence);
            tokio::spawn(async move { precedence.yield_to_requests(LIMIT).await })
        };
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!yielded.is_finished());
        release.send(()).unwrap();
        yielded.await.unwrap();
        holder.join().unwrap();
        waiter.join().unwrap();
        assert_eq!(*core.lock().unwrap(), 1);
    }
}
