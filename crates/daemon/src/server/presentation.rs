//! Projection of a readable entry into the local API's message fields.

use airc_node::Item;
use airc_proto::{
    AclOp, Body, Content, ContractOp, EndReason, HistoryAccess, MentionTarget, MsgId, QuorumOp,
    SubChange, SubOp,
};

use super::{api, attachments, kind_out, text};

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

struct Presentation {
    kind: &'static str,
    text: String,
    refers_to: Option<String>,
    mentions: Vec<String>,
    attachments: Vec<api::AttachmentRef>,
    forwarded: Option<api::Forwarded>,
    sub: Option<String>,
}

impl Presentation {
    fn new(kind: &'static str, text: impl Into<String>, refers_to: Option<&MsgId>) -> Self {
        Self {
            kind,
            text: text.into(),
            refers_to: refers_to.map(text::message),
            mentions: Vec::new(),
            attachments: Vec::new(),
            forwarded: None,
            sub: None,
        }
    }

    fn content(kind: &'static str, content: &Content, refers_to: Option<&MsgId>) -> Self {
        Self {
            mentions: mention_strings(content.mentions.iter().map(|mention| &mention.target)),
            attachments: content
                .attachments
                .iter()
                .map(attachments::reference_out)
                .collect(),
            ..Self::new(kind, content.text.clone(), refers_to)
        }
    }
}

fn mention_strings<'a>(targets: impl IntoIterator<Item = &'a MentionTarget>) -> Vec<String> {
    targets
        .into_iter()
        .filter_map(|target| match target {
            MentionTarget::Identity(key) | MentionTarget::Owner(key) => Some(text::identity(key)),
            MentionTarget::Everyone => None,
        })
        .collect()
}

fn describe(body: &Body) -> Presentation {
    match body {
        Body::Chat { content, reply_to } => {
            Presentation::content("chat", content, reply_to.as_ref())
        }
        Body::Request { content, .. } => Presentation::content("request", content, None),
        Body::Forward {
            channel,
            message,
            content,
        } => Presentation {
            forwarded: Some(api::Forwarded {
                channel: text::channel(channel),
                message: text::message(message),
            }),
            ..Presentation::content("forward", content, None)
        },
        Body::Progress { task, content } => Presentation::content("progress", content, Some(task)),
        Body::Result { task, content, .. } => Presentation::content("result", content, Some(task)),
        Body::Cancel { task } => Presentation::new("cancel", "", Some(task)),
        Body::Card(card) => Presentation::new("card", card.display_name.clone(), None),
        Body::Status(status) => Presentation::new(
            "status",
            status
                .emoji
                .iter()
                .chain(std::iter::once(&status.text))
                .filter(|part| !part.is_empty())
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join(" "),
            None,
        ),
        Body::Acl(op) => {
            let text = match op {
                AclOp::Create(genesis, _) => format!("created channel '{}'", genesis.name),
                AclOp::Grant(grant) => format!(
                    "granted {:?} with {} history to {}",
                    api::Role::from(grant.role),
                    match grant.history {
                        HistoryAccess::Full => "full",
                        HistoryAccess::FromGrant => "new",
                    },
                    grant.subject
                )
                .to_lowercase(),
                AclOp::Revoke { subject, .. } => format!("removed {subject}"),
                AclOp::Demote { subject, role, .. } => {
                    let role = format!("{:?}", api::Role::from(*role)).to_lowercase();
                    format!("lowered role to {role} for {subject}")
                }
                AclOp::Leave => "left".to_owned(),
                AclOp::Rekey(_) => "changed keys".to_owned(),
                AclOp::Rotate { keys, .. } => if keys.fresh {
                    "rotated this identity"
                } else {
                    "delivered earlier keys to the replacement"
                }
                .to_owned(),
                AclOp::Mailbox {
                    endpoint, enabled, ..
                } => format!(
                    "{} mailbox {}",
                    if *enabled { "authorized" } else { "removed" },
                    hex::encode(endpoint),
                ),
            };
            Presentation::new("membership", text, None)
        }
        Body::KeyRequest { .. } => {
            Presentation::new("membership", "asked for the channel keys again", None)
        }
        Body::HistoryKeys { source, wrap, .. } => Presentation::new(
            "membership",
            format!(
                "delivered keys of {} to {}",
                text::channel(source),
                text::identity(&wrap.recipient)
            ),
            None,
        ),
        Body::Contract(op) => {
            let (text, refers) = match op {
                ContractOp::Declare(d) => (
                    format!(
                        "declared contract '{}': {} per token, leases of {} s, arbiter {}",
                        d.name,
                        d.slots,
                        d.lease_ms / 1000,
                        d.arbiter
                    ),
                    None,
                ),
                ContractOp::Request { contract, token } => {
                    (format!("asked for '{token}'"), Some(contract))
                }
                ContractOp::Renew { grant, .. } => ("asked to renew".to_owned(), Some(grant)),
                ContractOp::Release { request, .. } => ("released".to_owned(), Some(request)),
                ContractOp::Grant { request, .. } => ("granted".to_owned(), Some(&request.id)),
                ContractOp::Extend { grant, .. } => ("extended".to_owned(), Some(grant)),
                ContractOp::End { grant, reason, .. } => (
                    match reason {
                        EndReason::Released => "ended: released",
                        EndReason::Expired => "ended: expired",
                        EndReason::Removed => "ended: holder removed",
                        EndReason::Forced => "ended: released by an admin",
                    }
                    .to_owned(),
                    Some(grant),
                ),
            };
            Presentation::new("contract", text, refers)
        }
        Body::Subchannel(op) => {
            let (text, refers) = match op {
                SubOp::Create { name, parent, .. } => {
                    (format!("created sub-channel '{name}'"), parent.as_ref())
                }
                SubOp::Edit { sub, change, .. } => {
                    let text = match change {
                        SubChange::Rename(name) => format!("renamed sub-channel to '{name}'"),
                        SubChange::Describe(_) => "described sub-channel".to_owned(),
                        SubChange::Archive(true) => "archived sub-channel".to_owned(),
                        SubChange::Archive(false) => "reopened sub-channel".to_owned(),
                    };
                    (text, Some(sub))
                }
            };
            Presentation::new("subchannel", text, refers)
        }
        Body::SubMention {
            sub,
            source,
            targets,
        } => {
            let sub = text::message(sub);
            let summary = format!("mentioned in sub-channel {sub}");
            Presentation {
                sub: Some(sub),
                mentions: mention_strings(targets),
                ..Presentation::new("sub_mention", summary, Some(source))
            }
        }
        Body::Quorum(op) => {
            let (text, reference) = match op {
                QuorumOp::Declare { declaration, .. } => {
                    (format!("declared '{}'", declaration.name), None)
                }
                QuorumOp::Request { contract, .. } => (
                    "requested a quorum lease transition".to_owned(),
                    Some(contract),
                ),
                QuorumOp::Propose(proposal) => (
                    "proposed a quorum decision".to_owned(),
                    Some(&proposal.position.contract),
                ),
                QuorumOp::Certificate { proposal, .. } => (
                    "published quorum certificate evidence".to_owned(),
                    Some(&proposal.position.contract),
                ),
                QuorumOp::Attest(_) => ("signed a quorum statement".to_owned(), None),
                QuorumOp::Evidence(_) => ("published quorum evidence".to_owned(), None),
                QuorumOp::DeclarationProof(_) => {
                    ("relayed a signed quorum declaration".to_owned(), None)
                }
            };
            Presentation::new("quorum", text, reference)
        }
        Body::BlobChunk(_) => Presentation::new("attachment_piece", "", None),
        Body::Reaction { target, emoji, .. } => {
            Presentation::new("reaction", emoji.clone(), Some(target))
        }
        Body::Sealed(_) => Presentation::new("sealed", "", None),
    }
}
