//! Repository consent, local CLI selection and preview freshness.

use super::{Item, Target, cli, session, valid};
use crate::{
    reference::card,
    settings_window::rows,
    theme::{caption, literal},
};
use egui::{TextEdit, Ui};
use std::{path::PathBuf, time::Instant};

const DISCLOSURE: &str = "GitHub sees which references you preview and when. AiRC uses your active gh account for read-only requests.";

pub(crate) fn settings(ui: &mut Ui) {
    let Some(handle) = session(ui.ctx()) else {
        ui.label("GitHub previews require a desktop session.");
        return;
    };
    let mut s = handle.lock().unwrap();
    s.poll();
    rows::group(ui, |ui| {
        rows::title(ui, "GitHub CLI");
        ui.label(caption("Leave the path empty to find gh automatically, or enter the absolute path to the executable."));
        ui.add(
            TextEdit::singleline(&mut s.draft)
                .hint_text("Automatic")
                .desired_width(f32::INFINITY),
        );
        let path = (!s.draft.trim().is_empty()).then(|| PathBuf::from(s.draft.trim()));
        let changed = path != s.options.executable;
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(changed, egui::Button::new("Save path"))
                .clicked()
            {
                if path.as_deref().is_none_or(cli::executable) {
                    s.save(|options| options.executable = path);
                } else {
                    s.notice = Some("Enter an absolute path to an executable file.");
                }
            }
            if ui
                .add_enabled(
                    !changed && s.job.is_none(),
                    egui::Button::new("Check account"),
                )
                .clicked()
            {
                s.program = s.options.executable.clone().or_else(cli::discover);
                s.start(ui.ctx(), None);
            }
        });
        if let Some(path) = &s.program {
            if s.options.executable.is_none() {
                ui.label(caption(format!(
                    "Found {}",
                    literal(&path.display().to_string(), false)
                )));
            }
        } else {
            ui.label(caption(
                "gh was not found. Install GitHub CLI or specify its path.",
            ));
        }
        if let Some(login) = &s.login {
            ui.label(caption(format!("github.com · {}", literal(login, false))));
        }
        if s.job.is_some() {
            ui.label(caption("Checking GitHub…"));
        }
        if let Some(text) = s.notice {
            ui.label(caption(text));
        }
    });
    rows::group(ui, |ui| {
        rows::title(ui, "GitHub previews");
        ui.label(caption(DISCLOSURE));
        if s.viewer.is_none() {
            ui.label(caption(
                "Connect to a daemon to choose repositories for this identity.",
            ));
            return;
        }
        ui.label(caption(
            "Enabled repositories apply to this AiRC identity and daemon.",
        ));
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 136.).max(100.);
            ui.add(
                TextEdit::singleline(&mut s.repo)
                    .hint_text("owner/repository")
                    .desired_width(width),
            );
            let name = s.repo.trim().to_owned();
            if ui
                .add_enabled(
                    valid(&name) && !s.granted(&name),
                    egui::Button::new("Enable previews"),
                )
                .clicked()
            {
                s.grant(&name, true);
                if s.granted(&name) {
                    s.repo.clear();
                }
            }
        });
        let repos = s
            .options
            .repositories
            .iter()
            .filter(|grant| {
                s.viewer.as_ref().is_some_and(|(location, identity)| {
                    location == &grant.location && identity == &grant.identity
                })
            })
            .map(|grant| grant.repository.clone())
            .collect::<Vec<_>>();
        for repo in repos {
            ui.push_id(&repo, |ui| {
                rows::rule(ui);
                rows::wide_row(ui, &literal(&repo, false), "", 112., |ui| {
                    if ui.button("Disconnect").clicked() {
                        s.grant(&repo, false);
                    }
                });
                let last = s.cache.iter().find(|e| e.key.repository() == Some(&repo));
                if let Some(data) = last.and_then(|e| e.cached.as_ref()) {
                    ui.label(caption(format!(
                        "Last checked {}",
                        super::super::date(&data.data.captured)
                    )));
                }
                if let Some(error) = last.and_then(|e| e.error) {
                    ui.label(caption(error.message()));
                }
                let target = last.map(|e| e.key.clone());
                ui.horizontal_wrapped(|ui| {
                    if let Some(key) = target
                        && ui
                            .add_enabled(s.job.is_none(), egui::Button::new("Refresh now"))
                            .on_hover_text("Refresh the last preview for this repository")
                            .clicked()
                    {
                        s.start(ui.ctx(), Some(key));
                    }
                });
            });
        }
    });
}

pub(in crate::forge::preview) fn offer(ui: &mut Ui, target: &Target) {
    let Some(repo) = target.repository() else {
        return;
    };
    let Some(handle) = session(ui.ctx()) else {
        return;
    };
    let mut s = handle.lock().unwrap();
    if s.viewer.is_none() {
        return;
    }
    ui.label(caption(DISCLOSURE));
    if ui
        .link(format!("Enable GitHub previews for {repo}"))
        .clicked()
    {
        s.grant(repo, true);
        ui.ctx().request_repaint();
    }
    if let Some(text) = s.notice {
        ui.label(caption(text));
    }
}

pub(in crate::forge::preview) fn show(ui: &mut Ui, target: &Target, url: &str) -> bool {
    let Some(repo) = target.repository() else {
        return false;
    };
    let Some(handle) = session(ui.ctx()) else {
        return false;
    };
    let mut s = handle.lock().unwrap();
    if !s.granted(repo) {
        return false;
    }
    let key = target.cache_key();
    s.focus(Some(&key));
    let now = Instant::now();
    let entry = s.cache.iter().find(|e| e.key == key);
    let data = entry
        .and_then(|e| e.cached.as_ref())
        .map(|c| c.data.clone());
    let mut error = entry.and_then(|e| e.error);
    let due = entry.is_none_or(|e| now >= e.next);
    if s.retry.is_some_and(|at| at > now) && due {
        error = Some(cli::Error::Rate);
    } else if due && s.job.is_none() {
        s.start(ui.ctx(), Some(key.clone()));
        if let Some(job) = &mut s.job {
            job.hover = true;
        }
    }
    if s.program.is_none() {
        error = Some(cli::Error::Missing);
    }
    let file = matches!(target.item, Item::File { .. });
    let result = data
        .as_ref()
        .map(|snapshot| snapshot.show(ui, &target.item, url));
    if data.is_none() && !file {
        target.summary_header(ui);
    }
    if matches!(result, Some(Ok(false))) && !due && error.is_none() {
        return true;
    }
    let details = |ui: &mut Ui| {
        if let Some(Err(reason)) = result {
            ui.label(reason);
        }
        if let Some(e) = error {
            if data.is_some() {
                ui.strong("Outdated preview");
            }
            ui.label(caption(e.message()));
        } else if due {
            ui.label(caption(if data.is_some() {
                "Refreshing GitHub preview…"
            } else {
                "Loading from GitHub…"
            }));
        }
        if !file && let Some(data) = &data {
            data.snapshot_details(ui, &target.item);
        }
        ui.label(caption(format!("Open {}", literal(url, false))));
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    s.job.is_none() && s.retry.is_none_or(|at| at <= now),
                    egui::Link::new("Refresh now"),
                )
                .clicked()
            {
                s.start(ui.ctx(), Some(key));
            }
            if ui
                .link("Disconnect GitHub")
                .on_hover_text(format!("Stop GitHub previews for {repo}"))
                .clicked()
            {
                s.grant(repo, false);
                ui.ctx().request_repaint();
            }
        });
    };
    if file {
        ui.separator();
        details(ui);
    } else {
        card::body(ui, details);
    }
    true
}
