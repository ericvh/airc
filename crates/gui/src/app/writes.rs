//! Queued writes and what their results do: drafts cleared, panes told,
//! conversations selected, and the views that changed read again.

use airc_api::api::{IntroductionStarted, Operation, Request};

use crate::attachment::Destination;
use crate::daemon::{Query, Stream, WriteResult};
use crate::dialog::Content;
use crate::settings_window::{IGNORES_REQUIRE_UPGRADE, SettingsWindow};

use super::{Chat, error_text};

/// The write in flight, and what its result is for.
pub(super) enum PendingWrite {
    Introduction,
    Send(Destination),
    /// The message of a countdown: where it was written from, when the
    /// countdown ends in Unix milliseconds, and its text.
    Countdown(Destination, u64, String),
    Reaction,
    /// A choice to watch a thread or to stop.
    Watch,
    /// A message marked unread.
    Unread,
    /// A message saved for later, or taken off the list.
    Later,
    /// A local ignore changed, optionally from the received countdown list.
    Ignore(Option<crate::countdown::Countdown>),
    Mutes {
        serial: u64,
        import: bool,
    },
    Dialog,
    CancelJoin,
    Direct(String),
    /// A peer address added; true when it retries a saved peer.
    DirectPeer(bool),
    MailboxRegistration,
    MailboxRetry,
    Profile,
    /// A pending entry written again in the successor.
    Resend,
    /// An edit or a retraction of a chat message.
    Revise,
    /// Submission of a signed archive or deletion proof.
    Lifecycle(u64),
    /// A change from the channel window.
    Channel(crate::channel_window::Write),
}

impl Chat {
    pub(super) fn begin_write(&mut self, request: Request, target: PendingWrite) {
        self.begin_operation(Query::Write(request), target);
    }

    pub(super) fn begin_operation(&mut self, query: Query, target: PendingWrite) {
        if self.app.pending_write.is_none() && self.enqueue(query) {
            self.app.pending_write = Some(target);
        }
    }

    pub(super) fn finish_write(&mut self, result: Result<WriteResult, airc_api::client::Error>) {
        let Some(target) = self.app.pending_write.take() else {
            return;
        };
        if matches!(target, PendingWrite::Introduction) {
            match result {
                Ok(value) => {
                    match value {
                        WriteResult::IntroductionStarted(IntroductionStarted {
                            existing_until_ms: Some(until),
                        }) => self.app.introductions.repeated(until),
                        WriteResult::Introduction(value) => {
                            self.app.introductions.finished(Some(value));
                        }
                        _ => self.app.introductions.finished(None),
                    }
                    self.workspace_poll.invalidate();
                }
                Err(error) if self.app.introductions.open => {
                    self.app.introductions.failed(error_text(&error));
                }
                Err(error) => self.app.note = Some((error_text(&error), true)),
            }
            return;
        }
        let (target, countdown) = match target {
            PendingWrite::Countdown(destination, at_ms, text) => {
                (PendingWrite::Send(destination), Some((at_ms, text)))
            }
            target => (target, None),
        };
        if let PendingWrite::Send(destination) = target {
            match result {
                Ok(result) => {
                    if let (Some((at_ms, text)), WriteResult::Written(written)) =
                        (countdown, &result)
                    {
                        let kept = self.keep_countdown(crate::countdown::Countdown {
                            at_ms,
                            text,
                            channel: Some(written.channel.clone()),
                            message: Some(written.id.clone()),
                        });
                        if let Err(error) = kept {
                            self.app.note = Some((error, true));
                        }
                    }
                    self.finish_send(destination);
                }
                Err(error) => {
                    self.app.drafts.entry(destination).or_default().error =
                        Some(error_text(&error));
                }
            }
            return;
        }
        if let PendingWrite::DirectPeer(retry) = target {
            self.workspace_poll.invalidate();
            if let Some(window) = &mut self.app.settings {
                let pane = window.daemon();
                let result = result.map(|_| ()).map_err(|error| error_text(&error));
                if retry {
                    pane.peer_retried(result);
                } else {
                    pane.peer_added(result);
                }
            } else if let Err(error) = result {
                self.app.note = Some((error_text(&error), true));
            }
            return;
        }
        if matches!(target, PendingWrite::MailboxRetry) {
            let result = result.map(|_| ()).map_err(|error| error_text(&error));
            if let Some(window) = &mut self.app.settings {
                window.daemon().mailbox_retried(result);
            } else if let Err(error) = result {
                self.app.note = Some((error, true));
            }
            return;
        }
        if let PendingWrite::Channel(write) = target {
            self.finish_channel_write(write, result);
            return;
        }
        if matches!(target, PendingWrite::Profile) {
            match result {
                Ok(WriteResult::Profile(state)) => {
                    if let Some(form) = self.app.settings.as_mut().and_then(SettingsWindow::account)
                    {
                        form.saved(&state);
                    }
                    if let Some(workspace) = &mut self.app.workspace {
                        workspace.profile = state;
                    }
                    self.refresh_own_face();
                    self.group_poll.invalidate();
                    self.workspace_poll.invalidate();
                }
                Ok(_) => {}
                Err(error) => {
                    if let Some(form) = self.app.settings.as_mut().and_then(SettingsWindow::account)
                    {
                        form.error = Some(error_text(&error));
                    } else {
                        self.app.note = Some((error_text(&error), true));
                    }
                }
            }
            return;
        }
        if let PendingWrite::Ignore(countdown) = target {
            match result {
                Ok(WriteResult::Ignores(ignores)) => {
                    self.refresh_history_filters();
                    self.app.ignores = Some(Ok(ignores));
                    self.ignores_poll.invalidate();
                    self.workspace_poll.invalidate();
                    self.activity_poll.invalidate();
                    self.alerts_poll.invalidate();
                    self.later_poll.invalidate();
                    if let Some(countdown) = countdown {
                        self.countdowns.cancel(&countdown);
                        self.list_countdowns();
                    }
                }
                Err(error) if error.unknown_operation(Operation::IgnoreSet.as_str()) => {
                    self.ignore_failed(IGNORES_REQUIRE_UPGRADE.into());
                }
                Err(error) => self.ignore_failed(error_text(&error)),
                Ok(_) => {
                    self.ignore_failed("The daemon returned an unexpected ignore result".into())
                }
            }
            return;
        }
        if matches!(
            target,
            PendingWrite::Reaction
                | PendingWrite::Watch
                | PendingWrite::Unread
                | PendingWrite::Later
                | PendingWrite::Resend
                | PendingWrite::CancelJoin
        ) {
            match result {
                Ok(_) => {
                    self.page_poll.invalidate();
                    self.thread_poll.invalidate();
                    if matches!(target, PendingWrite::Unread | PendingWrite::CancelJoin) {
                        self.workspace_poll.invalidate();
                    }
                    if matches!(target, PendingWrite::Later) {
                        self.later_poll.invalidate();
                    }
                    if matches!(target, PendingWrite::Resend) {
                        self.group_poll.invalidate();
                    }
                }
                Err(error) => self.app.note = Some((error_text(&error), true)),
            }
            return;
        }
        let result = match result {
            Ok(result) => result,
            Err(error) => {
                let joining = self
                    .app
                    .modal
                    .as_ref()
                    .is_some_and(|dialog| matches!(dialog.content, Content::Join { .. }));
                let error = if joining {
                    join_error(&error)
                } else {
                    revision_error(&error)
                }
                .unwrap_or_else(|| error_text(&error));
                if let Some(dialog) = &mut self.app.modal {
                    dialog.error = Some(error);
                } else if matches!(target, PendingWrite::Direct(_)) {
                    self.app.note = Some((error, true));
                }
                return;
            }
        };
        if let Some(Content::Task(form)) = self.app.modal.take().map(|dialog| dialog.content)
            && matches!(target, PendingWrite::Dialog)
            && let Some(source) = form.source
        {
            self.finish_send(source);
            return;
        }
        if matches!(target, PendingWrite::MailboxRegistration)
            && let Some(window) = &mut self.app.settings
        {
            window.daemon().refresh_mailboxes();
        }
        if matches!(target, PendingWrite::Revise) {
            self.thread_poll.invalidate();
            self.activity_poll.invalidate();
            // The edit or retraction may be of a countdown's message.
            for (channel, message) in self.countdowns.sent() {
                self.lookup(Query::Countdown(channel, message));
            }
        }
        match result {
            WriteResult::Channel(channel) => {
                if let PendingWrite::Direct(label) = target {
                    self.app.dm_labels.insert(channel.channel.clone(), label);
                }
                let stream = Stream::main(channel.channel.clone());
                if let Some(workspace) = &mut self.app.workspace {
                    if let Some(old) = workspace
                        .channels
                        .iter_mut()
                        .find(|old| old.channel == channel.channel)
                    {
                        *old = channel;
                    } else {
                        workspace.channels.push(channel);
                    }
                }
                self.select(stream);
            }
            WriteResult::Invite(invite) => {
                self.app.open(Content::Invitation(invite));
            }
            WriteResult::CompactContact(contact) => self.app.open(Content::CompactContact(contact)),
            WriteResult::Written(written) => {
                if let PendingWrite::Direct(label) = target {
                    let channel = written.channel;
                    self.app.dm_labels.insert(channel.clone(), label);
                    self.select(Stream::main(channel));
                }
            }
            WriteResult::MembershipRevocations(result) => {
                let body = result
                    .results
                    .into_iter()
                    .map(|item| {
                        format!(
                            "{}  {}",
                            item.channel,
                            item.reason.as_deref().unwrap_or("Revoked")
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                self.app.open(Content::Info {
                    title: "Membership revocation".into(),
                    body,
                });
            }
            WriteResult::Introduction(_)
            | WriteResult::IntroductionStarted(_)
            | WriteResult::Profile(_)
            | WriteResult::Ignores(_)
            | WriteResult::Updated => {}
        }
        self.workspace_poll.invalidate();
        self.page_poll.invalidate();
        self.group_poll.invalidate();
        self.detail_poll.invalidate();
    }

    /// Reports a write of the channel window to it, and reads again what
    /// the write changed.
    fn finish_channel_write(
        &mut self,
        write: crate::channel_window::Write,
        result: Result<WriteResult, airc_api::client::Error>,
    ) {
        use crate::channel_window::Write;
        if let Write::Guide { channel, .. } = &write
            && self
                .app
                .channel_window
                .as_ref()
                .is_none_or(|window| &window.stream().channel != channel)
        {
            return;
        }
        let result = match result {
            Ok(result) => result,
            Err(error) => {
                if matches!(write, Write::Guide { .. })
                    && matches!(&error, airc_api::client::Error::Api(error) if error.code == airc_api::api::code::UNKNOWN_IDENTITY)
                    && let Some(window) = &mut self.app.channel_window
                {
                    window.reset_guide();
                }
                let error = error_text(&error);
                match &mut self.app.channel_window {
                    Some(window) => window.failed(error),
                    None => self.app.note = Some((error, true)),
                }
                return;
            }
        };
        self.workspace_poll.invalidate();
        self.page_poll.invalidate();
        self.group_poll.invalidate();
        self.detail_poll.invalidate();
        match (write, result) {
            (Write::Invite(copy), WriteResult::Invite(invite)) => {
                if let Some(window) = &mut self.app.channel_window {
                    window.saved(None);
                }
                self.app.open(Content::Invitation(invite));
                if copy && let Some(dialog) = &mut self.app.modal {
                    dialog.copy_invitation(&self.ctx);
                }
            }
            (Write::Subchannel(channel), WriteResult::Written(written)) => {
                self.app.channel_window = None;
                self.select(Stream {
                    channel,
                    sub: Some(written.id),
                });
            }
            (Write::Saved(notice), _) => {
                if let Some(window) = &mut self.app.channel_window {
                    window.saved(Some(notice));
                }
            }
            (Write::Guide { notice, .. }, _) => {
                if let Some(window) = &mut self.app.channel_window {
                    window.reset_guide();
                    window.saved(Some(notice));
                }
            }
            _ => {
                if let Some(window) = &mut self.app.channel_window {
                    window.saved(None);
                }
            }
        }
    }

    fn ignore_failed(&mut self, error: String) {
        if !self
            .app
            .settings
            .as_mut()
            .is_some_and(|settings| settings.show_ignore_error(&error))
        {
            self.app.note = Some((error, true));
        }
    }

    fn finish_send(&mut self, destination: Destination) {
        self.app.drafts.insert(
            destination.clone(),
            super::Draft {
                saved_at: Some(std::time::Instant::now()),
                ..super::Draft::default()
            },
        );
        self.page_poll.invalidate();
        if let Some(root) = destination.reply_to {
            if let Some(thread) = &mut self.app.thread
                && thread.key.stream == destination.stream
                && thread.root.as_ref() == Some(&root)
            {
                thread.focus = true;
                self.thread_latest();
            } else {
                self.thread_poll.invalidate();
            }
        } else {
            if self.app.stream.as_ref() == Some(&destination.stream) {
                self.show_latest();
                self.app.focus_composer = true;
            }
            self.workspace_poll.invalidate();
            self.group_poll.invalidate();
            self.detail_poll.invalidate();
        }
    }
}

fn join_error(error: &airc_api::client::Error) -> Option<String> {
    let airc_api::client::Error::Api(error) = error else {
        return None;
    };
    let message = match error.code.as_str() {
        airc_api::api::code::INVITATION_EXPIRED => airc_api::api::JoinStage::Expired.message(),
        airc_api::api::code::COMPACT_EXCHANGE => {
            "The inviter did not complete the exchange. Check that their daemon is running and that you have a route to it."
        }
        airc_api::api::code::COMPACT_ROUTE => {
            "No route to the inviter is configured. Ask for an invitation with a reachable address."
        }
        airc_api::api::code::COMPACT_PENDING => "The daemon is still working on this invitation.",
        airc_api::api::code::COMPACT_REFUSED => {
            "The inviter refused this invitation. Ask them for a new one."
        }
        airc_api::api::code::PEER_AUTH_FAILED => {
            "The inviter could not prove the expected key. Confirm the invitation with the issuer."
        }
        _ => return None,
    };
    Some(message.to_owned())
}

/// The words for a refused edit or retraction.
fn revision_error(error: &airc_api::client::Error) -> Option<String> {
    let airc_api::client::Error::Api(error) = error else {
        return None;
    };
    match error.code.as_str() {
        airc_api::api::code::NOT_EDITABLE => Some(
            "This message cannot be edited: you are not its author, it is more than 5 \
             minutes old, it was retracted, or the channel policy denies edits."
                .to_owned(),
        ),
        airc_api::api::code::NOT_RETRACTABLE => Some(
            "You cannot retract this message: only its author, an admin, or an operator \
             the channel policy permits can, and no admin retracts another admin's."
                .to_owned(),
        ),
        _ => None,
    }
}
