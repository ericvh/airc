//! Read-only forge cards shared by GitHub and offline snapshots.

use super::{Item, Snapshot, Target, Ticket, date, hash, plain};
use crate::{
    icons::Icon,
    reference::card::{self, GREEN, meta},
    theme::{self, MUTED, PROSE},
};
use egui::{RichText, Ui};
use std::collections::BTreeMap;

const CHECK_LIMIT: usize = 10;

fn project(url: &str) -> String {
    let short = url
        .strip_prefix("https://github.com/")
        .or_else(|| url.strip_prefix("https://gitlab.com/"));
    plain(short.unwrap_or(url))
}

fn time(s: &str, format: &str) -> String {
    s.parse::<jiff::Timestamp>()
        .map_or_else(|_| plain(s), |t| t.strftime(format).to_string())
}

fn ticket_date(s: &str) -> String {
    s.parse::<jiff::civil::Date>().map_or_else(
        |_| time(s, "%-d %b %Y"),
        |d| d.strftime("%-d %b %Y").to_string(),
    )
}

fn ticket_label(id: &str) -> (Icon, String) {
    let (kind, number) = id.split_once('/').expect("validated ticket route");
    match kind {
        "issues" => (Icon::Issue, format!("Issue #{number}")),
        "pull" => (Icon::ChangeRequest, format!("Pull request #{number}")),
        _ => (Icon::ChangeRequest, format!("Merge request !{number}")),
    }
}

impl Target {
    pub(super) fn title(&self, ui: &mut Ui) {
        let (icon, title) = match &self.item {
            Item::Commit(_) => (Icon::Commit, "Commit".into()),
            Item::Branch(branch) => (Icon::Branch, plain(branch)),
            Item::Ticket(id) => ticket_label(id),
            Item::File {
                path, first, last, ..
            } => {
                let name = plain(path.rsplit('/').next().unwrap_or(path));
                let lines = if first == last {
                    first.to_string()
                } else {
                    format!("{first}–{last}")
                };
                (crate::forge::Kind::File.icon(), format!("{name}:{lines}"))
            }
        };
        card::icon(ui, icon);
        ui.label(card::bold(title));
        if let Item::Commit(id) = &self.item {
            ui.label(card::code(ui, &id[..id.len().min(10)]))
                .on_hover_text(id);
        }
        ui.label(meta(ui, project(&self.project)));
    }

    // The destination is still useful when no local snapshot covers the target.
    pub(super) fn summary_header(&self, ui: &mut Ui) {
        card::header(ui, |ui| self.title(ui));
    }
}

// The full URL, snapshot controls and individual checks stay available on demand.
fn snapshot_link(ui: &mut Ui, url: &str, label: &str) -> bool {
    let id = ui.make_persistent_id(("snapshot-details", url));
    let mut open = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or_default();
    let galley = egui::WidgetText::from(meta(ui, label)).into_galley(
        ui,
        Some(egui::TextWrapMode::Wrap),
        ui.available_width(),
        egui::TextStyle::Small,
    );
    if ui.cursor().left() > ui.min_rect().left() {
        ui.add_space((ui.available_size_before_wrap().x - galley.size().x - 1.).max(0.));
    }
    let response = ui.link(galley);
    if response
        .on_hover_text(format!(
            "Preview details and controls\n{}",
            theme::literal(url, false)
        ))
        .clicked()
    {
        open = !open;
        ui.data_mut(|d| d.insert_temp(id, open));
    }
    open
}

impl Ticket {
    fn results(&self) -> Option<(&str, &BTreeMap<String, String>)> {
        let head = self.head.as_deref()?;
        let checks = self.checks.as_ref()?;
        (head.len() == 40 && hash(head) && !checks.is_empty()).then_some((head, checks))
    }
}

fn checks(ui: &mut Ui, head: &str, results: &BTreeMap<String, String>) {
    let n = results.len();
    let noun = if n == 1 { "check" } else { "checks" };
    // Bound work per frame, including for unusually large imported check maps.
    if n > CHECK_LIMIT {
        ui.label(meta(ui, format!("{n} checks")));
    } else if results
        .values()
        .all(|result| result.eq_ignore_ascii_case("passed"))
    {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(12., 12.), egui::Sense::hover());
        Icon::Check.paint(ui.painter(), rect.center(), 12., GREEN);
        ui.label(meta(ui, format!("{n} {noun} passed")).color(GREEN));
    } else {
        let failed = results
            .values()
            .filter(|result| result.eq_ignore_ascii_case("failed"))
            .count();
        if failed > 0 {
            ui.label(meta(ui, format!("{failed} of {n} {noun} failed")).color(theme::ERROR));
        } else {
            ui.label(meta(ui, format!("{n} {noun}")));
        }
    }
    ui.label(meta(ui, "at"));
    ui.label(card::code(ui, &head[..10]).color(PROSE))
        .on_hover_text(head);
}

impl Snapshot {
    pub(super) fn summary(
        &self,
        ui: &mut Ui,
        item: &Item,
        url: &str,
    ) -> Result<bool, &'static str> {
        let repo = project(&self.project);
        let mut expanded = false;
        match item {
            Item::Commit(short) => {
                let (id, c) = self
                    .commit(short)
                    .ok_or("Commit unavailable or abbreviation ambiguous.")?;
                card::header(ui, |ui| {
                    card::icon(ui, Icon::Commit);
                    ui.label(card::bold("Commit"));
                    ui.label(meta(ui, repo));
                });
                card::body(ui, |ui| {
                    card::prose(ui, plain(&c.subject), true);
                    ui.label(meta(
                        ui,
                        format!("{} · {}", plain(&c.author), date(&c.date)),
                    ));
                    ui.label(card::code(ui, id));
                });
                card::footer(ui, |ui| {
                    if let Some(files) = c.files {
                        let noun = if files == 1 { "file" } else { "files" };
                        ui.label(meta(ui, format!("{files} {noun} changed")));
                    }
                    if let Some(n) = c.added {
                        ui.label(meta(ui, format!("+{n}")).color(GREEN));
                    }
                    if let Some(n) = c.removed {
                        ui.label(meta(ui, format!("−{n}")).color(theme::ERROR));
                    }
                    expanded = snapshot_link(ui, url, self.source());
                });
            }
            Item::Branch(branch) => {
                let b = self.branches.get(branch).ok_or("Branch unavailable.")?;
                let commit = self.commits.get(&b.tip);
                card::header(ui, |ui| {
                    card::icon(ui, Icon::Branch);
                    ui.label(RichText::new(plain(branch)).monospace().color(PROSE));
                });
                card::body(ui, |ui| {
                    let tip_time = time(&self.captured, "%H:%M UTC");
                    ui.label(meta(ui, format!("{repo} · Tip at {tip_time}")));
                    if let Some(c) = commit {
                        card::prose(ui, plain(&c.subject), true);
                    }
                    ui.horizontal_wrapped(|ui| {
                        let tip = if hash(&b.tip) {
                            &b.tip[..b.tip.len().min(10)]
                        } else {
                            &b.tip
                        };
                        ui.label(card::code(ui, plain(tip)))
                            .on_hover_text(plain(&b.tip));
                        if let Some(c) = commit {
                            ui.label(meta(ui, plain(&c.author)).color(PROSE))
                                .on_hover_text(date(&c.date));
                        }
                    });
                });
                card::footer(ui, |ui| {
                    if let (Some(a), Some(d)) = (b.ahead, b.behind) {
                        ui.label(
                            meta(ui, format!("{a} ahead"))
                                .family(theme::bold_family())
                                .color(PROSE),
                        );
                        ui.label(meta(ui, format!("·  {d} behind")));
                        ui.label(card::code(ui, plain(&self.default)).color(MUTED));
                    }
                    expanded = snapshot_link(ui, url, self.source());
                });
            }
            Item::Ticket(id) => {
                let t = self
                    .tickets
                    .get(id)
                    .ok_or("No description cached for this reference.")?;
                let (icon, label) = ticket_label(id);
                card::header(ui, |ui| {
                    card::icon(ui, icon);
                    ui.label(card::bold(label));
                    card::badge(ui, &plain(&t.state));
                });
                let change = icon == Icon::ChangeRequest;
                card::body(ui, |ui| {
                    card::prose(ui, plain(&t.title), true);
                    let mut byline = format!("{} · {repo}", plain(&t.author));
                    if let Some(created) = &t.date {
                        byline.push_str(&format!(" · {}", ticket_date(created)));
                    }
                    ui.label(meta(ui, byline));
                    if change && let (Some(source), Some(target)) = (&t.source, &t.target) {
                        ui.label(
                            card::code(ui, format!("{} → {}", plain(source), plain(target)))
                                .color(PROSE),
                        );
                    }
                    if let Some(review) = &t.review {
                        ui.label(meta(ui, review));
                    }
                    if !t.description.is_empty() {
                        card::prose(ui, plain(&t.description), false);
                    }
                });
                card::footer(ui, |ui| {
                    let cached = time(&self.captured, "%H:%M UTC");
                    if change && let Some((head, results)) = t.results() {
                        checks(ui, head, results);
                        expanded = snapshot_link(ui, url, &format!("Cached {cached}"));
                    } else {
                        let provider = if self.provider == "github" {
                            "GitHub"
                        } else {
                            "GitLab"
                        };
                        expanded =
                            snapshot_link(ui, url, &format!("{provider} · Cached at {cached}"));
                    }
                });
            }
            Item::File { .. } => unreachable!("files render a source excerpt"),
        }
        Ok(expanded)
    }

    pub(super) fn snapshot_details(&self, ui: &mut Ui, item: &Item) {
        ui.label(meta(
            ui,
            format!("{} · {}", self.source(), date(&self.captured)),
        ));
        if let Item::Ticket(id) = item
            && !id.starts_with("issues/")
            && let Some((head, checks)) = self.tickets.get(id).and_then(Ticket::results)
        {
            ui.label(meta(ui, format!("Checks for {head}")));
            for (check, result) in checks.iter().take(CHECK_LIMIT) {
                ui.label(format!("{} · {}", plain(check), plain(result)));
            }
            if checks.len() > CHECK_LIMIT {
                ui.label(meta(
                    ui,
                    format!("{} more checks", checks.len() - CHECK_LIMIT),
                ));
            }
        }
    }
}
