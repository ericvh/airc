//! Projection of a readable entry into the local API's message fields.

use airc_api::presentation::describe;
use airc_node::Item;

use super::{api, kind_out, text};

pub(super) fn message_out(item: &Item) -> api::Message {
    let body = describe(&item.body);
    api::Message {
        position: item.position,
        id: text::message(&item.id),
        sub: body
            .sub
            .or_else(|| item.envelope.sub.as_ref().map(text::message)),
        author: text::identity(&item.envelope.author),
        owner: text::identity(&item.owner),
        author_kind: kind_out(item.kind),
        timestamp_ms: item.envelope.timestamp_ms,
        kind: body.kind.to_owned(),
        text: body.text,
        refers_to: body.refers_to,
        mentions: body.mentions,
        attachments: body.attachments,
        forwarded: body.forwarded,
        addressed: item.addressed,
        hops: item.hops,
    }
}
