//! Composer submissions: a draft sent as a message, with the members it
//! mentions, or as an image attachment, a draft run as a slash command,
//! and images staged from the file chooser.

use airc_api::api::{Request, StatusText, op};

use crate::attachment::{self, Destination};
use crate::commands::Command;
use crate::composer;
use crate::countdown::{self, Countdown};
use crate::daemon::Query;
use crate::dialog::{Content, TaskForm};
use crate::finder::FinderAction;
use crate::picker::Pending;
use crate::settings_window::Pane;
use crate::slash::{self, Run, Slash};

use super::actions::Action;
use super::writes::PendingWrite;
use super::{Chat, Picked};

/// The exact write of a countdown whose answer the composer still needs.
pub(super) struct CountdownSend {
    draft: String,
    request: Request,
    start: countdown::Start,
}

impl CountdownSend {
    fn pending(&self, destination: Destination) -> PendingWrite {
        PendingWrite::Countdown(destination, self.start.at_ms, self.start.text.clone())
    }
}

const COUNTDOWN_ATTACHMENT: &str = "A countdown for other members takes no attachment.";

impl Chat {
    pub(super) fn compose(&mut self, destination: Destination, action: composer::Action) {
        if !self.app.can_write() || self.app.pending_write.is_some() {
            return;
        }
        let task_channel = self.app.is_group()
            && destination.stream.sub.is_none()
            && destination.reply_to.is_none()
            && self.app.stream.as_ref() == Some(&destination.stream);
        let people = if matches!(action, composer::Action::NewTask) {
            self.app.task_people()
        } else {
            self.app.people()
        };
        let group = self.app.group.as_ref();
        // A message written in a source channel goes to its successor.
        let routed = self
            .app
            .send_channel(&destination.stream.channel)
            .map(|channel| route(&destination, channel));
        let Some(draft) = self.app.drafts.get_mut(&destination) else {
            return;
        };
        if draft.loading_image {
            return;
        }
        match action {
            composer::Action::NewTask => {
                if task_channel
                    && draft.image.is_none()
                    && let Some(Ok(target)) = routed
                {
                    let form = TaskForm::from_draft(
                        target.stream.channel,
                        people,
                        destination,
                        draft.text.clone(),
                    );
                    self.app.open(Content::Task(form));
                }
            }
            composer::Action::PickFile => {
                draft.focus = true;
                if self.picking.is_none()
                    && let Some(pending) = Pending::file(&self.ctx)
                {
                    draft.loading_image = true;
                    self.picking = Some((Picked::Attachment(destination), pending));
                }
            }
            composer::Action::Send => {
                draft.error = None;
                draft.saved_at = None;
                if let Some(send) = &draft.countdown_send
                    && send.draft == draft.text
                {
                    if draft.image.is_some() {
                        draft.error = Some(COUNTDOWN_ATTACHMENT.to_owned());
                        return;
                    }
                    // A lost answer may follow a successful write. Reuse the
                    // original end time, recipients, destination, and retry key.
                    let request = send.request.clone();
                    let pending = send.pending(destination);
                    self.begin_write(request, pending);
                    return;
                }
                draft.countdown_send = None;
                let mut countdown = None;
                let (text, countdown_mentions) = match slash::read(&draft.text) {
                    slash::Draft::Text(text) => (text.to_owned(), None),
                    slash::Draft::Refused(reason) => {
                        draft.error = Some(reason);
                        return;
                    }
                    slash::Draft::Run(slash, "") if slash.run == Run::Countdown => {
                        draft.text.clear();
                        self.list_countdowns();
                        return;
                    }
                    slash::Draft::Run(slash, argument) if slash.run == Run::Countdown => {
                        let start = match countdown::parse(argument, &jiff::ZonedDateTime::now()) {
                            Ok(start) => start,
                            Err(reason) => {
                                draft.error = Some(reason);
                                return;
                            }
                        };
                        let mentions = if countdown::addresses_channel(&start.text) {
                            group
                                .into_iter()
                                .flat_map(|group| &group.members)
                                .filter(|member| !member.me)
                                .map(|member| member.identity.clone())
                                .collect()
                        } else {
                            crate::mention::mentioned(
                                &start.text,
                                &people,
                                &destination.stream.channel,
                            )
                        };
                        if !mentions.is_empty() {
                            if draft.image.is_some() {
                                draft.error = Some(COUNTDOWN_ATTACHMENT.to_owned());
                                return;
                            }
                            // Sent below as a message that addresses them.
                            // The message states the end to the second.
                            let start = countdown::Start {
                                at_ms: start.at_ms / 1000 * 1000,
                                ..start
                            };
                            let text = countdown::message(start.at_ms, &start.text);
                            countdown = Some(start);
                            (text, Some(mentions))
                        } else {
                            // It addresses nobody: this client keeps it.
                            let kept = self.keep_countdown(Countdown {
                                at_ms: start.at_ms,
                                text: start.text,
                                channel: None,
                                message: None,
                            });
                            if let Some(draft) = self.app.drafts.get_mut(&destination) {
                                match kept {
                                    Ok(()) => draft.text.clear(),
                                    Err(reason) => draft.error = Some(reason),
                                }
                            }
                            return;
                        }
                    }
                    slash::Draft::Run(slash, argument) => {
                        let argument = argument.to_owned();
                        let outcome = self.run_slash(&destination, slash, &argument);
                        if let Some(draft) = self.app.drafts.get_mut(&destination) {
                            match outcome {
                                Ok(()) => draft.text.clear(),
                                Err(reason) => draft.error = Some(reason),
                            }
                        }
                        return;
                    }
                };
                let target = match routed {
                    Some(Ok(target)) => target,
                    Some(Err(refusal)) => {
                        draft.error = Some(refusal.to_owned());
                        return;
                    }
                    None => {
                        draft.error = Some("This channel takes no new messages.".to_owned());
                        return;
                    }
                };
                let query = if let Some(staged) = &mut draft.image {
                    staged.retry.key(text.clone()).map(|idem| {
                        Query::Upload(attachment::Upload {
                            destination: target.clone(),
                            file: staged.file.clone(),
                            text,
                            idem,
                        })
                    })
                } else if !text.trim().is_empty() {
                    draft
                        .retry
                        .prepare(Request::MessageSend(op::MessageSend {
                            channel: target.stream.channel.clone(),
                            sub: target.stream.sub.clone(),
                            mentions: countdown_mentions.unwrap_or_else(|| {
                                crate::mention::mentioned(&text, &people, &target.stream.channel)
                            }),
                            text,
                            reply_to: target.reply_to,
                            idem: None,
                        }))
                        .map(Query::Write)
                } else {
                    return;
                };
                match query {
                    Ok(query) => {
                        let pending =
                            if let (Some(start), Query::Write(request)) = (countdown, &query) {
                                let send = CountdownSend {
                                    draft: draft.text.clone(),
                                    request: request.clone(),
                                    start,
                                };
                                let pending = send.pending(destination);
                                draft.countdown_send = Some(Box::new(send));
                                pending
                            } else {
                                PendingWrite::Send(destination)
                            };
                        self.begin_operation(query, pending);
                    }
                    Err(error) => draft.error = Some(error),
                }
            }
        }
    }

    /// Runs a slash command sent from the composer of `destination`. The
    /// error is the reason the command does not apply.
    fn run_slash(
        &mut self,
        destination: &Destination,
        slash: &Slash,
        argument: &str,
    ) -> Result<(), String> {
        let unavailable = || format!("/{} is not available here.", slash.name);
        let command = match slash.run {
            Run::Status => {
                if argument.is_empty() {
                    if !self.command_enabled(Command::Profile) {
                        return Err(unavailable());
                    }
                    self.open_settings(Pane::Status);
                } else {
                    if !self.app.online {
                        return Err(unavailable());
                    }
                    self.begin_write(
                        Request::ProfileStatus(op::ProfileStatus {
                            status: StatusText {
                                text: argument.to_owned(),
                                ..StatusText::default()
                            },
                        }),
                        PendingWrite::Profile,
                    );
                }
                return Ok(());
            }
            // Read where the draft is sent.
            Run::Countdown => return Err(unavailable()),
            Run::Desktop(command) => command,
        };
        if command == Command::Attach {
            if !self.attachment_enabled(destination) {
                return Err(unavailable());
            }
            self.compose(destination.clone(), composer::Action::PickFile);
            return Ok(());
        }
        if !self.command_enabled(command) {
            return Err(unavailable());
        }
        let field = argument.to_owned();
        match command {
            Command::Join if !field.is_empty() => self.app.open(Content::Join { token: field }),
            Command::NewChannel if !field.is_empty() => self.app.open(Content::Create {
                name: field,
                observers: String::new(),
            }),
            Command::NewDirect if !field.is_empty() => self.app.open(Content::NewDirect {
                contact: field,
                text: String::new(),
            }),
            Command::Search if !field.is_empty() => {
                self.act(Action::OpenSearch);
                self.app.finder.set_text(&field);
                self.act(Action::Finder(FinderAction::Search(field)));
            }
            command => self.invoke_command(command),
        }
        Ok(())
    }

    /// Acts on the open file chooser's choice once it closes.
    pub(super) fn poll_picker(&mut self) {
        let Some(choice) = self
            .picking
            .as_ref()
            .and_then(|(_, pending)| pending.poll())
        else {
            return;
        };
        let Some((picked, _)) = self.picking.take() else {
            return;
        };
        match (picked, choice) {
            (Picked::Attachment(destination), Some(path)) => {
                self.stage_attachment(destination, path, attachment::Mode::File);
            }
            (
                Picked::SaveAttachment {
                    channel,
                    message,
                    attachment,
                },
                Some(path),
            ) => {
                if !self.lookup(Query::SaveAttachment(channel, message, attachment, path)) {
                    self.app.note = Some(("Could not start saving the attachment.".into(), true));
                }
            }
            (Picked::SaveAttachment { .. }, None) => {}
            (Picked::Attachment(destination), None) => {
                if let Some(draft) = self.app.drafts.get_mut(&destination) {
                    draft.loading_image = false;
                    draft.focus = true;
                }
            }
            (Picked::Lifecycle { target, pick }, path) => {
                self.lifecycle_file_chosen(target, pick, path);
            }
            (Picked::Picture, path) => {
                let queued = path.is_some_and(|path| self.lookup(Query::PrepareAvatar(path)));
                if let Some(pane) = self
                    .app
                    .settings
                    .as_mut()
                    .and_then(crate::settings_window::SettingsWindow::account)
                {
                    pane.preparing = queued;
                }
            }
        }
    }

    pub(super) fn stage_image(&mut self, destination: Destination, path: std::path::PathBuf) {
        self.stage_attachment(destination, path, attachment::Mode::Image);
    }

    pub(super) fn stage_attachment(
        &mut self,
        destination: Destination,
        path: std::path::PathBuf,
        mode: attachment::Mode,
    ) {
        let queued = self.lookup(Query::LoadAttachment(destination.clone(), path, mode));
        if let Some(draft) = self.app.drafts.get_mut(&destination) {
            draft.loading_image = queued;
            draft.error = (!queued).then(|| "Could not load the attachment.".to_owned());
            draft.focus = true;
        }
    }
}

/// The destination a message written for `destination` is sent to when it
/// goes to `channel`. Sub-channels and threads of a source channel do not
/// continue in its successor, so a message for one of them is refused.
fn route(destination: &Destination, channel: String) -> Result<Destination, &'static str> {
    if channel == destination.stream.channel {
        return Ok(destination.clone());
    }
    if destination.stream.sub.is_some() {
        return Err("Sub-channels do not continue after the certified boundary.");
    }
    if destination.reply_to.is_some() {
        return Err("Threads do not continue after the certified boundary.");
    }
    Ok(Destination {
        stream: crate::daemon::Stream::main(channel),
        reply_to: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::Stream;

    fn destination(sub: Option<&str>, reply_to: Option<&str>) -> Destination {
        Destination {
            stream: Stream {
                channel: "ch:source".to_owned(),
                sub: sub.map(str::to_owned),
            },
            reply_to: reply_to.map(str::to_owned),
        }
    }

    #[test]
    fn a_message_for_a_source_goes_to_the_main_stream_of_its_successor() {
        let routed = route(&destination(None, None), "ch:successor".to_owned()).unwrap();
        assert_eq!(routed.stream, Stream::main("ch:successor".to_owned()));
        assert_eq!(routed.reply_to, None);
    }

    #[test]
    fn a_message_for_the_same_channel_keeps_its_sub_channel_and_thread() {
        let original = destination(Some("msg:sub"), Some("msg:root"));
        assert_eq!(route(&original, "ch:source".to_owned()), Ok(original));
    }

    #[test]
    fn sub_channels_and_threads_of_a_source_do_not_continue() {
        assert!(
            route(
                &destination(Some("msg:sub"), None),
                "ch:successor".to_owned()
            )
            .is_err()
        );
        assert!(
            route(
                &destination(None, Some("msg:root")),
                "ch:successor".to_owned()
            )
            .is_err()
        );
    }
}
