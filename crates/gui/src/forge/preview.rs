//! Read-only projections from GitHub or an offline snapshot chosen by the reader.

mod excerpt;
pub(crate) mod github;
#[cfg(test)]
mod study;
mod summary;

use super::{Forge, Provider, valid_part, valid_repo};
use crate::{
    picker::Pending,
    theme::{caption, literal},
};
use egui::{Context, Id, Ui};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Target {
    project: String,
    provider: &'static str,
    item: Item,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Item {
    File {
        revision: String,
        path: String,
        first: usize,
        last: usize,
    },
    Commit(String),
    Ticket(String),
    Branch(String),
}

fn hash(s: &str) -> bool {
    (7..=40).contains(&s.len()) && s.bytes().all(|c| c.is_ascii_hexdigit())
}

impl Forge {
    pub(crate) fn preview(&self, url: &str) -> Option<Target> {
        let base = self.base.as_str().trim_end_matches('/');
        let relative = url.strip_prefix(base)?.strip_prefix('/')?;
        let (location, fragment) = relative.split_once('#').unwrap_or((relative, ""));
        let path = location.strip_suffix("?plain=1").unwrap_or(location);
        let (project, rest, provider) = match self.provider {
            Provider::Github => {
                let (_, tail) = path.split_once('/')?;
                let (_, rest) = tail.split_once('/')?;
                (&path[..path.len() - rest.len() - 1], rest, "github")
            }
            Provider::Gitlab => {
                let (repo, rest) = path.split_once("/-/")?;
                (repo, rest, "gitlab")
            }
        };
        if !valid_repo(project, self.provider) {
            return None;
        }
        let (kind, value) = rest.split_once('/')?;
        let item = match kind {
            "commit" if hash(value) => Item::Commit(value.to_ascii_lowercase()),
            "tree" if value.split('/').all(valid_part) => Item::Branch(value.into()),
            "issues" | "pull" | "merge_requests"
                if value.bytes().all(|b| b.is_ascii_digit()) && value.parse::<u64>().ok()? > 0 =>
            {
                if (kind == "pull" && provider != "github")
                    || (kind == "merge_requests" && provider != "gitlab")
                {
                    return None;
                }
                Item::Ticket(rest.into())
            }
            "blob" => {
                let (rev, path) = value.split_once('/')?;
                if !(rev == "HEAD" || (rev.len() == 40 && hash(rev)))
                    || !path.split('/').all(valid_part)
                {
                    return None;
                }
                let range = fragment.strip_prefix('L')?;
                let (first, last) = range
                    .split_once(if provider == "github" { "-L" } else { "-" })
                    .unwrap_or((range, range));
                let (first, last) = (
                    first.parse::<u32>().ok()? as usize,
                    last.parse::<u32>().ok()? as usize,
                );
                if first == 0 || last < first {
                    return None;
                }
                Item::File {
                    revision: if rev == "HEAD" {
                        rev.into()
                    } else {
                        rev.to_ascii_lowercase()
                    },
                    path: path.into(),
                    first,
                    last,
                }
            }
            _ => return None,
        };
        Some(Target {
            project: format!("{base}/{project}"),
            provider,
            item,
        })
    }
}

#[derive(Clone, Deserialize)]
struct Snapshot {
    #[serde(skip)]
    remote: bool,
    version: u32,
    project: String,
    provider: String,
    captured: String,
    default: String,
    revision: String,
    trees: BTreeMap<String, BTreeMap<String, String>>,
    blobs: BTreeMap<String, Option<String>>,
    commits: BTreeMap<String, Commit>,
    branches: BTreeMap<String, Branch>,
    tickets: BTreeMap<String, Ticket>,
}

#[derive(Clone, Deserialize)]
struct Commit {
    unique: usize,
    subject: String,
    author: String,
    date: String,
    files: Option<usize>,
    added: Option<usize>,
    removed: Option<usize>,
}

#[derive(Clone, Deserialize)]
struct Branch {
    tip: String,
    ahead: Option<usize>,
    behind: Option<usize>,
}

#[derive(Clone, Deserialize)]
struct Ticket {
    #[serde(skip)]
    review: Option<String>,
    title: String,
    author: String,
    state: String,
    description: String,
    date: Option<String>,
    source: Option<String>,
    target: Option<String>,
    head: Option<String>,
    checks: Option<BTreeMap<String, String>>,
}

impl Snapshot {
    fn source(&self) -> &'static str {
        if self.remote {
            "GitHub"
        } else {
            "Local snapshot"
        }
    }

    fn load(file: &std::path::Path, target: &Target) -> Result<Self, &'static str> {
        use std::io::Read;
        const LIMIT: u64 = 32 << 20;
        let mut bytes = Vec::new();
        let invalid = "Choose a valid AiRC preview snapshot (up to 32 MiB).";
        if !file.is_file() {
            return Err(invalid);
        }
        std::fs::File::open(file)
            .and_then(|f| f.take(LIMIT + 1).read_to_end(&mut bytes))
            .map_err(|_| invalid)?;
        if bytes.len() as u64 > LIMIT {
            return Err(invalid);
        }
        let data: Self = serde_json::from_slice(&bytes).map_err(|_| invalid)?;
        if data.version != 1 || data.revision.len() != 40 || !hash(&data.revision) {
            return Err(invalid);
        }
        if data.project != target.project || data.provider != target.provider {
            return Err("The snapshot belongs to a different forge or repository.");
        }
        Ok(data)
    }

    fn commit(&self, short: &str) -> Option<(&str, &Commit)> {
        let mut matches = self
            .commits
            .range(short.to_owned()..)
            .take_while(|(id, _)| id.starts_with(short));
        let (id, commit) = matches.next()?;
        (id.len() == 40 && hash(id) && commit.unique <= short.len() && matches.next().is_none())
            .then_some((id, commit))
    }

    /// Return whether the snapshot controls should be visible.
    fn show(&self, ui: &mut Ui, item: &Item, url: &str) -> Result<bool, &'static str> {
        match item {
            Item::File {
                revision,
                path,
                first,
                last,
            } => {
                let rev = if revision == "HEAD" {
                    &self.revision
                } else {
                    revision
                };
                ui.horizontal_wrapped(|ui| {
                    ui.strong(path.rsplit('/').next().unwrap_or(path));
                    ui.label(if first == last {
                        first.to_string()
                    } else {
                        format!("{first}–{last}")
                    });
                    ui.label(
                        egui::RichText::new(&rev[..10])
                            .monospace()
                            .color(crate::theme::accent()),
                    );
                });
                ui.label(caption(path).monospace());
                if revision == "HEAD" {
                    ui.label(caption(format!(
                        "{} · Review revision unknown",
                        plain(&self.default)
                    )));
                }
                let tree = self
                    .trees
                    .get(rev)
                    .ok_or("This revision is absent from the snapshot.")?;
                let blob = tree.get(path).ok_or("No regular file at this path.")?;
                let file = self
                    .blobs
                    .get(blob)
                    .and_then(Option::as_deref)
                    .ok_or("Binary, oversized or unavailable file.")?;
                ui.add_space(4.);
                excerpt::show(ui, path, file, *first, *last)?;
                let pinned = if revision == "HEAD" {
                    let route = url
                        .strip_prefix(&self.project)
                        .ok_or("Repository mismatch.")?;
                    format!(
                        "{}{}",
                        self.project,
                        route.replacen("/blob/HEAD/", &format!("/blob/{rev}/"), 1)
                    )
                } else {
                    url.to_owned()
                };
                ui.add_space(4.);
                ui.horizontal_wrapped(|ui| {
                    if ui.link("Open this revision").clicked() {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(pinned));
                    }
                    if revision != "HEAD" {
                        ui.label(caption("Pinned revision"));
                    }
                    ui.label(caption(plain(&self.project)));
                });
            }
            _ => return self.summary(ui, item, url),
        }
        ui.label(caption(format!(
            "{} · {}",
            self.source(),
            date(&self.captured)
        )));
        Ok(true)
    }
}

fn date(s: &str) -> String {
    s.parse::<jiff::Timestamp>().map_or_else(
        |_| plain(s),
        |t| t.strftime("%-d %b %Y at %H:%M UTC").to_string(),
    )
}

fn plain(s: &str) -> String {
    let end = s.floor_char_boundary(s.len().min(768));
    let mut text = literal(&s[..end], false);
    if end < s.len() {
        text.push('…');
    }
    text
}

// One index at a time. A worker finishing after the reader switches
// identities or replaces an index can only write to the discarded slot.
#[derive(Default)]
struct Index {
    picker: Option<(Target, Pending)>,
    loading: Option<Target>,
    loaded: Option<Arc<Snapshot>>,
    error: Option<(Target, &'static str)>,
}

type Slot = Arc<Mutex<Index>>;
fn key() -> Id {
    Id::unique("forge-preview-index")
}
fn index(ctx: &Context) -> Slot {
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Slot>(key()).clone())
}
pub(crate) fn clear(ctx: &Context) {
    ctx.data_mut(|d| d.remove::<Slot>(key()));
}

pub(crate) fn poll(ctx: &Context) {
    github::finish_frame(ctx);
    let Some(slot) = ctx.data(|d| d.get_temp::<Slot>(key())) else {
        return;
    };
    let (target, path) = {
        let mut state = slot.lock().unwrap();
        let Some(choice) = state.picker.as_ref().and_then(|(_, p)| p.poll()) else {
            return;
        };
        let (target, _) = state.picker.take().unwrap();
        let Some(path) = choice else { return };
        state.loading = Some(target.clone());
        state.loaded = None;
        (target, path)
    };
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let result = Snapshot::load(&path, &target);
        let mut state = slot.lock().unwrap();
        state.loading = None;
        match result {
            Ok(data) => state.loaded = Some(Arc::new(data)),
            Err(error) => state.error = Some((target, error)),
        }
        drop(state);
        ctx.request_repaint();
    });
}

impl Target {
    fn same_project(&self, t: &Self) -> bool {
        self.provider == t.provider && self.project == t.project
    }
    pub fn hover(&self, response: &egui::Response, url: &str) {
        let layout = if matches!(self.item, Item::File { .. }) {
            crate::reference::Layout::File
        } else {
            crate::reference::Layout::Card
        };
        crate::reference::hover_menu(
            response,
            layout,
            |ui| {
                if github::show(ui, self, url) {
                    return;
                }
                let slot = index(ui.ctx());
                let (data, error, busy) = {
                    let state = slot.lock().unwrap();
                    (
                        state
                            .loaded
                            .clone()
                            .filter(|s| s.provider == self.provider && s.project == self.project),
                        state
                            .error
                            .as_ref()
                            .filter(|(t, _)| self.same_project(t))
                            .map(|(_, e)| *e),
                        state.loading.is_some() || state.picker.is_some(),
                    )
                };
                let file = matches!(self.item, Item::File { .. });
                let result = data.as_ref().map(|data| data.show(ui, &self.item, url));
                if matches!(result, Some(Ok(false))) && error.is_none() && !busy {
                    return;
                }
                if !file && !matches!(result, Some(Ok(_))) {
                    self.summary_header(ui);
                }
                let details = |ui: &mut Ui| {
                    if let Some(Err(reason)) = result {
                        ui.label(reason);
                    }
                    if busy {
                        ui.label("Loading snapshot…");
                    } else if let Some(error) = error {
                        ui.label(error);
                    }
                    if !file && let Some(data) = &data {
                        data.snapshot_details(ui, &self.item);
                    }
                    ui.label(caption(format!("Open {}", literal(url, false))));
                    if !busy {
                        github::offer(ui, self);
                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .link(if data.is_some() {
                                    "Replace snapshot…"
                                } else {
                                    "Load preview snapshot…"
                                })
                                .clicked()
                                && let Some(picker) =
                                    Pending::file_named(ui.ctx(), "Choose an AiRC preview snapshot")
                            {
                                let mut state = slot.lock().unwrap();
                                state.error = None;
                                state.picker = Some((self.clone(), picker));
                            }
                            if data.is_some() && ui.link("Forget snapshot").clicked() {
                                clear(ui.ctx());
                            }
                        });
                    }
                };
                if file {
                    ui.separator();
                    details(ui);
                } else {
                    crate::reference::card::body(ui, details);
                }
            },
            |ui| {
                if let Item::Commit(hash) = &self.item
                    && crate::icons::Icon::Copy
                        .menu_item(ui, "Copy commit hash")
                        .clicked()
                {
                    ui.ctx().copy_text(hash.to_owned());
                    ui.close();
                }
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const SHA: &str = "1a1e038452e76fdb54a1dd18a2b2e9fa65a79f37";
    fn forge(provider: Provider) -> Forge {
        Forge::new(&airc_api::api::Forge {
            provider,
            base_url: "https://example.org".into(),
            repository: Some("org/project".into()),
        })
        .unwrap()
    }
    #[test]
    fn previews_preserve_provider_origin_revision_and_disjoint_ranges() {
        for (provider, section, anchor) in [
            (Provider::Github, "", "L2-L7"),
            (Provider::Gitlab, "-/", "L2-7"),
        ] {
            let f = forge(provider);
            let url =
                format!("https://example.org/org/project/{section}blob/{SHA}/src/main.rs#{anchor}");
            assert_eq!(
                f.preview(&url).unwrap().item,
                Item::File {
                    revision: SHA.into(),
                    path: "src/main.rs".into(),
                    first: 2,
                    last: 7
                }
            );
            for bad in [
                url.replace(".org/", ".org.fake/"),
                url.replace(SHA, "main"),
                url.replace("src/", "../"),
                url.replace("src/", "%2e%2e/"),
            ] {
                assert!(f.preview(&bad).is_none());
            }
            let reference = f.first("src/main.rs:4–12,29,31-35,41–46").unwrap();
            let ranges = std::iter::once(reference.url)
                .chain(reference.lines.into_iter().map(|(_, url)| url))
                .map(|url| {
                    let Item::File {
                        first,
                        last,
                        revision,
                        ..
                    } = f.preview(&url).unwrap().item
                    else {
                        panic!()
                    };
                    assert_eq!(revision, "HEAD");
                    (first, last)
                })
                .collect::<Vec<_>>();
            assert_eq!(ranges, [(4, 12), (29, 29), (31, 35), (41, 46)]);
        }
    }
    #[test]
    fn abbreviations_must_be_unique_in_the_index_and_the_repository() {
        let mut data:Snapshot=serde_json::from_value(serde_json::json!({"version":1,"captured":"today","provider":"github","project":"https://example.org/org/project","default":"main","revision":SHA,"blobs":{},"trees":{},"branches":{},"tickets":{},"commits":{(SHA):{"unique":8,"date":"today","subject":"test","author":"reader"}}})).unwrap();
        assert!(data.commit(&SHA[..7]).is_none());
        assert_eq!(data.commit(&SHA[..8]).unwrap().0, SHA);
        let other = serde_json::from_value(
            serde_json::json!({"unique":8,"date":"today","subject":"another","author":"reader"}),
        )
        .unwrap();
        data.commits.insert(format!("{}0", &SHA[..39]), other);
        assert!(data.commit(&SHA[..8]).is_none());
        assert!(data.commit(SHA).is_some());
    }
    #[test]
    fn a_snapshot_is_scoped_to_its_forge_and_never_substitutes_a_missing_revision() {
        let sample = serde_json::json!({
            "version":1,"captured":"2026-12-12T12:31:00Z","provider":"github","project":"https://example.org/org/project",
            "default":"main","revision":SHA,"blobs":{"text":"old content"},"trees":{(SHA):{"file.rs":"text"}},
            "branches":{"main":{"tip":SHA,"ahead":0,"behind":0}},
            "commits":{(SHA):{"unique":7,"date":"2026-12-12T12:30:00Z","subject":"Subject","author":"Reviewer"}},
            "tickets":{"issues/12":{"title":"Issue","state":"Open","author":"Kai","description":"title"},
                "pull/12":{"title":"PR","state":"Open","author":"Rosa","description":"Change","source":"dev","target":"main","head":SHA,"checks":{"Lint":"passed"}}}
        });
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), sample.to_string()).unwrap();
        let f = forge(Provider::Github);
        let base = "https://example.org/org/project";
        let target = |route: &str| f.preview(&format!("{base}/{route}")).unwrap();
        let mut t = target("blob/HEAD/file.rs#L1");
        let data = Snapshot::load(file.path(), &t).unwrap();
        t.project.push_str("-other");
        assert!(Snapshot::load(file.path(), &t).is_err());
        t.project = base.into();
        t.provider = "gitlab";
        assert!(Snapshot::load(file.path(), &t).is_err());
        let ctx = Context::default();
        crate::theme::install(&ctx);
        let mut output = ctx.run_ui(Default::default(), |ui| {
            for route in [
                "blob/HEAD/file.rs#L1",
                &format!("blob/{}/file.rs#L1", SHA.to_ascii_uppercase()),
                "commit/1a1e038",
                "issues/12",
                "pull/12",
                "tree/main",
            ] {
                data.show(ui, &target(route).item, &format!("{base}/{route}"))
                    .unwrap();
            }
            let route = format!("blob/{}/file.rs#L1", "a".repeat(40));
            assert_eq!(
                data.show(ui, &target(&route).item, &format!("{base}/{route}")),
                Err("This revision is absent from the snapshot.")
            );
        });
        output.textures_delta.clear();
    }

    #[test]
    #[ignore]
    fn render_snapshot() {
        let url = format!(
            "https://github.com/hugoferreira/airc/blob/{SHA}/crates/daemon/src/server/join.rs#L242-L244"
        );
        let target = Forge::new(&airc_api::api::Forge {
            provider: Provider::Github,
            base_url: "https://github.com".into(),
            repository: Some("hugoferreira/airc".into()),
        })
        .unwrap()
        .preview(&url)
        .unwrap();
        let data = Snapshot::load(
            std::path::Path::new(&std::env::var("AIRC_SNAPSHOT").unwrap()),
            &target,
        )
        .unwrap();
        let image = crate::icons::inspector::render(egui::vec2(645., 382.), None, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                data.show(ui, &target.item, &url).unwrap();
            });
        });
        image
            .save(std::env::var("AIRC_PREVIEW_IMAGE").unwrap())
            .unwrap();
    }
}
