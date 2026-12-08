use airc_daemon::api::{Invite, Message, Request, Subchannel};
use egui::{Context, Frame, Id, Modal, RichText, ScrollArea, TextEdit, Ui};

use crate::daemon::Stream;
use crate::message::Details;
use crate::theme::{self, ERROR, caption, primary};
use crate::widgets;

mod administration;
mod forms;
pub(crate) use administration::{GrantForm, LeaseRelease};
pub(crate) use forms::{ForwardForm, InviteForm, SubscriptionForm};

pub(crate) struct Dialog {
    pub content: Content,
    pub error: Option<String>,
    retry: Retry,
    focus: bool,
    details: Details,
}

pub(crate) enum Content {
    Create {
        name: String,
        observers: String,
    },
    Join {
        token: String,
    },
    Invite(InviteForm),
    Invitation(Invite),
    Grant(GrantForm),
    RequestKeys {
        channel: String,
    },
    ReleaseLease {
        channel: String,
        lease: LeaseRelease,
    },
    NewDirect {
        contact: String,
        text: String,
    },
    CreateSub {
        stream: Stream,
        name: String,
        description: String,
    },
    EditSub {
        channel: String,
        id: String,
        kind: SubEdit,
    },
    Subscriptions(SubscriptionForm),
    Leave {
        channel: String,
        title: String,
    },
    Revoke {
        channel: String,
        identity: String,
        name: String,
    },
    Info {
        title: String,
        body: String,
    },
    Message(Message),
    Forward(ForwardForm),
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
            Self::Invite(_) => "Invite participants",
            Self::Invitation(_) => "Invitation ready",
            Self::Grant(form) => form.title(),
            Self::RequestKeys { .. } => "Request channel keys",
            Self::ReleaseLease { .. } => "Release lease",
            Self::NewDirect { .. } => "New direct message",
            Self::CreateSub { .. } => "Create a sub-channel",
            Self::EditSub { kind, .. } => match kind {
                SubEdit::Name(_) => "Rename sub-channel",
                SubEdit::Description(_) => "Edit sub-channel description",
                SubEdit::Archive(true) => "Archive sub-channel",
                SubEdit::Archive(false) => "Reopen sub-channel",
            },
            Self::Subscriptions(_) => "Follow sub-channels",
            Self::Leave { .. } => "Leave channel",
            Self::Revoke { .. } => "Remove a member",
            Self::Info { title, .. } => title,
            Self::Message(_) => "Message details",
            Self::Forward(_) => "Forward message",
        }
    }
}

pub(crate) enum DialogAction {
    Close,
    Submit(Request),
}

impl Dialog {
    pub fn new(content: Content) -> Self {
        Self {
            content,
            error: None,
            retry: Retry::default(),
            focus: true,
            details: Details::default(),
        }
    }

    pub fn show(&mut self, ctx: &Context, pending: bool) -> Option<DialogAction> {
        let message_details = matches!(&self.content, Content::Message(_));
        let role_change = matches!(&self.content, Content::Grant(form) if form.is_role_change());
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
            } else if let Content::Invitation(invite) = &self.content {
                let id = egui::Id::unique("invitation-copied");
                let now = ui.input(|input| input.time);
                let copied = ui
                    .data(|data| data.get_temp::<f64>(id))
                    .is_some_and(|at| now - at < 2.0);
                widgets::trailing(ui, |ui| {
                    let label = if copied { "Copied" } else { "Copy invitation" };
                    if ui.add_sized([132.0, 28.0], primary(label)).clicked() {
                        ui.ctx().copy_text(invite.invite.clone());
                        ui.data_mut(|data| data.insert_temp(id, now));
                    }
                    if copied {
                        ui.ctx()
                            .request_repaint_after(std::time::Duration::from_millis(250));
                    }
                    ui.add_sized([65.0, 28.0], egui::Button::new("Done"))
                        .clicked()
                        .then_some(DialogAction::Close)
                })
            } else {
                ui.button("Done").clicked().then_some(DialogAction::Close)
            }
        });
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
                    (!name.trim().is_empty()).then(|| Request::ChannelCreate {
                        name: name.trim().to_owned(),
                        observers: observers.split_whitespace().map(str::to_owned).collect(),
                        max_hops: None,
                        sub_ttl_ms: None,
                        max_subs: None,
                        idem: None,
                    }),
                )
            }
            Content::Join { token } => {
                field(ui, "Invitation or channel token", token, "invite:…", focus);
                (
                    "Join channel",
                    (!token.trim().is_empty()).then(|| Request::ChannelJoin {
                        channel: token.trim().to_owned(),
                    }),
                )
            }
            Content::Invite(form) => form.show(ui),
            Content::Invitation(invite) => {
                forms::invitation(ui, invite);
                return None;
            }
            Content::Grant(form) => form.show(ui, focus),
            Content::RequestKeys { channel } => {
                ui.label(
                    "Ask the channel’s operators and admins to resend the keys you can access.",
                );
                (
                    "Send request",
                    Some(Request::ChannelRequestKeys {
                        channel: channel.clone(),
                    }),
                )
            }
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
                        Request::MessageDm {
                            contact: contact.trim().to_owned(),
                            text: text.clone(),
                            idem: None,
                        }
                    }),
                )
            }
            Content::CreateSub {
                stream,
                name,
                description,
            } => {
                field(ui, "Name", name, "e.g. build", focus);
                ui.label(caption(
                    "Use lowercase letters, digits, hyphens and underscores.",
                ));
                ui.label("Description (optional)");
                multiline(ui, description, "Describe this conversation");
                (
                    "Create sub-channel",
                    (!name.trim().is_empty()).then(|| Request::SubchannelCreate {
                        channel: stream.channel.clone(),
                        parent: stream.sub.clone(),
                        name: name.trim().to_owned(),
                        description: description.trim().to_owned(),
                        idem: None,
                    }),
                )
            }
            Content::EditSub { channel, id, kind } => match kind {
                SubEdit::Name(name) => {
                    field(ui, "Name", name, "", focus);
                    (
                        "Rename",
                        (!name.trim().is_empty()).then(|| Request::SubchannelRename {
                            channel: channel.clone(),
                            sub: id.clone(),
                            name: name.trim().to_owned(),
                            idem: None,
                        }),
                    )
                }
                SubEdit::Description(description) => {
                    ui.label("Description");
                    multiline(ui, description, "Describe this conversation");
                    (
                        "Save",
                        Some(Request::SubchannelDescribe {
                            channel: channel.clone(),
                            sub: id.clone(),
                            description: description.trim().to_owned(),
                            idem: None,
                        }),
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
                        Some(Request::SubchannelArchive {
                            channel: channel.clone(),
                            sub: id.clone(),
                            archived: *archived,
                            idem: None,
                        }),
                    )
                }
            },
            Content::Subscriptions(form) => form.show(ui, &mut self.error),
            Content::Leave { channel, title } => {
                ui.label(format!("Leave {title}?"));
                (
                    "Leave channel",
                    Some(Request::ChannelLeave {
                        channel: channel.clone(),
                        idem: None,
                    }),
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
                    Some(Request::ChannelRevoke {
                        channel: channel.clone(),
                        identity: identity.clone(),
                        idem: None,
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
        };
        Some(result)
    }
}

/// A settings row whose title, as well as its control, shows `hover` when
/// the pointer rests on it. The row draws its title itself, in a column of
/// the width given here.
fn titled(ui: &mut Ui, hover: &str, row: impl FnOnce(&mut Ui, &str)) {
    const TITLE: f32 = 91.0;
    let top = ui.cursor().min;
    row(ui, hover);
    let title = egui::Rect::from_min_max(top, egui::pos2(top.x + TITLE, ui.cursor().top()));
    ui.interact(
        title,
        ui.scope_id().with(("title", hover)),
        egui::Sense::hover(),
    )
    .on_hover_text(hover);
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
        let key = airc_daemon::text::hex(&bytes);
        self.last = Some((value, key.clone()));
        Ok(key)
    }
}

impl Retry {
    pub fn prepare(&mut self, request: Request) -> Result<Request, String> {
        let mut sent = request.clone();
        let key = match &mut sent {
            Request::ChannelCreate { idem, .. }
            | Request::ChannelGrant { idem, .. }
            | Request::ChannelChangeMemberRole { idem, .. }
            | Request::ChannelRevoke { idem, .. }
            | Request::LeaseRelease { idem, .. }
            | Request::SubchannelCreate { idem, .. }
            | Request::SubchannelRename { idem, .. }
            | Request::SubchannelDescribe { idem, .. }
            | Request::SubchannelArchive { idem, .. }
            | Request::SubchannelSubscribe { idem, .. }
            | Request::MessageSend { idem, .. }
            | Request::MessageForward { idem, .. }
            | Request::MessageDm { idem, .. } => idem,
            _ => return Ok(sent),
        };
        *key = Some(self.key(request)?);
        Ok(sent)
    }
}
