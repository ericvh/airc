//! Forms for the existing task operations.

use airc_api::api::{Message, Request, op};
use egui::Ui;

use crate::attachment::Destination;
use crate::theme::{caption, literal, short};

/// A change to an existing task.
#[derive(Clone, Copy)]
pub(crate) enum TaskChange {
    Progress,
    Succeed,
    Fail,
    Cancel,
}

impl TaskChange {
    pub(crate) fn title(self) -> &'static str {
        match self {
            Self::Progress => "Report progress…",
            Self::Succeed => "Complete task…",
            Self::Fail => "Report failure…",
            Self::Cancel => "Cancel task…",
        }
    }
}

/// A new task or a change bound to the task selected in the inspector.
pub(crate) enum TaskOperation {
    Request,
    Promote {
        place: String,
    },
    Change {
        task: String,
        name: String,
        change: TaskChange,
    },
}

pub(crate) struct TaskForm {
    /// Only a task started in the composer consumes a draft on success.
    pub(crate) source: Option<Destination>,
    channel: String,
    operation: TaskOperation,
    text: String,
    recipients: Vec<(String, String, bool)>,
}

impl TaskForm {
    pub(crate) fn new(
        channel: String,
        operation: TaskOperation,
        people: Vec<(String, String)>,
    ) -> Self {
        Self {
            source: None,
            channel,
            operation,
            text: String::new(),
            recipients: people
                .into_iter()
                .map(|(id, name)| (id, name, false))
                .collect(),
        }
    }

    /// Start a request with the draft's text and addressed participants.
    pub(crate) fn from_draft(
        channel: String,
        people: Vec<(String, String)>,
        source: Destination,
        text: String,
    ) -> Self {
        let mentions = crate::mention::mentioned(&text, &people, &channel);
        let mut form = Self::new(channel, TaskOperation::Request, people);
        form.source = Some(source);
        form.prefill(text, &mentions)
    }

    /// Use explicit addresses from the message. A name typed by a peer
    /// must not select a new recipient on this desktop.
    pub(crate) fn from_message(
        channel: String,
        place: String,
        people: Vec<(String, String)>,
        message: &Message,
    ) -> Self {
        Self::new(channel, TaskOperation::Promote { place }, people)
            .prefill(crate::theme::code_text(&message.text), &message.mentions)
    }

    fn prefill(mut self, text: String, mentions: &[String]) -> Self {
        self.text = text;
        for (id, _, selected) in &mut self.recipients {
            *selected = mentions.contains(id);
        }
        self
    }

    pub(crate) fn title(&self) -> &'static str {
        match &self.operation {
            TaskOperation::Request => "New task…",
            TaskOperation::Promote { .. } => "Promote to task…",
            TaskOperation::Change { change, .. } => change.title(),
        }
    }

    pub(super) fn show(&mut self, ui: &mut Ui, focus: bool) -> (&'static str, Option<Request>) {
        let channel = &self.channel;
        if let TaskOperation::Promote { place } = &self.operation {
            ui.label(caption(format!(
                "Create a task in {}. The original message and any attachments stay in place.",
                literal(place, false)
            )));
        }
        let mut input =
            |ui: &mut Ui, label| task_input(ui, label, &mut self.text, &mut self.recipients, focus);
        match &self.operation {
            TaskOperation::Request | TaskOperation::Promote { .. } => (
                "Create task",
                input(ui, "Task request").map(|(text, mentions)| {
                    Request::TaskRequest(op::TaskRequest {
                        channel: channel.clone(),
                        text,
                        mentions,
                        deadline_ms: None,
                        idem: None,
                    })
                }),
            ),
            TaskOperation::Change { task, name, change } => {
                ui.label(literal(name, false));
                match change {
                    TaskChange::Progress => (
                        "Post progress",
                        input(ui, "Progress report").map(|(text, mentions)| {
                            Request::TaskProgress(op::TaskProgress {
                                channel: channel.clone(),
                                task: task.clone(),
                                text,
                                mentions,
                                idem: None,
                            })
                        }),
                    ),
                    TaskChange::Succeed | TaskChange::Fail => {
                        let success = matches!(change, TaskChange::Succeed);
                        let (label, submit) = if success {
                            ("Result", "Complete task")
                        } else {
                            ("Failure report", "Report failure")
                        };
                        (
                            submit,
                            input(ui, label).map(|(text, mentions)| {
                                Request::TaskResult(op::TaskResult {
                                    channel: channel.clone(),
                                    task: task.clone(),
                                    text,
                                    mentions,
                                    idem: None,
                                    success,
                                })
                            }),
                        )
                    }
                    TaskChange::Cancel => {
                        ui.label(caption("Withdraw this task request?"));
                        (
                            "Cancel task",
                            Some(Request::TaskCancel(op::TaskCancel {
                                channel: channel.clone(),
                                task: task.clone(),
                                idem: None,
                            })),
                        )
                    }
                }
            }
        }
    }
}

fn task_input(
    ui: &mut Ui,
    label: &str,
    text: &mut String,
    recipients: &mut [(String, String, bool)],
    focus: bool,
) -> Option<(String, Vec<String>)> {
    let input = super::multiline(ui, text, label);
    if focus {
        input.request_focus();
    }
    if !recipients.is_empty() {
        let count = recipients
            .iter()
            .filter(|(_, _, selected)| *selected)
            .count();
        let label = if count == 0 {
            "Address participants".to_owned()
        } else {
            format!("Address participants ({count} selected)")
        };
        egui::CollapsingHeader::new(label)
            .id_salt("task-recipients")
            .default_open(count > 0)
            .show(ui, |ui| {
                for (id, name, selected) in &mut *recipients {
                    let label = if name.is_empty() {
                        short(id).to_owned()
                    } else {
                        format!("{} · {}", literal(name, false), short(id))
                    };
                    ui.checkbox(selected, label);
                }
            });
    }
    (!text.trim().is_empty()).then(|| {
        let mentions = recipients
            .iter()
            .filter(|(_, _, selected)| *selected)
            .map(|(id, _, _)| id.clone())
            .collect();
        (text.clone(), mentions)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::Stream;

    #[test]
    fn promotion_uses_explicit_recipients_and_escapes_peer_text() {
        let mut message = crate::message::chat_message("msg:a", "peer");
        message.text = "@Ann \u{202e}read this".into();
        message.mentions = vec!["b".into()];
        let form = TaskForm::from_message(
            "ch:group".into(),
            "#Planning".into(),
            vec![("a".into(), "Ann".into()), ("b".into(), "Bo".into())],
            &message,
        );
        assert!(form.source.is_none());
        assert_eq!(form.text, "@Ann \u{fffd}read this");
        assert!(!form.recipients[0].2);
        assert!(form.recipients[1].2);
    }

    #[test]
    fn a_task_from_a_draft_preselects_the_addressed_participants() {
        let source = Destination {
            stream: Stream::main("ch:group".into()),
            reply_to: None,
        };
        let form = TaskForm::from_draft(
            source.stream.channel.clone(),
            vec![("a".into(), "Ann".into()), ("b".into(), "Ann Lee".into())],
            source,
            "Review this with @Ann Lee.".into(),
        );
        assert!(!form.recipients[0].2);
        assert!(form.recipients[1].2);
    }
}
