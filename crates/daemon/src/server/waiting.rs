//! Revision-driven waits shared by the local API operations.

use std::time::Duration;

use tokio::sync::watch;
use tokio::time::{Instant, sleep_until, timeout_at};

use super::MAX_WAIT;

pub(super) enum Wait<T> {
    Ready(T),
    Until(Instant),
}

pub(super) fn deadline(wait_ms: u64) -> Instant {
    Instant::now() + Duration::from_millis(wait_ms).min(MAX_WAIT)
}

/// Mark a revision seen before querying. A publication during the query
/// or just before the wait then triggers the next query immediately.
pub(super) async fn until<T, E>(
    mut changes: watch::Receiver<u64>,
    mut check: impl FnMut() -> Result<Wait<T>, E>,
) -> Result<T, E> {
    loop {
        drop(changes.borrow_and_update());
        match check()? {
            Wait::Ready(value) => return Ok(value),
            Wait::Until(at) => {
                if matches!(timeout_at(at, changes.changed()).await, Ok(Err(_))) {
                    sleep_until(at).await;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn publication_during_a_query_is_observed_before_the_deadline() {
        let (sender, receiver) = watch::channel(0);
        let deadline = deadline(5_000);
        let mut first = true;
        let observed = until(receiver, || {
            if std::mem::take(&mut first) {
                sender.send_replace(1);
                Ok::<_, ()>(Wait::Until(deadline))
            } else {
                Ok(Wait::Ready(Instant::now()))
            }
        })
        .await
        .unwrap();
        assert!(observed < deadline);
    }
}
