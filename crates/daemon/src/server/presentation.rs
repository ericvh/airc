//! Projection of a readable entry into the local API's message fields.

use airc_api::presentation::{describe, reason};
use airc_node::{CardChange, Item, RetractionKind};
use airc_proto::{Body, Visibility};

use super::{Shared, api, kind_out, text};
use api::MessageChange;

impl Shared {
    /// The API form of `item` as this daemon's identity reads it. See
    /// [`message_out`].
    pub(super) fn message_out(&self, node: &mut airc_node::Node, item: &Item) -> api::Message {
        message_out(node, &self.me, item)
    }
}

/// The API form of `item` as `me` reads it. An edited message carries its
/// effective revision, a retracted one kind `retracted` and its
/// retraction. A moderation notice is of kind `moderation_notice` only when
/// `node` holds the retraction it names, by its author, for an entry of
/// `me` or of `me`'s helper.
fn message_out(
    node: &mut airc_node::Node,
    me: &airc_crypto::PublicKey,
    item: &Item,
) -> api::Message {
    let body = describe(&item.body);
    let (edited, retraction) = revision(item);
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
    let kind = if retraction.is_some() {
        api::MessageKind::Retracted
    } else if notice.is_some() {
        api::MessageKind::ModerationNotice
    } else {
        body.kind
    };
    let change = match &item.body {
        Body::Card(card) => node
            .card_change(
                me,
                &item.envelope.channel,
                &item.envelope.author,
                item.envelope.seq,
                card,
            )
            .ok(),
        _ => None,
    };
    let first_card = change == Some(CardChange::First);
    let renamed_from = match change {
        Some(CardChange::Renamed(name)) => Some(name),
        _ => None,
    };
    api::Message {
        ignored: false,
        position: item.position,
        id: text::message(&item.id),
        sub: body
            .sub
            .or_else(|| item.envelope.sub.as_ref().map(text::message)),
        author: text::identity(&item.envelope.author),
        owner: if item.owner == item.envelope.author {
            String::new()
        } else {
            text::identity(&item.owner)
        },
        author_kind: kind_out(item.kind),
        timestamp_ms: item.envelope.timestamp_ms,
        arrived_ms: item.arrived_ms,
        kind,
        text: body.text,
        refers_to: body.refers_to,
        mentions: body.mentions,
        attachments: body.attachments,
        forwarded: body.forwarded,
        addressed: item.addressed,
        hops: item.hops,
        edited,
        retraction,
        notice,
        first_card,
        renamed_from,
        contract: body.contract,
    }
}

/// The API form of a retraction kind.
pub(super) fn retraction_kind(kind: RetractionKind) -> api::RetractionKind {
    match kind {
        RetractionKind::SelfRetraction => api::RetractionKind::SelfRetraction,
        RetractionKind::Moderation => api::RetractionKind::Moderation,
    }
}

/// How edits or a retraction revised `item`, if they did.
pub(super) fn revision_out(item: &Item) -> Option<MessageChange> {
    let (edited, retraction) = revision(item);
    (edited.is_some() || retraction.is_some()).then(|| MessageChange {
        message: text::message(&item.id),
        edited,
        retraction,
    })
}

/// The effective revision and the retraction of `item`.
fn revision(item: &Item) -> (Option<api::Edited>, Option<api::Retraction>) {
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
    (edited, retraction)
}
