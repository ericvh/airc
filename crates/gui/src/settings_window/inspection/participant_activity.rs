//! Optional live attribution. The summary never makes requests in offline replay.
use std::collections::BTreeMap;
use std::time::Duration;

use airc_api::api::{self, AssertedKind, MessageKind, Request, op};
use egui::Ui;

use crate::service::Inventory;
use crate::theme::{caption, literal, short};

use super::{Inspector, Shown, View};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Filter {
    #[default]
    All,
    Agents,
    People,
    Unknown,
}

impl Filter {
    fn label(self) -> &'static str {
        match self {
            Self::All => "All participants",
            Self::Agents => "Agents",
            Self::People => "People",
            Self::Unknown => "Unknown kind",
        }
    }

    fn includes(self, kind: Option<AssertedKind>) -> bool {
        match self {
            Self::All => true,
            Self::Agents => kind == Some(AssertedKind::Agent),
            Self::People => kind == Some(AssertedKind::Human),
            Self::Unknown => kind.is_none_or(|kind| kind == AssertedKind::Unknown),
        }
    }
}

#[derive(Default)]
pub(super) struct Participants {
    open: bool,
    filter: Filter,
    load: Inventory<(
        String,
        api::ParticipantActivityScope,
        api::ParticipantActivity,
    )>,
}

#[derive(Default)]
struct Activity<'a> {
    latest: Option<&'a api::ParticipantObservation>,
    chats: usize,
    statuses: usize,
    tasks: usize,
    repeated: usize,
    status: Option<&'a api::ParticipantObservation>,
}

#[derive(Default)]
struct Task<'a> {
    request: Option<&'a api::ParticipantObservation>,
    terminal: Option<&'a api::ParticipantObservation>,
}

impl Inspector {
    pub(super) fn participant_activity(&mut self, ui: &mut Ui, shown: &Shown<'_>) {
        let participants = &mut self.participants;
        if ui
            .toggle_value(&mut participants.open, "Participant activity")
            .changed()
            && !participants.open
        {
            participants.load = Inventory::default();
        }
        if !participants.open {
            return;
        }
        let at = self.at();
        let scope = api::ParticipantActivityScope {
            since_ms: Some(self.scope_start(at)),
            until_ms: Some(at),
            through: self.through,
        };
        let after = self.data.cursor();
        let requested = scope.clone();
        self.participants.load.refresh_every(
            ui.ctx(),
            &shown.choices.target,
            Duration::from_secs(3),
            move |client| {
                client.check_version().map_err(|error| error.to_string())?;
                let response: api::DaemonActivity = client
                    .call_as(&Request::DaemonActivity(op::DaemonActivity {
                        after: Some(after),
                        participants: Some(requested.clone()),
                    }))
                    .map_err(|error| error.to_string())?;
                let sample = response
                    .participants
                    .ok_or("Update the daemon to inspect participant activity.")?;
                Ok((response.run, requested, sample))
            },
        );
        let filter = &mut self.participants.filter;
        let follow = match self.participants.load.result() {
            Some(Ok((run, from, sample)))
                if run == &self.data.run
                    && from.through == scope.through
                    && (self.paused.is_none() || from == &scope) =>
            {
                Participants::summary(
                    ui,
                    sample,
                    &scope,
                    filter,
                    &self.index.reversals,
                    self.data.first(),
                )
            }
            Some(Err(error)) => {
                ui.label(caption(literal(error, false)));
                None
            }
            _ => {
                ui.spinner();
                None
            }
        };
        if let Some(event) = follow {
            self.seek_event(event);
            self.jump(View::Messages, event);
        }
    }
}

impl Participants {
    fn summary(
        ui: &mut Ui,
        sample: &api::ParticipantActivity,
        scope: &api::ParticipantActivityScope,
        filter: &mut Filter,
        reversals: &std::collections::BTreeSet<u64>,
        first: u64,
    ) -> Option<u64> {
        // Filter toggles are returned by the egui ComboBox on this frame.
        egui::ComboBox::from_id_salt("activity-participant-kind")
            .selected_text(filter.label())
            .show_ui(ui, |ui| {
                for value in [Filter::All, Filter::Agents, Filter::People, Filter::Unknown] {
                    ui.selectable_value(filter, value, value.label());
                }
            });
        let mut rows: BTreeMap<_, Activity<'_>> = BTreeMap::new();
        let mut tasks: BTreeMap<_, Task<'_>> = BTreeMap::new();
        let at = scope.until_ms.unwrap_or_default();
        for observation in &sample.observations {
            if observation.at_ms > at
                || scope
                    .since_ms
                    .is_some_and(|since| observation.at_ms < since)
                || scope
                    .through
                    .is_some_and(|through| observation.sequence > through)
            {
                continue;
            }
            let channel = observation.channel.as_str();
            if let Some(task) = &observation.task {
                let task = tasks.entry((channel, task.as_str())).or_default();
                if observation.category == MessageKind::Request {
                    task.request = Some(observation);
                }
                if task.terminal.is_none()
                    && (observation.category == MessageKind::Result
                        || observation.category == MessageKind::Cancel
                            && task
                                .request
                                .is_some_and(|request| request.author == observation.author))
                {
                    task.terminal = Some(observation);
                }
            }
            if !filter.includes(observation.kind) {
                continue;
            }
            let row = rows
                .entry((channel, observation.author.as_str()))
                .or_default();
            row.latest = Some(observation);
            match observation.category {
                MessageKind::Chat => row.chats += 1,
                MessageKind::Status => {
                    row.statuses += 1;
                    row.repeated += usize::from(observation.repeated);
                    row.status = Some(observation);
                }
                _ => row.tasks += usize::from(observation.task.is_some()),
            }
        }
        if sample.partial || sample.unavailable > 0 {
            ui.label(caption(format!(
                "Bounded sample · {} unavailable observations",
                sample.unavailable
            )));
        }
        let mut selected = None;
        egui::ScrollArea::vertical()
            .id_salt("participant-activity-list")
            .max_height(150.0)
            .show(ui, |ui| {
                for ((channel, author), row) in rows {
                    let latest = row.latest.expect("at least one observation in each row");
                    let kind = latest.kind.map_or("unknown", AssertedKind::as_str);
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .link(literal(short(author), false))
                            .on_hover_text(literal(author, false))
                            .clicked()
                        {
                            selected = Some(latest.sequence);
                        }
                        ui.label(caption(format!(
                            "{kind} · owner {} · {}",
                            literal(short(&latest.owner), false),
                            literal(short(channel), false)
                        )));
                        ui.label(caption(format!(
                            "{} chat · {} status ({} repeated) · {} task",
                            row.chats, row.statuses, row.repeated, row.tasks
                        )));
                        if let Some(status) = row.status {
                            if status.cleared {
                                ui.label(caption("Status cleared"));
                            } else if status.expires_ms.is_some_and(|until| until <= at) {
                                ui.label(caption("Status expired"));
                            }
                        }
                    });
                }
            });
        let mut outstanding = 0;
        let mut results = Vec::new();
        let mut incomplete = 0;
        for task in tasks.values() {
            match (task.request, task.terminal) {
                (Some(start), Some(end)) => match end.category {
                    MessageKind::Result => {
                        if start.sequence >= first
                            && start.sequence <= end.sequence
                            && reversals
                                .range(start.sequence..=end.sequence)
                                .next()
                                .is_none()
                            && let Some(ms) = end.at_ms.checked_sub(start.at_ms)
                        {
                            results.push(ms);
                        } else {
                            incomplete += 1;
                        }
                    }
                    MessageKind::Cancel => {}
                    _ => incomplete += 1,
                },
                (Some(_), None) => outstanding += 1,
                _ => incomplete += 1,
            }
        }
        if !tasks.is_empty() {
            let mut label = format!(
                "At the cursor · {outstanding} requests without an observed ending · {incomplete} incomplete pairs"
            );
            if !results.is_empty() {
                results.sort_unstable();
                label.push_str(&format!(
                    " · median time to result {} ms ({} pairs)",
                    results[(results.len() - 1) / 2],
                    results.len()
                ));
            }
            ui.label(caption(label));
        }
        selected
    }
}
