//! The messages that forwards name, as far as this identity can read them.
//!
//! A forward carries a reference only. The client fetches the original from
//! its channel's local history and shows it under the forward's comment;
//! an original whose channel this identity does not hold, or cannot read,
//! is shown as such.

use std::collections::HashMap;
use std::sync::Arc;

use egui::{Context, Id};

/// The channel and message token of an original.
pub(crate) type Key = (String, String);

/// What the client knows of an original.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Original {
    /// Asked for, without an answer yet.
    Loading,
    /// Not readable here: its channel is not held, or the message is not.
    Unreadable,
    /// Read from local history.
    Held {
        /// The author's display name, or a short key.
        author: String,
        /// The title of its conversation, with `#` for a group channel.
        location: String,
        /// When its author wrote it, by the author's clock.
        timestamp_ms: u64,
        /// Its text, in Markdown.
        text: String,
    },
}

fn id() -> Id {
    Id::unique("forwarded-originals")
}

/// Releases originals read through the previous connection.
pub(crate) fn clear(ctx: &Context) {
    ctx.data_mut(|data| data.remove::<Arc<HashMap<Key, Original>>>(id()));
}

/// What is known of the original `key`, if it was asked for.
pub(crate) fn get(ctx: &Context, key: &Key) -> Option<Original> {
    ctx.data(|data| {
        data.get_temp::<Arc<HashMap<Key, Original>>>(id())?
            .get(key)
            .cloned()
    })
}

/// Records what is known of the original `key`.
pub(crate) fn store(ctx: &Context, key: Key, original: Original) {
    ctx.data_mut(|data| {
        let mut known = data
            .get_temp::<Arc<HashMap<Key, Original>>>(id())
            .unwrap_or_default();
        Arc::make_mut(&mut known).insert(key, original);
        data.insert_temp(id(), known);
    });
}

/// The originals named by `messages` that were not asked for yet. Each is
/// recorded as loading.
pub(crate) fn unknown<'a>(
    ctx: &Context,
    messages: impl IntoIterator<Item = &'a airc_daemon::api::Message>,
) -> Vec<Key> {
    let mut wanted = Vec::new();
    for message in messages {
        let Some(original) = &message.forwarded else {
            continue;
        };
        let key = (original.channel.clone(), original.message.clone());
        if get(ctx, &key).is_none() && !wanted.contains(&key) {
            store(ctx, key.clone(), Original::Loading);
            wanted.push(key);
        }
    }
    wanted
}
