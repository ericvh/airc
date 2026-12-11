//! Forms for the existing task operations.

use airc_api::api::Request;
use egui::Ui;

use crate::theme::{caption, literal, short};

#[derive(Clone, Copy)]
pub(crate) enum TaskOperation {
    Request,
    Progress,
    Succeed,
    Fail,
    Cancel,
}

impl TaskOperation {
    pub(crate) fn title(self) -> &'static str {
        match self {
            Self::Request => "New task…",
            Self::Progress => "Report progress…",
            Self::Succeed => "Complete task…",
            Self::Fail => "Report failure…",
            Self::Cancel => "Cancel task…",
        }
    }
}

pub(crate) struct TaskForm {
    channel: String,
    task: String,
    name: String,
    operation: TaskOperation,
    text: String,
    recipients: Vec<(String, String, bool)>,
}

impl TaskForm {
    pub(crate) fn new(
        channel: String,
        task: String,
        name: String,
        operation: TaskOperation,
        people: Vec<(String, String)>,
    ) -> Self {
        Self {
            channel,
            task,
            name,
            operation,
            text: String::new(),
            recipients: people
                .into_iter()
                .map(|(id, name)| (id, name, false))
                .collect(),
        }
    }

    pub(crate) fn title(&self) -> &'static str {
        self.operation.title()
    }

    pub(super) fn show(&mut self, ui: &mut Ui) -> (&'static str, Option<Request>) {
        if !self.name.is_empty() {
            ui.label(literal(&self.name, false));
        }
        if matches!(self.operation, TaskOperation::Cancel) {
            ui.label(caption("Withdraw this task request?"));
            return (
                "Cancel task",
                Some(Request::TaskCancel {
                    channel: self.channel.clone(),
                    task: self.task.clone(),
                    idem: None,
                }),
            );
        }
        let (field, submit) = match self.operation {
            TaskOperation::Request => ("Task request", "Create task"),
            TaskOperation::Progress => ("Progress report", "Post progress"),
            TaskOperation::Succeed => ("Result", "Complete task"),
            TaskOperation::Fail => ("Failure report", "Report failure"),
            TaskOperation::Cancel => unreachable!("handled above"),
        };
        super::multiline(ui, &mut self.text, field);
        if !self.recipients.is_empty() {
            ui.collapsing("Address participants", |ui| {
                for (id, name, selected) in &mut self.recipients {
                    ui.checkbox(
                        selected,
                        format!("{} · {}", literal(name, false), short(id)),
                    );
                }
            });
        }
        if self.text.trim().is_empty() {
            return (submit, None);
        }
        let Self {
            channel,
            task,
            text,
            recipients,
            operation,
            ..
        } = self;
        let (channel, task, text) = (channel.clone(), task.clone(), text.clone());
        let mentions = recipients
            .iter()
            .filter(|(_, _, selected)| *selected)
            .map(|(id, _, _)| id.clone())
            .collect();
        let request = match operation {
            TaskOperation::Request => Request::TaskRequest {
                channel,
                text,
                mentions,
                deadline_ms: None,
                idem: None,
            },
            TaskOperation::Progress => Request::TaskProgress {
                channel,
                task,
                text,
                mentions,
                idem: None,
            },
            TaskOperation::Succeed | TaskOperation::Fail => Request::TaskResult {
                channel,
                task,
                text,
                mentions,
                idem: None,
                success: matches!(operation, TaskOperation::Succeed),
            },
            TaskOperation::Cancel => unreachable!("handled above"),
        };
        (submit, Some(request))
    }
}
