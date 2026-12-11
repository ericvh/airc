//! Forms for the existing task operations.

use airc_api::api::Request;
use egui::Ui;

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
    Change {
        task: String,
        name: String,
        change: TaskChange,
    },
}

pub(crate) struct TaskForm {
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
            channel,
            operation,
            text: String::new(),
            recipients: people
                .into_iter()
                .map(|(id, name)| (id, name, false))
                .collect(),
        }
    }

    pub(crate) fn title(&self) -> &'static str {
        match &self.operation {
            TaskOperation::Request => "New task…",
            TaskOperation::Change { change, .. } => change.title(),
        }
    }

    pub(super) fn show(&mut self, ui: &mut Ui) -> (&'static str, Option<Request>) {
        let channel = &self.channel;
        let mut input =
            |ui: &mut Ui, label| task_input(ui, label, &mut self.text, &mut self.recipients);
        match &self.operation {
            TaskOperation::Request => (
                "Create task",
                input(ui, "Task request").map(|(text, mentions)| Request::TaskRequest {
                    channel: channel.clone(),
                    text,
                    mentions,
                    deadline_ms: None,
                    idem: None,
                }),
            ),
            TaskOperation::Change { task, name, change } => {
                ui.label(literal(name, false));
                match change {
                    TaskChange::Progress => (
                        "Post progress",
                        input(ui, "Progress report").map(|(text, mentions)| {
                            Request::TaskProgress {
                                channel: channel.clone(),
                                task: task.clone(),
                                text,
                                mentions,
                                idem: None,
                            }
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
                            input(ui, label).map(|(text, mentions)| Request::TaskResult {
                                channel: channel.clone(),
                                task: task.clone(),
                                text,
                                mentions,
                                idem: None,
                                success,
                            }),
                        )
                    }
                    TaskChange::Cancel => {
                        ui.label(caption("Withdraw this task request?"));
                        (
                            "Cancel task",
                            Some(Request::TaskCancel {
                                channel: channel.clone(),
                                task: task.clone(),
                                idem: None,
                            }),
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
) -> Option<(String, Vec<String>)> {
    super::multiline(ui, text, label);
    if !recipients.is_empty() {
        ui.collapsing("Address participants", |ui| {
            for (id, name, selected) in &mut *recipients {
                ui.checkbox(
                    selected,
                    format!("{} · {}", literal(name, false), short(id)),
                );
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
