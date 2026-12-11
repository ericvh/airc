//! Member, task, and lease rows in the channel details panel.

use std::collections::HashMap;

use airc_api::api::{self, Contract, Member, Task, TaskState};
use egui::{
    Align, CursorIcon, FontId, Id, Layout, Rect, RichText, Role, ScrollArea, Sense, Ui, WidgetInfo,
    pos2, vec2,
};

use crate::daemon::{Detail, Details, Group};
use crate::dialog::LeaseRelease;
use crate::dialog::{TaskChange, TaskOperation, Vote};
use crate::icons::Icon;
use crate::theme::{self, WARNING, caption, literal, short};

use super::underline;

/// Height of a row in the channel details.
const INFO_ROW: f32 = 54.0;
/// Width kept at a row's right edge for its actions menu.
const MENU: f32 = 34.0;
/// Side of a member's avatar in the member list.
const MEMBER_AVATAR: f32 = 36.0;

pub(crate) struct Inspector {
    pub tab: Detail,
    rows: Vec<InfoRow>,
    task_to_reveal: Option<String>,
    may_request_task: bool,
}

struct InfoRow {
    title: String,
    summary: String,
    full: String,
    remove: Option<String>,
    copy: Option<String>,
    administration: Administration,
    /// The member a row describes, for its avatar, its display name, and
    /// its status emoji.
    participant: Option<(String, Option<String>, Option<String>)>,
    /// The identity a click on the title opens the direct channel with.
    /// Without one the click shows the row's details.
    direct: Option<String>,
}

enum Administration {
    None,
    ChangeRole { member: Member, actor: api::Role },
    ReleaseLeases(Vec<LeaseRelease>),
    Task(String, bool, bool),
    Vote(Vote),
}

impl Default for Inspector {
    fn default() -> Self {
        Self {
            tab: Detail::Members,
            rows: Vec::new(),
            task_to_reveal: None,
            may_request_task: false,
        }
    }
}

pub(crate) enum InfoAction {
    Close,
    Tab(Detail),
    Remove(String, String),
    ChangeRole {
        member: Member,
        actor: api::Role,
        name: String,
    },
    ReleaseLease(LeaseRelease),
    Task(TaskOperation),
    Inspect(String, String),
    ReviewVote(Vote, String),
    /// Open the direct channel with an identity, shown under a name.
    Direct(String, String),
    /// Open the profile of an identity.
    Participant(String),
}

impl Inspector {
    pub(crate) fn reveal_task(&mut self, task: Option<String>) {
        self.task_to_reveal = task;
    }
    pub fn refresh(
        &mut self,
        group: Option<&Group>,
        details: Option<&Details>,
        names: &HashMap<String, String>,
    ) {
        let actor = group.and_then(|group| group.members.iter().find(|member| member.me));
        self.may_request_task = actor.is_some_and(|actor| actor.role != api::Role::Reader);
        self.rows = match self.tab {
            Detail::Members => {
                let Some(group) = group else {
                    self.rows.clear();
                    return;
                };
                let statuses: HashMap<_, _> = group
                    .statuses
                    .iter()
                    .map(|status| (status.identity.as_str(), &status.status))
                    .collect();
                let mut rows: Vec<_> = group
                    .members
                    .iter()
                    .map(|m| {
                        member_row(
                            m,
                            names,
                            actor.is_some_and(|actor| may_remove_member(actor, m, &group.members)),
                            actor
                                .filter(|actor| may_change_role(actor, m))
                                .map(|actor| actor.role),
                            statuses.get(m.identity.as_str()).copied(),
                        )
                    })
                    .collect();
                rows.sort_unstable_by(|a, b| a.title.cmp(&b.title).then(a.full.cmp(&b.full)));
                rows
            }
            Detail::Tasks => match details {
                Some(Details::Tasks(tasks)) => tasks
                    .iter()
                    .rev()
                    .map(|task| task_row(task, actor))
                    .collect(),
                _ => Vec::new(),
            },
            Detail::Leases => match details {
                Some(Details::Leases { contracts, quorums }) => contracts
                    .iter()
                    .flat_map(|c| lease_rows(c, names, actor))
                    .chain(quorums.iter().flat_map(|q| quorum_rows(q, actor)))
                    .collect(),
                _ => Vec::new(),
            },
        };
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        loading: bool,
        error: Option<&str>,
        online: bool,
    ) -> Option<InfoAction> {
        let mut action = None;
        ui.horizontal(|ui| {
            ui.label(RichText::new("Channel details").size(15.0).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if Icon::Close
                    .button(
                        ui,
                        Id::unique("close-channel-details"),
                        "Close channel details",
                        true,
                        false,
                    )
                    .clicked()
                {
                    action = Some(InfoAction::Close);
                }
            });
        });
        ui.horizontal(|ui| {
            for (tab, label) in [
                (Detail::Members, "Members"),
                (Detail::Tasks, "Tasks"),
                (Detail::Leases, "Leases"),
            ] {
                if ui.selectable_label(tab == self.tab, label).clicked() {
                    action = Some(InfoAction::Tab(tab));
                }
            }
        });
        if self.tab == Detail::Tasks
            && online
            && self.may_request_task
            && ui.button("New task…").clicked()
        {
            action = Some(InfoAction::Task(TaskOperation::Request));
        }
        ui.separator();
        if let Some(error) = error {
            ui.label(RichText::new(error).color(WARNING));
        }
        if self.rows.is_empty() {
            ui.label(caption(if loading {
                "Loading…"
            } else {
                match self.tab {
                    Detail::Members => "No member data",
                    Detail::Tasks => "No tasks in this channel",
                    Detail::Leases => "No lease contracts in this channel",
                }
            }));
        }
        let mut scroll = ScrollArea::vertical();
        if !ui.is_sizing_pass()
            && self.tab == Detail::Tasks
            && let Some(task) = &self.task_to_reveal
            && let Some(index) = self.rows.iter().position(
                |row| matches!(&row.administration, Administration::Task(id, _, _) if id == task),
            )
        {
            self.task_to_reveal = None;
            scroll = scroll
                .vertical_scroll_offset(index as f32 * (INFO_ROW + ui.spacing().item_spacing.y));
        }
        scroll
            .id_salt(self.tab as u8)
            .auto_shrink([false, false])
            .show_rows(ui, INFO_ROW, self.rows.len(), |ui, range| {
                for index in range {
                    let row = &self.rows[index];
                    ui.push_id(index, |ui| {
                        let (rect, _) = ui.allocate_exact_size(
                            vec2(ui.available_width(), INFO_ROW),
                            Sense::hover(),
                        );
                        let releases = match &row.administration {
                            Administration::ReleaseLeases(releases) if online => {
                                releases.as_slice()
                            }
                            _ => &[],
                        };
                        let task = match &row.administration {
                            Administration::Task(id, report, cancel)
                                if online && (*report || *cancel) =>
                            {
                                Some((id, *report, *cancel))
                            }
                            _ => None,
                        };
                        let has_menu = row.remove.is_some()
                            || row.copy.is_some()
                            || !releases.is_empty()
                            || task.is_some();
                        let text =
                            rect.with_max_x(rect.right() - if has_menu { MENU } else { 0.0 });
                        let side = if row.participant.is_some() {
                            MEMBER_AVATAR
                        } else {
                            0.0
                        };
                        let placed = crate::people::byline(
                            ui,
                            text,
                            side,
                            &row.title,
                            FontId::new(13.0, theme::bold_family()),
                            &row.summary,
                        );
                        if let Some((identity, name, emoji)) = &row.participant {
                            crate::people::avatar(ui, placed.avatar, identity, name.as_deref());
                            if let Some(emoji) = emoji {
                                crate::people::status_badge(ui, placed.avatar, emoji);
                            }
                            let picture = ui.interact(
                                placed.avatar,
                                ui.scope_id().with("avatar"),
                                Sense::click(),
                            );
                            picture.widget_info(|| {
                                WidgetInfo::labeled(Role::Button, true, "Show participant")
                            });
                            if picture.clicked() {
                                action = Some(InfoAction::Participant(identity.clone()));
                            }
                            picture.on_hover_ui(|ui| {
                                crate::participant::glance(ui, identity, name.as_deref());
                                ui.label(caption("Click for the profile"));
                            });
                        }
                        let title = ui
                            .interact(placed.title, ui.scope_id().with("title"), Sense::click())
                            .on_hover_cursor(CursorIcon::PointingHand);
                        title.widget_info(|| WidgetInfo::labeled(Role::Button, true, &row.title));
                        let inspect = || InfoAction::Inspect(row.title.clone(), row.full.clone());
                        if title.clicked() {
                            action = Some(match &row.direct {
                                Some(identity) => {
                                    InfoAction::Direct(identity.clone(), row.title.clone())
                                }
                                None => match &row.administration {
                                    Administration::Vote(vote) if online => InfoAction::ReviewVote(
                                        vote.clone(),
                                        format!("{}\n\n{}", row.title, row.full),
                                    ),
                                    _ => inspect(),
                                },
                            });
                        }
                        if row.direct.is_some() {
                            if title.hovered() {
                                underline(ui, placed.title);
                            }
                            title.on_hover_text("Open direct messages");
                        }
                        if has_menu {
                            let menu = Rect::from_center_size(
                                pos2(rect.right() - MENU / 2.0, rect.center().y),
                                vec2(MENU, 28.0),
                            );
                            let reveal = ui.rect_contains_pointer(rect.intersect(ui.clip_rect()));
                            ui.scope_builder(
                                egui::UiBuilder::new()
                                    .max_rect(menu)
                                    .layout(Layout::right_to_left(Align::Center)),
                                |ui| {
                                    let (id, label) = match (releases.first(), task) {
                                        (Some(lease), _) => (
                                            Id::unique(("lease-options", lease.request.as_str())),
                                            "Lease actions",
                                        ),
                                        (None, Some((task, _, _))) => (
                                            Id::unique(("task-options", task.as_str())),
                                            "Task actions",
                                        ),
                                        (None, None) => (
                                            Id::unique(("member-options", row.copy.as_deref())),
                                            "Member actions",
                                        ),
                                    };
                                    Icon::More.menu(ui, id, label, reveal, |ui| {
                                        if let Some((task, report, cancel)) = task {
                                            for (allowed, change) in [
                                                (report, TaskChange::Progress),
                                                (report, TaskChange::Succeed),
                                                (report, TaskChange::Fail),
                                                (cancel, TaskChange::Cancel),
                                            ] {
                                                if allowed && ui.button(change.title()).clicked() {
                                                    action = Some(InfoAction::Task(
                                                        TaskOperation::Change {
                                                            task: task.clone(),
                                                            name: row.title.clone(),
                                                            change,
                                                        },
                                                    ));
                                                    ui.close();
                                                }
                                            }
                                        }
                                        for lease in releases {
                                            let release = if releases.len() == 1 {
                                                Icon::Unlock.menu_item(ui, "Release lease…")
                                            } else {
                                                ui.button(format!(
                                                    "Release {}’s lease · fence {}…",
                                                    lease.holder, lease.fence
                                                ))
                                            };
                                            if release.clicked() {
                                                action =
                                                    Some(InfoAction::ReleaseLease(lease.clone()));
                                                ui.close();
                                            }
                                        }
                                        if let Some((identity, _, _)) = &row.participant
                                            && Icon::Person
                                                .menu_item(ui, "Show participant")
                                                .clicked()
                                        {
                                            action =
                                                Some(InfoAction::Participant(identity.clone()));
                                            ui.close();
                                        }
                                        if let Some(key) = &row.copy
                                            && Icon::Copy.menu_item(ui, "Copy identity").clicked()
                                        {
                                            ui.ctx().copy_text(key.clone());
                                            ui.close();
                                        }
                                        if online
                                            && let Administration::ChangeRole { member, actor } =
                                                &row.administration
                                            && Icon::ShieldCheck
                                                .menu_item(ui, "Change role…")
                                                .clicked()
                                        {
                                            action = Some(InfoAction::ChangeRole {
                                                member: member.clone(),
                                                actor: *actor,
                                                name: row.title.clone(),
                                            });
                                            ui.close();
                                        }
                                        if let Some(identity) = &row.remove
                                            && Icon::PersonRemove
                                                .menu_item(ui, "Remove member…")
                                                .clicked()
                                        {
                                            action = Some(InfoAction::Remove(
                                                identity.clone(),
                                                row.title.clone(),
                                            ));
                                            ui.close();
                                        }
                                    });
                                },
                            );
                        }
                    });
                }
            });
        action
    }
}

fn name<'a>(names: &'a HashMap<String, String>, key: &'a str) -> &'a str {
    names.get(key).map_or_else(|| short(key), String::as_str)
}

fn may_remove_member(actor: &Member, member: &Member, members: &[Member]) -> bool {
    match actor.role {
        api::Role::Admin => true,
        api::Role::Operator => {
            member.role.is_ordinary()
                && member.issuer.as_ref().is_none_or(|issuer| {
                    issuer == &actor.identity
                        || members
                            .iter()
                            .any(|held| held.identity == *issuer && held.role.is_ordinary())
                })
        }
        _ => false,
    }
}

pub(crate) fn may_change_role(actor: &Member, member: &Member) -> bool {
    !member.me
        && member.issuer.is_none()
        && match actor.role {
            api::Role::Admin => !member.permanent || member.role != api::Role::Admin,
            api::Role::Operator => !member.permanent && member.role.is_ordinary(),
            _ => false,
        }
}

fn member_row(
    member: &Member,
    names: &HashMap<String, String>,
    may_remove: bool,
    change_role: Option<api::Role>,
    status: Option<&api::StatusText>,
) -> InfoRow {
    let title = name(names, &member.identity);
    let kind = member.kind.as_deref().map_or_else(
        || "Unspecified kind".to_owned(),
        |kind| format!("{} (owner claim)", literal(kind, false)),
    );
    let role = theme::role(member.role);
    let observer = member.permanent && member.role == api::Role::Reader;
    let display_role = if observer { "Permanent observer" } else { role };
    InfoRow {
        title: if member.me {
            format!("{title} (you)")
        } else {
            title.to_owned()
        },
        summary: match status.filter(|status| !status.text.is_empty()) {
            Some(status) => format!("{} · {display_role}", literal(&status.text, false)),
            None => format!("{display_role} · {kind}"),
        },
        full: format!(
            "{}{display_role} · {kind}\n\nIdentity\n{}\n\nAccountable owner\n{}\n\nHistory access · {}",
            status.map_or_else(String::new, |status| format!(
                "Status · {}\n\n",
                crate::people::status_line(status)
            )),
            member.identity,
            member.owner,
            if member.history == api::History::Full {
                "Full history"
            } else {
                "From admission"
            }
        ),
        remove: (may_remove && !member.me && !member.permanent).then(|| member.identity.clone()),
        copy: Some(member.identity.clone()),
        administration: change_role.map_or(Administration::None, |actor| {
            Administration::ChangeRole {
                member: member.clone(),
                actor,
            }
        }),
        participant: Some((
            member.identity.clone(),
            names.get(&member.identity).cloned(),
            status.and_then(|status| status.emoji.clone()),
        )),
        direct: (!member.me).then(|| member.identity.clone()),
    }
}

fn task_row(task: &Task, actor: Option<&Member>) -> InfoRow {
    let open = task.state == TaskState::Open;
    let report = open && actor.is_some_and(|actor| actor.role != api::Role::Reader);
    let cancel = report && actor.is_some_and(|actor| actor.identity == task.request.author);
    let status = match task.state {
        TaskState::Open => "Open",
        TaskState::Succeeded => "Succeeded",
        TaskState::Failed => "Failed",
        TaskState::Cancelled => "Cancelled",
    };
    let request = literal(&task.request.text, true);
    let first_line = request
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("Task request");
    let mut full = format!("{status} · {} progress updates\n\n{request}", task.progress);
    if let Some(deadline) = task.deadline_ms {
        full.push_str(&format!(
            "\n\nDeadline · {}",
            theme::time(deadline, "%Y-%m-%d %H:%M UTC")
        ));
    }
    for (heading, entry) in [
        ("Latest progress", task.latest_progress.as_ref()),
        ("Resolution", task.ended_by.as_ref()),
    ] {
        if let Some(entry) = entry {
            full.push_str(&format!("\n\n{heading}\n{}", literal(&entry.text, true)));
        }
    }
    InfoRow {
        title: first_line.to_owned(),
        summary: format!("{status} · {} updates", task.progress),
        full,
        copy: None,
        administration: Administration::Task(task.task.clone(), report, cancel),
        participant: None,
        direct: None,
        remove: None,
    }
}

fn lease_rows(
    contract: &Contract,
    names: &HashMap<String, String>,
    actor: Option<&Member>,
) -> Vec<InfoRow> {
    let title = literal(&contract.name, false);
    let state = if !contract.arbiter_present {
        "Arbiter absent"
    } else if !contract.complete {
        "Arbiter history incomplete"
    } else {
        "Arbiter present"
    };
    let mut rows = vec![InfoRow {
        title: title.clone(),
        summary: format!("{state} · {} slots per resource", contract.slots),
        full: format!(
            "{state}\n\nArbiter\n{}\n\nLease length · {} ms\nClock margin · {} ms",
            contract.arbiter, contract.lease_ms, contract.margin_ms
        ),
        remove: None,
        copy: None,
        administration: Administration::None,
        participant: None,
        direct: None,
    }];
    for (resource, token) in &contract.tokens {
        let resource = literal(resource, false);
        let mut full = format!("{title}\n\nLatest fencing counter · {}", token.counter);
        for lease in &token.leases {
            let state = if lease.released.is_some() {
                "Released, awaiting arbiter"
            } else if lease.renewal.is_some() {
                "Renewal pending"
            } else {
                "Granted in arbiter log"
            };
            full.push_str(&format!(
                "\n\n{state}\n{}\nFence {} · deadline {}",
                lease.holder,
                lease.counter,
                theme::time(lease.deadline_ms, "%Y-%m-%d %H:%M:%S UTC")
            ));
        }
        for waiting in &token.waiting {
            full.push_str(&format!("\n\nWaiting · {}", waiting.identity));
        }
        let holder = token.leases.first().map(|lease| name(names, &lease.holder));
        let summary = match holder {
            Some(holder) => format!(
                "{} granted · {} waiting · {holder}",
                token.leases.len(),
                token.waiting.len()
            ),
            None => format!("{} waiting · fence {}", token.waiting.len(), token.counter),
        };
        let releases = token
            .leases
            .iter()
            .filter(|lease| {
                lease.released.is_none()
                    && actor.is_some_and(|actor| {
                        actor.role.manages_channel() || actor.identity == lease.holder
                    })
            })
            .map(|lease| LeaseRelease {
                contract: contract.id.clone(),
                contract_name: title.clone(),
                request: lease.request.clone(),
                resource: resource.clone(),
                holder: name(names, &lease.holder).to_owned(),
                fence: lease.counter,
            })
            .collect();
        rows.push(InfoRow {
            title: resource,
            summary,
            full,
            remove: None,
            copy: None,
            administration: Administration::ReleaseLeases(releases),
            participant: None,
            direct: None,
        });
    }
    rows
}

fn quorum_rows(quorum: &api::Quorum, actor: Option<&Member>) -> Vec<InfoRow> {
    let state = if !quorum.conflicting.is_empty() {
        "Conflicting certificates"
    } else if quorum.reconfiguring {
        "Electorate changing"
    } else {
        match (quorum.outcome, quorum.tentative.is_some(), quorum.kind) {
            (Some(true), _, _) => "Certified approval",
            (Some(false), _, _) => "Certified rejection",
            (None, true, _) => "Tentative decision",
            (None, false, api::QuorumKind::Vote) => "Awaiting a vote certificate",
            _ => "Quorum lease contract",
        }
    };
    let mut full = format!(
        "{state}\n\n{} owner signatures required of {}\n{} pending candidates · {} certified decisions\n{} equivocation proofs",
        quorum.required,
        quorum.owners.len(),
        quorum.pending.len(),
        quorum.decisions.len(),
        quorum.equivocations.len()
    );
    if quorum.kind == api::QuorumKind::Vote {
        let approve = quorum.ballots.values().filter(|&&ballot| ballot).count();
        full.push_str(&format!(
            "\n\n{approve} approve · {} reject",
            quorum.ballots.len() - approve
        ));
    }
    let mut rows = vec![InfoRow {
        title: literal(&quorum.name, false),
        summary: state.to_owned(),
        full,
        copy: None,
        administration: if quorum.kind == api::QuorumKind::Vote {
            Administration::Vote(Vote::new(
                quorum,
                actor.map(|actor| actor.identity.as_str()),
            ))
        } else {
            Administration::None
        },
        participant: None,
        direct: None,
        remove: None,
    }];
    rows.extend(quorum.leases.iter().map(|lease| InfoRow {
        title: literal(&lease.token, false),
        summary: format!("Certified grant · fence {}", lease.fence),
        full: format!(
            "Holder\n{}\n\nFence {} · deadline {}",
            lease.holder,
            lease.fence,
            theme::time(lease.deadline_ms, "%Y-%m-%d %H:%M:%S UTC")
        ),
        copy: None,
        administration: Administration::None,
        participant: None,
        direct: None,
        remove: None,
    }));
    rows
}
