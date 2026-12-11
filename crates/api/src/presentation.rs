//! The kind and English summary of a protocol body, as the local API shows
//! it in [`api::Message`].

use airc_proto::{
    AclOp, BlobRef, Body, ChannelChange, Content, ContractOp, EndReason, HistoryAccess,
    MentionTarget, MsgId, QuorumOp, SubChange, SubOp,
};

use crate::{api, text};

/// The API form of an attachment reference.
pub fn attachment(reference: &BlobRef) -> api::AttachmentRef {
    api::AttachmentRef {
        blob: text::blob(&reference.hash),
        size: reference.size,
        media_type: reference.media_type.clone(),
        name: reference.name.clone(),
    }
}

/// What the local API shows of one clear body: its kind, a summary in
/// English, and the fields of an [`api::Message`] that come from the body.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Presentation {
    /// The message kind, as `api::Message::kind`.
    pub kind: api::MessageKind,
    /// The text of a message, or a summary of a control entry.
    pub text: String,
    /// The entry this one refers to, as a message token.
    pub refers_to: Option<String>,
    /// Mentioned identities, as identity tokens.
    pub mentions: Vec<String>,
    /// Attachments the message references.
    pub attachments: Vec<api::AttachmentRef>,
    /// Source of a forwarded message.
    pub forwarded: Option<api::Forwarded>,
    /// Sub-channel the body names, as a message token.
    pub sub: Option<String>,
}

impl Presentation {
    fn new(kind: api::MessageKind, text: impl Into<String>, refers_to: Option<&MsgId>) -> Self {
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

    fn content(kind: api::MessageKind, content: &Content, refers_to: Option<&MsgId>) -> Self {
        Self {
            mentions: mention_strings(content.mentions.iter().map(|mention| &mention.target)),
            attachments: content.attachments.iter().map(attachment).collect(),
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

/// The kind and summary of `body`, and the fields it gives a message.
pub fn describe(body: &Body) -> Presentation {
    match body {
        Body::Chat { content, reply_to } => {
            Presentation::content(api::MessageKind::Chat, content, reply_to.as_ref())
        }
        Body::Request { content, .. } => {
            Presentation::content(api::MessageKind::Request, content, None)
        }
        Body::Forward {
            channel,
            message,
            content,
        } => Presentation {
            forwarded: Some(api::Forwarded {
                channel: text::channel(channel),
                message: text::message(message),
            }),
            ..Presentation::content(api::MessageKind::Forward, content, None)
        },
        Body::Progress { task, content } => {
            Presentation::content(api::MessageKind::Progress, content, Some(task))
        }
        Body::Result { task, content, .. } => {
            Presentation::content(api::MessageKind::Result, content, Some(task))
        }
        Body::Cancel { task } => Presentation::new(api::MessageKind::Cancel, "", Some(task)),
        Body::Card(card) => {
            Presentation::new(api::MessageKind::Card, card.display_name.clone(), None)
        }
        Body::Status(status) => Presentation::new(
            api::MessageKind::Status,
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
                    "granted {} with {} history to {}",
                    api::name(&api::Role::from(grant.role)),
                    match grant.history {
                        HistoryAccess::Full => "full",
                        HistoryAccess::FromGrant => "new",
                    },
                    grant.subject
                ),
                AclOp::Revoke { subject, .. } => format!("removed {subject}"),
                AclOp::Demote { subject, role, .. } => {
                    let role = api::name(&api::Role::from(*role));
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
                    text::hex(endpoint),
                ),
                AclOp::ChannelPolicy {
                    edits,
                    operator_retraction,
                } => format!(
                    "set the channel policy: edits {}, operator retraction {}",
                    if *edits { "allowed" } else { "denied" },
                    if *operator_retraction {
                        "allowed"
                    } else {
                        "denied"
                    },
                ),
            };
            Presentation::new(api::MessageKind::Membership, text, None)
        }
        Body::KeyRequest { .. } => Presentation::new(
            api::MessageKind::Membership,
            "asked for the channel keys again",
            None,
        ),
        Body::HistoryKeys { source, wrap, .. } => Presentation::new(
            api::MessageKind::Membership,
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
            Presentation::new(api::MessageKind::Contract, text, refers)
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
                        SubChange::Forge(Some(_)) => "set the sub-channel forge".to_owned(),
                        SubChange::Forge(None) => "cleared the sub-channel forge".to_owned(),
                    };
                    (text, Some(sub))
                }
                SubOp::Channel { change, .. } => {
                    let text = match change {
                        ChannelChange::Forge(Some(_)) => "set the channel forge",
                        ChannelChange::Forge(None) => "cleared the channel forge",
                        ChannelChange::Guide(Some(_)) => "published the channel guide",
                        ChannelChange::Guide(None) => "cleared the channel guide",
                    };
                    (text.to_owned(), None)
                }
            };
            Presentation::new(api::MessageKind::Subchannel, text, refers)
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
                ..Presentation::new(api::MessageKind::SubMention, summary, Some(source))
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
            Presentation::new(api::MessageKind::Quorum, text, reference)
        }
        Body::BlobChunk(_) => Presentation::new(api::MessageKind::AttachmentPiece, "", None),
        Body::Reaction { target, emoji, .. } => {
            Presentation::new(api::MessageKind::Reaction, emoji.clone(), Some(target))
        }
        Body::Sealed(_) | Body::Detachable(_) => {
            Presentation::new(api::MessageKind::Sealed, "", None)
        }
        Body::Edit {
            target,
            text,
            mentions,
        } => Presentation {
            mentions: mention_strings(mentions.iter().map(|mention| &mention.target)),
            ..Presentation::new(api::MessageKind::Chat, text.clone(), Some(target))
        },
        Body::Retract { target, .. } => Presentation::new(
            api::MessageKind::Membership,
            format!("retracted {}", text::message(target)),
            Some(target),
        ),
        Body::ModerationNotice {
            channel,
            target,
            reason,
            ..
        } => Presentation::new(
            api::MessageKind::Chat,
            notice_text(channel, target, reason),
            None,
        ),
    }
}

/// The text of a moderation notice: what its author reports was
/// retracted, and why. The whole text is the author's claim; the reason's
/// text is the author's own words.
pub fn notice_text(
    channel: &airc_proto::ChannelId,
    target: &MsgId,
    reason: &airc_proto::Reason,
) -> String {
    let mut out = format!(
        "reports retracting {} in {}: {}",
        text::message(target),
        text::channel(channel),
        reason.code.name()
    );
    if let Some(explanation) = &reason.text {
        out.push_str(": ");
        out.push_str(explanation);
    }
    out
}

/// The API form of a reason.
pub fn reason(reason: &airc_proto::Reason) -> api::Reason {
    api::Reason {
        code: reason.code.name().to_owned(),
        text: reason.text.clone(),
    }
}

#[cfg(test)]
mod tests {
    use airc_crypto::{Digest, PublicKey, SuiteId};
    use airc_proto::{AclOp, Body, MsgId, Role, TransportKind};

    use super::describe;
    use crate::api;

    fn summary(op: AclOp) -> String {
        describe(&Body::Acl(op)).text
    }

    #[test]
    fn role_names_match_the_former_debug_form() {
        for role in [Role::Reader, Role::Writer, Role::Operator, Role::Admin] {
            let role = api::Role::from(role);
            assert_eq!(api::name(&role), format!("{role:?}").to_lowercase());
        }
    }

    #[test]
    fn demotion_and_mailbox_summaries() {
        let subject = PublicKey::new(SuiteId(1), vec![0xab; 4]);
        let demote = AclOp::Demote {
            subject,
            admission: MsgId(Digest::new(SuiteId(1), vec![0; 32])),
            role: Role::Reader,
            through_seq: None,
            dependents: Vec::new(),
        };
        assert_eq!(summary(demote), "lowered role to reader for 0001:abababab");
        let mailbox = AclOp::Mailbox {
            transport: TransportKind::InMemory,
            endpoint: vec![0x0f, 0xa0],
            enabled: true,
        };
        assert_eq!(summary(mailbox), "authorized mailbox 0fa0");
    }
}
