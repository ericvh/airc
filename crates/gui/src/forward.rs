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
    Loading(u64),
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
        let known = data.get_temp_mut_or_default::<Arc<HashMap<Key, Original>>>(id());
        Arc::make_mut(known).insert(key, original);
    });
}

/// Drop cached text and outstanding reads when a source disappears or
/// its signed archive boundary changes. Return whether any row can be stale.
pub(crate) fn forget_sources(ctx: &Context, changed: impl Fn(&str) -> bool) -> bool {
    ctx.data_mut(|data| {
        let known = data.get_temp_mut_or_default::<Arc<HashMap<Key, Original>>>(id());
        let before = known.len();
        Arc::make_mut(known).retain(|(channel, _), _| !changed(channel));
        known.len() != before
    })
}

/// The originals named by `messages` that were not asked for yet. Each is
/// recorded as loading.
pub(crate) fn unknown<'a>(
    ctx: &Context,
    messages: impl IntoIterator<Item = &'a airc_api::api::Message>,
    serial: u64,
) -> Vec<Key> {
    ctx.data_mut(|data| {
        let known = data.get_temp_mut_or_default::<Arc<HashMap<Key, Original>>>(id());
        let known = Arc::make_mut(known);
        let mut wanted = Vec::new();
        for original in messages
            .into_iter()
            .filter_map(|message| message.forwarded.as_ref())
        {
            let key = (original.channel.clone(), original.message.clone());
            if let std::collections::hash_map::Entry::Vacant(entry) = known.entry(key) {
                wanted.push(entry.key().clone());
                entry.insert(Original::Loading(serial));
            }
        }
        wanted
    })
}
