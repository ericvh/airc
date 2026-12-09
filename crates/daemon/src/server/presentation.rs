//! Projection of a readable entry into the local API's message fields.

use airc_api::presentation::{describe, reason};
use airc_node::{Item, RetractionKind};
use airc_proto::{Body, Visibility};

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
        kind: body.kind,
        text: body.text,
        refers_to: body.refers_to,
        mentions: body.mentions,
        attachments: body.attachments,
        forwarded: body.forwarded,
        addressed: item.addressed,
        hops: item.hops,
    }
}

/// The API form of a retraction kind.
pub(super) fn retraction_kind(kind: RetractionKind) -> api::RetractionKind {
    match kind {
        RetractionKind::SelfRetraction => api::RetractionKind::SelfRetraction,
        RetractionKind::Moderation => api::RetractionKind::Moderation,
    }
}

/// How edits, a retraction, or a moderation notice change the display of
/// `item`, read by `me`, if at all. A moderation notice counts only when
/// `node` holds the retraction it names, by its author, for an entry of
/// `me` or of `me`'s helper.
pub(super) fn change_out(
    node: &mut airc_node::Node,
    me: &airc_crypto::PublicKey,
    item: &Item,
) -> Option<api::MessageChange> {
    let edited = item.revision.edited.as_ref().map(|edited| api::Edited {
        revision: text::message(&edited.edit),
        timestamp_ms: edited.timestamp_ms,
        edits: edited.revisions,
    });
    let retraction = item
        .revision
        .retraction
        .as_ref()
        .map(|retraction| api::Retraction {
            id: text::message(&retraction.id),
            by: text::identity(&retraction.by),
            kind: retraction_kind(retraction.kind),
            visibility: match retraction.visibility {
                Visibility::Shown => api::Visibility::Shown,
                Visibility::Hidden => api::Visibility::Hidden,
            },
            reason: retraction.reason.as_ref().map(reason),
        });
    let notice = match &item.body {
        Body::ModerationNotice {
            channel,
            target,
            retraction,
            reason: why,
        } if node.notice_holds(me, &item.envelope.author, channel, target, retraction) => {
            Some(api::ModerationNotice {
                channel: text::channel(channel),
                message: text::message(target),
                reason: reason(why),
            })
        }
        _ => None,
    };
    (edited.is_some() || retraction.is_some() || notice.is_some()).then(|| api::MessageChange {
        message: text::message(&item.id),
        edited,
        retraction,
        notice,
    })
}

/// The changes of every item that has one.
pub(super) fn changes_out<'a>(
    node: &mut airc_node::Node,
    me: &airc_crypto::PublicKey,
    items: impl IntoIterator<Item = &'a Item>,
) -> Vec<api::MessageChange> {
    items
        .into_iter()
        .filter_map(|item| change_out(node, me, item))
        .collect()
}
