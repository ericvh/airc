use std::collections::HashMap;

use airc_daemon::api::{self, Contract, Member, Subchannel, Task, TaskState};
use egui::{Align, Button, Layout, RichText, ScrollArea, Ui, vec2};

use crate::daemon::{Detail, Details, Group, Stream};
use crate::theme::{self, ACCENT, MUTED, TEXT, WARNING, caption, literal, short};

pub(crate) const FILTER_ID: &str = "channel-filter";

#[derive(Default)]
pub(crate) struct Sidebar {
    rows: Vec<NavRow>,
}

enum NavRow {
    Heading(&'static str),
    Stream {
        target: Stream,
        title: String,
        unread: usize,
        depth: usize,
        direct: bool,
        archived: bool,
    },
}

pub(crate) enum NavAction {
    Create,
    Join,
    Direct,
    Select(Stream),
}

pub(crate) fn title(channel: &api::Channel) -> String {
    channel.name.as_ref().map_or_else(
        || {
            if channel.kind == "direct" {
                format!("DM {}", short(&channel.channel).trim_start_matches("ch:"))
            } else {
                format!(
                    "Channel {}",
                    short(&channel.channel).trim_start_matches("ch:")
                )
            }
        },
        |name| literal(name, false),
    )
}

impl Sidebar {
    pub fn rebuild(
        &mut self,
        channels: &[api::Channel],
        selected: Option<&Stream>,
        group: Option<&Group>,
        filter: &str,
        dm_labels: &HashMap<String, String>,
    ) {
        self.rows.clear();
        let query = filter.trim().to_lowercase();
        let mut channels: Vec<_> = channels
            .iter()
            .map(|channel| {
                let name = dm_labels
                    .get(&channel.channel)
                    .cloned()
                    .unwrap_or_else(|| title(channel));
                (channel, name)
            })
            .collect();
        channels.sort_unstable_by(|(a, at), (b, bt)| at.cmp(bt).then(a.channel.cmp(&b.channel)));
        for (direct, heading) in [(false, "CHANNELS"), (true, "DIRECT MESSAGES")] {
            self.rows.push(NavRow::Heading(heading));
            for (channel, name) in &channels {
                if (channel.kind == "direct") != direct {
                    continue;
                }
                let subs = selected
                    .filter(|s| s.channel == channel.channel)
                    .and(group)
                    .map_or(&[][..], |group| group.subchannels.as_slice());
                if !name.to_lowercase().contains(&query)
                    && !subs
                        .iter()
                        .any(|sub| sub_title(sub).to_lowercase().contains(&query))
                {
                    continue;
                }
                self.rows.push(NavRow::Stream {
                    target: Stream::main(channel.channel.clone()),
                    title: name.clone(),
                    unread: channel.unread,
                    depth: 0,
                    direct,
                    archived: false,
                });
                let mut children: HashMap<Option<&str>, Vec<&Subchannel>> = HashMap::new();
                for sub in subs {
                    children.entry(sub.parent.as_deref()).or_default().push(sub);
                }
                for children in children.values_mut() {
                    children.sort_unstable_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
                }
                self.add_children(&channel.channel, &children, None, 1, &query);
            }
        }
    }

    fn add_children(
        &mut self,
        channel: &str,
        children: &HashMap<Option<&str>, Vec<&Subchannel>>,
        parent: Option<&str>,
        depth: usize,
        query: &str,
    ) {
        if depth > 8 {
            return;
        }
        for sub in children.get(&parent).into_iter().flatten() {
            if query.is_empty() || sub_title(sub).to_lowercase().contains(query) {
                self.rows.push(NavRow::Stream {
                    target: Stream {
                        channel: channel.to_owned(),
                        sub: Some(sub.id.clone()),
                    },
                    title: if query.is_empty() {
                        literal(&sub.name, false)
                    } else {
                        sub_title(sub)
                    },
                    unread: 0,
                    depth: if query.is_empty() { depth } else { 1 },
                    direct: false,
                    archived: sub.archived,
                });
            }
            self.add_children(channel, children, Some(&sub.id), depth + 1, query);
        }
    }

    pub fn show(&self, ui: &mut Ui, selected: Option<&Stream>, online: bool) -> Option<NavAction> {
        let mut action = None;
        ui.horizontal(|ui| {
            ui.label(RichText::new("Workspace").strong().size(16.0));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_enabled_ui(online, |ui| {
                    ui.menu_button("+", |ui| {
                        for (label, next) in [
                            ("Create channel", NavAction::Create),
                            ("Join by invitation", NavAction::Join),
                            ("New direct message", NavAction::Direct),
                        ] {
                            if ui.button(label).clicked() {
                                action = Some(next);
                                ui.close();
                            }
                        }
                    })
                    .response
                    .on_hover_text("Create or join a conversation");
                });
            });
        });
        ui.add_space(9.0);
        ui.horizontal(|ui| {
            if ui.add_enabled(online, Button::new("New channel")).clicked() {
                action = Some(NavAction::Create);
            }
            if ui.add_enabled(online, Button::new("Join")).clicked() {
                action = Some(NavAction::Join);
            }
        });
        ui.add_space(10.0);
        ui.spacing_mut().item_spacing.y = 3.0;
        ScrollArea::vertical()
            .id_salt("navigation")
            .auto_shrink([false, false])
            .show_rows(ui, 27.0, self.rows.len(), |ui, range| {
                for index in range {
                    match &self.rows[index] {
                        NavRow::Heading(title) => {
                            ui.allocate_ui_with_layout(
                                vec2(ui.available_width(), 27.0),
                                Layout::left_to_right(Align::Center),
                                |ui| {
                                    ui.add_space(9.0);
                                    ui.label(caption(*title));
                                },
                            );
                        }
                        NavRow::Stream {
                            target,
                            title,
                            unread,
                            depth,
                            direct,
                            archived,
                        } => {
                            let indent = *depth as f32 * 12.0;
                            let active = selected == Some(target);
                            let prefix = if *direct { "@" } else { "#" };
                            let suffix = if *unread != 0 {
                                format!("  {unread}")
                            } else if *archived {
                                "  · archived".into()
                            } else {
                                String::new()
                            };
                            let response = ui
                                .allocate_ui_with_layout(
                                    vec2(ui.available_width(), 27.0),
                                    Layout::left_to_right(Align::Center)
                                        .with_main_align(Align::Min),
                                    |ui| {
                                        ui.add_space(indent);
                                        let label =
                                            RichText::new(format!("{prefix}  {title}{suffix}"))
                                                .color(if active || *unread != 0 {
                                                    TEXT
                                                } else {
                                                    MUTED
                                                });
                                        let label = if active || *unread != 0 {
                                            label.strong()
                                        } else {
                                            label
                                        };
                                        ui.add(
                                            Button::new(label)
                                                .min_size(vec2(ui.available_width(), 27.0))
                                                .frame(true)
                                                .frame_when_inactive(active)
                                                .selected(active)
                                                .truncate(),
                                        )
                                    },
                                )
                                .inner
                                .on_hover_text(title);
                            if response.clicked() {
                                action = Some(NavAction::Select(target.clone()));
                            }
                        }
                    }
                }
            });
        action
    }
}

pub(crate) fn sub_title(sub: &Subchannel) -> String {
    sub.path.as_deref().map_or_else(
        || format!("{} · {}", literal(&sub.name, false), short(&sub.id)),
        |path| literal(path, false),
    )
}

pub(crate) struct Inspector {
    pub tab: Detail,
    rows: Vec<InfoRow>,
}

struct InfoRow {
    title: String,
    summary: String,
    full: String,
    remove: Option<String>,
    copy: Option<String>,
}

impl Default for Inspector {
    fn default() -> Self {
        Self {
            tab: Detail::Members,
            rows: Vec::new(),
        }
    }
}

pub(crate) enum InfoAction {
    Close,
    Tab(Detail),
    Remove(String, String),
    Inspect(String, String),
}

impl Inspector {
    pub fn refresh(
        &mut self,
        group: Option<&Group>,
        details: Option<&Details>,
        names: &HashMap<String, String>,
    ) {
        self.rows = match self.tab {
            Detail::Members => {
                let Some(group) = group else {
                    self.rows.clear();
                    return;
                };
                let admin = group
                    .members
                    .iter()
                    .any(|m| m.me && m.role == api::Role::Admin);
                let mut rows: Vec<_> = group
                    .members
                    .iter()
                    .map(|m| member_row(m, names, admin))
                    .collect();
                rows.sort_unstable_by(|a, b| a.title.cmp(&b.title).then(a.full.cmp(&b.full)));
                rows
            }
            Detail::Tasks => match details {
                Some(Details::Tasks(tasks)) => tasks.iter().rev().map(task_row).collect(),
                _ => Vec::new(),
            },
            Detail::Leases => match details {
                Some(Details::Leases { contracts, quorums }) => contracts
                    .iter()
                    .flat_map(|c| lease_rows(c, names))
                    .chain(quorums.iter().flat_map(quorum_rows))
                    .collect(),
                _ => Vec::new(),
            },
        };
    }

    pub fn show(&self, ui: &mut Ui, loading: bool, error: Option<&str>) -> Option<InfoAction> {
        let mut action = None;
        ui.horizontal(|ui| {
            ui.label(RichText::new("Channel details").size(15.0).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .button("×")
                    .on_hover_text("Close channel details")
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
        ScrollArea::vertical()
            .id_salt(self.tab as u8)
            .auto_shrink([false, false])
            .show_rows(ui, 59.0, self.rows.len(), |ui, range| {
                for index in range {
                    let row = &self.rows[index];
                    ui.push_id(index, |ui| {
                        let width = ui.available_width();
                        let top_left = ui.next_widget_position();
                        let rect = egui::Rect::from_min_size(top_left, vec2(width, 59.0));
                        ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                            ui.set_width(width);
                            ui.set_min_height(59.0);
                            ui.horizontal(|ui| {
                                let has_menu = row.remove.is_some() || row.copy.is_some();
                                let menu = if has_menu { 34.0 } else { 0.0 };
                                if ui
                                    .add_sized(
                                        [width - menu, 24.0],
                                        Button::new(RichText::new(&row.title).strong())
                                            .frame(false)
                                            .truncate(),
                                    )
                                    .clicked()
                                {
                                    action = Some(InfoAction::Inspect(
                                        row.title.clone(),
                                        row.full.clone(),
                                    ));
                                }
                                if has_menu {
                                    ui.menu_button("···", |ui| {
                                        if let Some(key) = &row.copy
                                            && ui.button("Copy identity").clicked()
                                        {
                                            ui.ctx().copy_text(key.clone());
                                            ui.close();
                                        }
                                        if let Some(identity) = &row.remove
                                            && ui.button("Remove member…").clicked()
                                        {
                                            action = Some(InfoAction::Remove(
                                                identity.clone(),
                                                row.title.clone(),
                                            ));
                                            ui.close();
                                        }
                                    });
                                }
                            });
                            ui.add(egui::Label::new(caption(&row.summary)).truncate());
                        });
                    });
                }
            });
        action
    }
}

fn name<'a>(names: &'a HashMap<String, String>, key: &'a str) -> &'a str {
    names.get(key).map_or_else(|| short(key), String::as_str)
}

fn member_row(member: &Member, names: &HashMap<String, String>, admin: bool) -> InfoRow {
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
        summary: format!("{display_role} · {kind}"),
        full: format!(
            "{display_role} · {kind}\n\nIdentity\n{}\n\nAccountable owner\n{}\n\nHistory access · {}",
            member.identity,
            member.owner,
            if member.history == api::History::Full {
                "Full history"
            } else {
                "From admission"
            }
        ),
        remove: (admin && !member.me && !member.permanent).then(|| member.identity.clone()),
        copy: Some(member.identity.clone()),
    }
}

fn task_row(task: &Task) -> InfoRow {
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
        remove: None,
    }
}

fn lease_rows(contract: &Contract, names: &HashMap<String, String>) -> Vec<InfoRow> {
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
    }];
    for (resource, token) in &contract.tokens {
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
        rows.push(InfoRow {
            title: literal(resource, false),
            summary,
            full,
            remove: None,
            copy: None,
        });
    }
    rows
}

fn quorum_rows(quorum: &api::Quorum) -> Vec<InfoRow> {
    let state = if !quorum.conflicting.is_empty() {
        "Conflicting certificates"
    } else if quorum.reconfiguring {
        "Electorate changing"
    } else {
        match (
            quorum.outcome,
            quorum.tentative.is_some(),
            quorum.kind.as_str(),
        ) {
            (Some(true), _, _) => "Certified approval",
            (Some(false), _, _) => "Certified rejection",
            (None, true, _) => "Tentative decision",
            (None, false, "vote") => "Awaiting a vote certificate",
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
    if quorum.kind == "vote" {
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
        remove: None,
    }));
    rows
}

pub(crate) fn empty(ui: &mut Ui, heading: &str, description: &str) {
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.26).min(170.0));
        ui.label(RichText::new(heading).size(23.0).strong());
        ui.add_space(3.0);
        ui.label(caption(description));
    });
}

pub(crate) fn status(ui: &mut Ui, online: bool) {
    let (color, label) = if online {
        (ACCENT, "Daemon connected")
    } else {
        (WARNING, "Daemon offline")
    };
    let (rect, _) = ui.allocate_exact_size(vec2(7.0, 7.0), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), 3.5, color);
    ui.label(caption(label));
}
