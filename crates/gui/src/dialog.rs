use airc_api::api::{Invite, Message, Request, Subchannel, op};
use egui::{Context, Frame, Id, Modal, RichText, ScrollArea, TextEdit, Ui};

use crate::message::Details;
use crate::theme::{self, ERROR, caption, primary};
use crate::widgets;

mod administration;
mod forms;
mod revisions;
mod tasks;
mod vote;
pub(crate) use administration::{LeaseRelease, RoleForm};
pub(crate) use forms::ForwardForm;
pub(crate) use revisions::{EditForm, RetractForm};
pub(crate) use tasks::{TaskChange, TaskForm, TaskOperation};
pub(crate) use vote::{Vote, VoteForm};

pub(crate) struct Dialog {
    pub content: Content,
    pub error: Option<String>,
    retry: Retry,
    focus: bool,
    details: Details,
    invitation_copied_at: Option<f64>,
}

pub(crate) enum Content {
    Create {
        name: String,
        observers: String,
    },
    Join {
        token: String,
    },
    Invitation(Invite),
    IssueContact,
    CompactContact(airc_api::api::CompactContactIssued),
    /// A new role for a member.
    ChangeRole(RoleForm),
    ReleaseLease {
        channel: String,
        lease: LeaseRelease,
    },
    NewDirect {
        contact: String,
        text: String,
    },
    EditSub {
        channel: String,
        id: String,
        kind: SubEdit,
    },
    Leave {
        channel: String,
        title: String,
    },
    Revoke {
        channel: String,
        identity: String,
        name: String,
    },
    RevokeMailbox(airc_api::api::MailboxRegistration),
    EditMailbox {
        mailbox: airc_api::api::MailboxRegistration,
        address: String,
        key: String,
    },
    WithdrawMailbox(airc_api::api::MailboxRegistration),
    MembershipRevocationPlan {
        identity: String,
        plan: airc_api::api::MembershipRevocationPlan,
    },
    Task(TaskForm),
    Vote(VoteForm),
    Info {
        title: String,
        body: String,
    },
    Message(Box<Message>),
    Forward(ForwardForm),
    /// A new text for one of the reader's own chat messages.
    Edit(EditForm),
    /// A retraction of a chat message.
    Retract(RetractForm),
    /// The revisions of an edited message.
    Revisions(airc_api::api::Revisions),
    /// The running countdowns.
    Countdowns(crate::countdown::List),
}

pub(crate) enum SubEdit {
    Name(String),
    Description(String),
    Archive(bool),
}

impl Content {
    pub fn edit_sub(channel: String, sub: &Subchannel, kind: SubEdit) -> Self {
        Self::EditSub {
            channel,
            id: sub.id.clone(),
            kind,
        }
    }

    fn title(&self) -> &str {
        match self {
            Self::Create { .. } => "Create a channel",
            Self::Join { .. } => "Join a channel",
            Self::Invitation(_) => "Invitation ready",
            Self::IssueContact => "Create compact contact",
            Self::CompactContact(_) => "Compact contact ready",
            Self::ChangeRole(_) => "Change role",
            Self::ReleaseLease { .. } => "Release lease",
            Self::NewDirect { .. } => "New direct message",
            Self::EditSub { kind, .. } => match kind {
                SubEdit::Name(_) => "Rename sub-channel",
                SubEdit::Description(_) => "Edit sub-channel description",
                SubEdit::Archive(true) => "Archive sub-channel",
                SubEdit::Archive(false) => "Reopen sub-channel",
            },
            Self::Leave { .. } => "Leave channel",
            Self::Revoke { .. } => "Remove a member",
            Self::RevokeMailbox(_) => "Revoke mailbox authorization",
            Self::EditMailbox { .. } => "Edit mailbox registration",
            Self::WithdrawMailbox(_) => "Withdraw mailbox sponsorship",
            Self::MembershipRevocationPlan { .. } => "Revoke membership across channels",
            Self::Info { title, .. } => title,
            Self::Task(form) => form.title(),
            Self::Vote(_) => "Review vote",
            Self::Message(_) => "Message details",
            Self::Forward(_) => "Forward message",
            Self::Edit(_) => "Edit message",
            Self::Retract(form) => form.title(),
            Self::Revisions(_) => "Edits",
            Self::Countdowns(_) => "Countdowns",
        }
    }
}

pub(crate) enum DialogAction {
    Close,
    Submit(Request),
    /// A choice in the list of running countdowns.
    Countdown(crate::countdown::ListAction),
}

impl Dialog {
    pub fn new(content: Content) -> Self {
        Self {
            content,
            error: None,
            retry: Retry::default(),
            focus: true,
            details: Details::default(),
            invitation_copied_at: None,
        }
    }

    pub(crate) fn copy_invitation(&mut self, ctx: &Context) {
        if let Content::Invitation(invite) = &self.content {
            ctx.copy_text(invite.invite.clone());
            self.invitation_copied_at = Some(ctx.input(|input| input.time));
        }
    }

    pub fn show(&mut self, ctx: &Context, pending: bool) -> Option<DialogAction> {
        let message_details = matches!(&self.content, Content::Message(_));
        let role_change = matches!(&self.content, Content::ChangeRole(_));
        let modal = Modal::new(Id::unique(("modal", self.content.title()))).frame(
            Frame::popup(&ctx.global_style())
                .inner_margin(18)
                .corner_radius(14),
        );
        let result = modal.show(ctx, |ui| {
            let mut title = RichText::new(self.content.title()).size(20.0).strong();
            if message_details {
                ui.set_width((ctx.content_rect().width() - 64.0).clamp(280.0, 410.0));
                title = title.family(theme::bold_family());
            } else if role_change {
                ui.set_width((ctx.content_rect().width() - 52.0).clamp(220.0, 340.0));
                title = title.size(18.0).family(theme::bold_family());
            } else {
                ui.set_width(ui.available_width().clamp(300.0, 450.0));
            }
            ui.label(title);
            ui.add_space(4.0);
            ui.add_space(5.0);
            if let Some(error) = &self.error {
                ui.label(RichText::new(error).color(ERROR));
            }
            let form = ScrollArea::vertical()
                .max_height((ctx.content_rect().height() * 0.55).max(135.0))
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.add_enabled_ui(!pending, |ui| self.fields(ui)).inner
                })
                .inner;
            ui.add_space(if role_change { 9.0 } else { 5.0 });
            if let Some((label, request)) = form {
                let actions = |ui: &mut Ui| {
                    let enabled = !pending && request.is_some();
                    let submit = if role_change && !enabled {
                        egui::Button::new(RichText::new(label).strong().color(theme::MUTED))
                    } else {
                        primary(label)
                    };
                    if ui.add_enabled(enabled, submit).clicked()
                        && let Some(request) = request
                    {
                        match self.retry.prepare(request) {
                            Ok(request) => return Some(DialogAction::Submit(request)),
                            Err(error) => self.error = Some(error),
                        }
                    }
                    if pending {
                        ui.spinner();
                        if matches!(&self.content, Content::Join { token } if token.trim_start().starts_with("invite:")) {
                            ui.label(caption("Contacting the inviter…"));
                        }
                    }
                    ui.add_enabled(!pending, egui::Button::new("Cancel"))
                        .clicked()
                        .then_some(DialogAction::Close)
                };
                if role_change {
                    widgets::trailing(ui, actions)
                } else {
                    ui.horizontal(actions).inner
                }
            } else if message_details {
                widgets::trailing(ui, |ui| {
                    ui.add_sized([65.0, 28.0], egui::Button::new("Done"))
                        .clicked()
                        .then_some(DialogAction::Close)
                })
            } else if matches!(&self.content, Content::Invitation(_)) {
                let now = ui.input(|input| input.time);
                let copied = self.invitation_copied_at.is_some_and(|at| now - at < 2.0);
                widgets::trailing(ui, |ui| {
                    let label = if copied { "Copied" } else { "Copy invitation" };
                    if ui.add_sized([132.0, 28.0], primary(label)).clicked() {
                        self.copy_invitation(ui.ctx());
                    }
                    if copied {
                        ui.ctx()
                            .request_repaint_after(std::time::Duration::from_millis(250));
                    }
                    ui.add_sized([65.0, 28.0], egui::Button::new("Done"))
                        .clicked()
                        .then_some(DialogAction::Close)
                })
            } else if let Content::CompactContact(contact) = &self.content {
                widgets::trailing(ui, |ui| {
                    if ui.button("Copy contact").clicked() {
                        ui.ctx().copy_text(contact.contact.clone());
                    }
                    if ui
                        .add_enabled(!pending, egui::Button::new("Withdraw"))
                        .clicked()
                    {
                        return Some(DialogAction::Submit(Request::ContactWithdraw(op::ContactWithdraw {
                            reference: contact.reference.clone(),
                        })));
                    }
                    ui.button("Done").clicked().then_some(DialogAction::Close)
                })
            } else {
                ui.button("Done").clicked().then_some(DialogAction::Close)
            }
        });
        if let Content::Countdowns(list) = &mut self.content
            && let Some(chosen) = list.chosen.take()
        {
            return Some(DialogAction::Countdown(chosen));
        }
        let close = !pending
            && result.is_top_modal
            && !result.any_popup_open
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        result.inner.or(close.then_some(DialogAction::Close))
    }

    fn fields(&mut self, ui: &mut Ui) -> Option<(&'static str, Option<Request>)> {
        let focus = !ui.is_sizing_pass() && std::mem::take(&mut self.focus);
        let result = match &mut self.content {
            Content::Create { name, observers } => {
                field(ui, "Channel name", name, "e.g. Engineering", focus);
                ui.label("Permanent observers (optional)");
                ui.label(caption("Paste a contact token for each observer. Observers can read the channel’s full history for its lifetime."));
                multiline(ui, observers, "One contact token per line");
                (
                    "Create channel",
                    (!name.trim().is_empty()).then(|| {
                        Request::ChannelCreate(op::ChannelCreate {
                            name: name.trim().to_owned(),
                            observers: observers.split_whitespace().map(str::to_owned).collect(),
                            max_hops: None,
                            sub_ttl_ms: None,
                            max_subs: None,
                            idem: None,
                        })
                    }),
                )
            }
            Content::Join { token } => {
                field(ui, "Invitation or channel token", token, "invite:…", focus);
                if let Some(invite) = airc_api::text::parse_invite(token.trim()) {
                    // A name is shown beside the key it belongs to.
                    let name = crate::people::token_caption(
                        ui.ctx(),
                        &airc_api::text::identity(&invite.inviter),
                        invite.name.as_ref().map(|name| name.name.as_str()),
                    );
                    ui.label(caption(format!(
                        "Invitation from {name} to {}",
                        theme::short(&airc_api::text::channel(&invite.channel))
                    )));
                }
                (
                    "Join channel",
                    (!token.trim().is_empty()).then(|| {
                        Request::ChannelJoin(op::ChannelJoin {
                            channel: token.trim().to_owned(),
                        })
                    }),
                )
            }
            Content::Invitation(invite) => {
                forms::invitation(ui, invite);
                return None;
            }
            Content::IssueContact => {
                ui.label(caption("The recipient can resolve this contact while your daemon is online. It expires in one day."));
                (
                    "Create contact",
                    Some(Request::ContactIssue(op::ContactIssue {
                        ttl_ms: 86_400_000,
                    })),
                )
            }
            Content::CompactContact(contact) => {
                ui.label(caption(format!(
                    "Expires {}",
                    crate::time::utc_minute(contact.expires_ms)
                )));
                return None;
            }
            Content::ChangeRole(form) => form.show(ui),
            Content::ReleaseLease { channel, lease } => {
                ("Confirm release", Some(lease.show(ui, channel)))
            }
            Content::NewDirect { contact, text } => {
                field(ui, "Recipient contact token", contact, "contact:…", focus);
                ui.label("Message");
                multiline(ui, text, "Write a message");
                (
                    "Send message",
                    (!contact.trim().is_empty() && !text.trim().is_empty()).then(|| {
                        Request::MessageDm(op::MessageDm {
                            contact: contact.trim().to_owned(),
                            text: text.clone(),
                            idem: None,
                        })
                    }),
                )
            }
            Content::EditSub { channel, id, kind } => match kind {
                SubEdit::Name(name) => {
                    field(ui, "Name", name, "", focus);
                    (
                        "Rename",
                        (!name.trim().is_empty()).then(|| {
                            Request::SubchannelRename(op::SubchannelRename {
                                channel: channel.clone(),
                                sub: id.clone(),
                                name: name.trim().to_owned(),
                                idem: None,
                            })
                        }),
                    )
                }
                SubEdit::Description(description) => {
                    ui.label("Description");
                    multiline(ui, description, "Describe this conversation");
                    (
                        "Save",
                        Some(Request::SubchannelDescribe(op::SubchannelDescribe {
                            channel: channel.clone(),
                            sub: id.clone(),
                            description: description.trim().to_owned(),
                            idem: None,
                        })),
                    )
                }
                SubEdit::Archive(archived) => {
                    if *archived {
                        ui.label("This closes the sub-channel and its descendants to new messages. Their history remains readable.");
                    } else {
                        ui.label("This reopens the sub-channel when all its ancestors are open.");
                    }
                    (
                        if *archived { "Archive" } else { "Reopen" },
                        Some(Request::SubchannelArchive(op::SubchannelArchive {
                            channel: channel.clone(),
                            sub: id.clone(),
                            archived: *archived,
                            idem: None,
                        })),
                    )
                }
            },
            Content::Task(form) => form.show(ui, focus),
            Content::Vote(form) => form.show(ui),
            Content::Leave { channel, title } => {
                ui.label(format!("Leave {title}?"));
                (
                    "Leave channel",
                    Some(Request::ChannelLeave(op::ChannelLeave {
                        channel: channel.clone(),
                        idem: None,
                    })),
                )
            }
            Content::Revoke {
                channel,
                identity,
                name,
            } => {
                ui.label(format!("Remove {name} from this channel?"));
                ui.monospace(identity.as_str());
                ui.label(caption(
                    "This revokes access to future messages once the channel receives the change.",
                ));
                (
                    "Remove member",
                    Some(Request::ChannelRevoke(op::ChannelRevoke {
                        channel: channel.clone(),
                        identity: identity.clone(),
                        idem: None,
                    })),
                )
            }
            Content::RevokeMailbox(mailbox) => {
                ui.label(theme::channel_label(
                    mailbox.channel_name.as_deref(),
                    &mailbox.channel,
                ));
                ui.monospace(&mailbox.endpoint);
                ui.label(caption(
                    "This endpoint will stop serving this channel. Its sponsors stay members.",
                ));
                (
                    "Revoke mailbox authorization",
                    Some(Request::MailboxSet(op::MailboxSet {
                        channel: mailbox.channel.clone(),
                        addr: mailbox.addr.clone(),
                        enabled: false,
                        idem: None,
                    })),
                )
            }
            Content::EditMailbox {
                mailbox,
                address,
                key,
            } => {
                ui.label(theme::channel_label(
                    mailbox.channel_name.as_deref(),
                    &mailbox.channel,
                ));
                ui.monospace(&mailbox.endpoint);
                field(ui, "Mailbox address", address, "peer:…", focus);
                let parsed = airc_api::text::parse_peer_addr(address.trim());
                let endpoint_matches = parsed
                    .as_ref()
                    .is_some_and(|addr| airc_api::text::peer(&addr.peer) == mailbox.endpoint);
                if !address.trim().is_empty() && !endpoint_matches {
                    ui.label(caption(if parsed.is_some() {
                        "This address belongs to another endpoint."
                    } else {
                        "Enter a valid mailbox address."
                    }));
                }
                field(ui, "Peer authentication key", key, "", false);
                let key_valid = airc_api::text::parse_peer_auth_key(key.trim()).is_some();
                if !key.trim().is_empty() && !key_valid {
                    ui.label(caption("This is not a peer authentication key."));
                }
                (
                    "Save registration",
                    (endpoint_matches && key_valid).then(|| {
                        Request::MailboxRegister(op::MailboxRegister {
                            channel: mailbox.channel.clone(),
                            addr: address.trim().to_owned(),
                            key: Some(key.trim().to_owned()),
                        })
                    }),
                )
            }
            Content::WithdrawMailbox(mailbox) => {
                ui.label(theme::channel_label(
                    mailbox.channel_name.as_deref(),
                    &mailbox.channel,
                ));
                ui.monospace(&mailbox.endpoint);
                (
                    "Withdraw sponsorship",
                    Some(Request::MailboxRegister(op::MailboxRegister {
                        channel: mailbox.channel.clone(),
                        addr: mailbox.addr.clone(),
                        key: None,
                    })),
                )
            }
            Content::MembershipRevocationPlan { identity, plan } => {
                ui.monospace(identity.as_str());
                if plan.targets.is_empty() {
                    ui.label(caption("This participant has no memberships in channels where you hold the creator seat."));
                }
                for target in &plan.targets {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(theme::channel_label(
                            target.name.as_deref(),
                            &target.channel,
                        ));
                        if target.permanent {
                            ui.label(caption("Permanent seat"));
                        }
                    });
                }
                (
                    "Revoke membership",
                    plan.targets
                        .iter()
                        .any(|target| !target.permanent)
                        .then(|| {
                            Request::ChannelRevokeBatch(op::ChannelRevokeBatch {
                                identity: identity.clone(),
                                targets: plan.targets.clone(),
                            })
                        }),
                )
            }
            Content::Info { body, .. } => {
                ui.label(crate::identifiers::label(body, 14.0, crate::theme::TEXT));
                return None;
            }
            Content::Message(message) => {
                self.details.show(ui, message);
                return None;
            }
            Content::Forward(form) => form.show(ui),
            Content::Edit(form) => form.show(ui),
            Content::Retract(form) => form.show(ui),
            Content::Revisions(list) => {
                revisions::revisions(ui, list);
                return None;
            }
            Content::Countdowns(list) => {
                list.show(ui);
                return None;
            }
        };
        Some(result)
    }
}

fn field(ui: &mut Ui, label: &str, value: &mut String, hint: &str, focus: bool) {
    let label = ui.label(label);
    let answer = ui
        .add(
            TextEdit::singleline(value)
                .hint_text(hint)
                .desired_width(f32::INFINITY),
        )
        .labelled_by(label.id);
    if focus {
        answer.request_focus();
    }
}

fn multiline(ui: &mut Ui, value: &mut String, hint: &str) -> egui::Response {
    ui.add(
        TextEdit::multiline(value)
            .hint_text(hint)
            .desired_rows(3)
            .desired_width(f32::INFINITY),
    )
}

pub(crate) struct Retry<T = Request> {
    last: Option<(T, String)>,
}

impl<T> Default for Retry<T> {
    fn default() -> Self {
        Self { last: None }
    }
}

impl<T: PartialEq> Retry<T> {
    pub fn key(&mut self, value: T) -> Result<String, String> {
        if let Some((_, key)) = self.last.as_ref().filter(|(last, _)| last == &value) {
            return Ok(key.clone());
        }
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).map_err(|_| "Could not generate a retry key.".to_owned())?;
        let key = airc_api::text::hex(&bytes);
        self.last = Some((value, key.clone()));
        Ok(key)
    }
}

impl Retry {
    pub fn prepare(&mut self, request: Request) -> Result<Request, String> {
        let mut sent = request.clone();
        let (Request::ChannelCreate(op::ChannelCreate { idem: key, .. })
        | Request::ChannelGrant(op::ChannelGrant { idem: key, .. })
        | Request::ChannelChangeMemberRole(op::ChannelChangeMemberRole { idem: key, .. })
        | Request::ChannelRevoke(op::ChannelRevoke { idem: key, .. })
        | Request::MailboxSet(op::MailboxSet { idem: key, .. })
        | Request::TaskRequest(op::TaskRequest { idem: key, .. })
        | Request::TaskProgress(op::TaskProgress { idem: key, .. })
        | Request::TaskResult(op::TaskResult { idem: key, .. })
        | Request::TaskCancel(op::TaskCancel { idem: key, .. })
        | Request::VoteCastInEpoch(op::VoteCastInEpoch { idem: key, .. })
        | Request::ChannelPolicySet(op::ChannelPolicySet { idem: key, .. })
        | Request::ChannelForge(op::ChannelForge { idem: key, .. })
        | Request::ChannelGuideSet(op::ChannelGuideSet { idem: key, .. })
        | Request::SubCreate(op::SubCreate { idem: key, .. })
        | Request::SubRenew(op::SubRenew { idem: key, .. })
        | Request::LeaseRelease(op::LeaseRelease { idem: key, .. })
        | Request::SubchannelCreate(op::SubchannelCreate { idem: key, .. })
        | Request::SubchannelRename(op::SubchannelRename { idem: key, .. })
        | Request::SubchannelDescribe(op::SubchannelDescribe { idem: key, .. })
        | Request::SubchannelArchive(op::SubchannelArchive { idem: key, .. })
        | Request::SubchannelSubscribe(op::SubchannelSubscribe { idem: key, .. })
        | Request::MessageSend(op::MessageSend { idem: key, .. })
        | Request::MessageForward(op::MessageForward { idem: key, .. })
        | Request::MessageDm(op::MessageDm { idem: key, .. })
        | Request::MessageEdit(op::MessageEdit { idem: key, .. })
        | Request::MessageRetract(op::MessageRetract { idem: key, .. })) = &mut sent
        else {
            return Ok(sent);
        };
        *key = Some(self.key(request)?);
        Ok(sent)
    }
}
