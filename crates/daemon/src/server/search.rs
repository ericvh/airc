//! Bounded search results for locally readable content.

use std::collections::BTreeMap;

use airc_proto::limits::MAX_TEXT_BYTES;
use serde_json::Value;

use super::{DEFAULT_LIMIT, Shared, api, result, text};

impl Shared {
    pub(super) async fn search_messages(
        &self,
        query: &str,
        limit: Option<usize>,
    ) -> Result<Value, api::Error> {
        const CHUNK: usize = 48;
        let query = query.trim();
        if query.is_empty() || query.len() > MAX_TEXT_BYTES {
            return Err(api::Error::argument("query"));
        }
        let query = query.to_lowercase();
        let limit = limit.unwrap_or(DEFAULT_LIMIT);
        if !(1..=DEFAULT_LIMIT).contains(&limit) {
            return Err(api::Error::argument("limit"));
        }

        let channels: Vec<_> = self.core().node.channels().cloned().collect();
        let mut matches = BTreeMap::new();
        let mut more = false;
        for channel in channels {
            let subs = self.core().node.subchannels(&self.me, &channel)?;
            let streams = std::iter::once(None).chain(subs.iter().map(Some));
            for stream in streams {
                let sub = stream.map(|sub| &sub.id);
                let channel_token = text::channel(&channel);
                let sub_token = sub.map(text::message);
                let sub_path = stream.map(|sub| sub.path.as_ref().unwrap_or(&sub.name));
                let mut before = None;
                loop {
                    let items = self
                        .core()
                        .node
                        .read_before(&self.me, &channel, sub, before, CHUNK)?;
                    let received = items.len();
                    before = items.last().map(|item| item.position);
                    for item in items {
                        let Some(content) = item.body.content() else {
                            continue;
                        };
                        let Some(offset) = content.text.to_lowercase().find(&query) else {
                            continue;
                        };
                        let time = item.envelope.timestamp_ms;
                        let key = (time, text::message(&item.id));
                        if matches.len() == limit
                            && matches
                                .first_key_value()
                                .is_some_and(|(min, _)| key <= *min)
                        {
                            more = true;
                            continue;
                        }
                        matches.insert(
                            key,
                            api::SearchHit {
                                channel: channel_token.clone(),
                                sub: sub_token.clone(),
                                sub_path: sub_path.cloned(),
                                message: text::message(&item.id),
                                author: text::identity(&item.envelope.author),
                                timestamp_ms: time,
                                preview: excerpt(&content.text, offset),
                            },
                        );
                        if matches.len() > limit {
                            more = true;
                            matches.pop_first();
                        }
                    }
                    if received < CHUNK {
                        break;
                    }
                    tokio::task::yield_now().await;
                }
            }
        }
        result(api::SearchResults {
            items: matches.into_values().rev().collect(),
            more,
        })
    }
}

/// Starts shortly before the match, translating the folded byte offset back
/// to a position in the original text before truncating by Unicode scalar.
pub(super) fn excerpt(text: &str, offset: usize) -> String {
    let matched = text
        .chars()
        .scan(0, |folded, ch| {
            let start = *folded;
            *folded += ch.to_lowercase().map(char::len_utf8).sum::<usize>();
            Some(start)
        })
        .take_while(|start| *start < offset)
        .count();
    let start = matched.saturating_sub(48);
    let mut chars = text.chars().skip(start);
    let mut preview = String::new();
    if start != 0 {
        preview.push('…');
    }
    preview.extend(chars.by_ref().take(220));
    if chars.next().is_some() {
        preview.push('…');
    }
    preview
}
