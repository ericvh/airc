//! Revision-driven waits shared by the local API operations.

use std::collections::BTreeMap;
use std::time::Duration;

use tokio::sync::watch;
use tokio::time::{Instant, sleep_until, timeout_at};

use super::MAX_WAIT;

#[cfg(test)]
mod benchmark;

pub(super) enum Wait<T> {
    Ready(T),
    Until(Instant),
}

/// Subscriptions keyed by the state a query reads.
pub(super) struct Watches<Key>(BTreeMap<Key, watch::Sender<u64>>);

impl<Key> Default for Watches<Key> {
    fn default() -> Self {
        Self(BTreeMap::new())
    }
}

impl<Key: Ord> Watches<Key> {
    pub(super) fn subscribe(&mut self, key: Key) -> watch::Receiver<u64> {
        if let Some(existing) = self.0.get(&key) {
            return existing.subscribe();
        }
        self.0.retain(|_, sender| sender.receiver_count() > 0);
        let (sender, receiver) = watch::channel(0);
        self.0.insert(key, sender);
        receiver
    }

    pub(super) fn publish(&self, keys: impl IntoIterator<Item = Key>) {
        for key in keys {
            self.publish_ref(&key);
        }
    }

    pub(super) fn publish_ref(&self, key: &Key) {
        if let Some(sender) = self.0.get(key) {
            sender.send_modify(|revision| *revision = revision.wrapping_add(1));
        }
    }

    pub(super) fn publish_where(&self, matches: impl Fn(&Key) -> bool) {
        for (key, sender) in &self.0 {
            if matches(key) {
                sender.send_modify(|revision| *revision = revision.wrapping_add(1));
            }
        }
    }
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
    use airc_crypto::{Digest, PublicKey, SuiteId};
    use airc_node::ReadableStream;
    use airc_proto::{ChannelId, MsgId};

    #[test]
    fn publications_wake_only_the_matching_reader_and_stream() {
        let stream = ReadableStream {
            reader: PublicKey::new(SuiteId(1), vec![1]),
            channel: ChannelId::Group(Digest::new(SuiteId(1), vec![2])),
            sub: None,
        };
        let mut watches = Watches::default();
        let mut main = watches.subscribe(stream.clone());
        let other_reader = watches.subscribe(ReadableStream {
            reader: PublicKey::new(SuiteId(1), vec![3]),
            ..stream.clone()
        });
        let other_channel = watches.subscribe(ReadableStream {
            channel: ChannelId::Group(Digest::new(SuiteId(1), vec![4])),
            ..stream.clone()
        });
        let other_sub = watches.subscribe(ReadableStream {
            sub: Some(MsgId(Digest::new(SuiteId(1), vec![5]))),
            ..stream.clone()
        });
        watches.publish([stream]);
        assert_eq!(*main.borrow_and_update(), 1);
        for unrelated in [other_reader, other_channel, other_sub] {
            assert!(!unrelated.has_changed().unwrap());
        }
    }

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
