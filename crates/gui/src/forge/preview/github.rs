//! Reader-side GitHub previews. Only an open preview or an explicit action
//! may start a lookup. A session owns one worker result and a bounded cache.

mod cli;
mod fetch;
#[cfg(test)]
mod tests;
mod ui;

use super::{Item, Provider, Target, valid_repo};
use crate::settings::{DaemonLocation, Settings};
use airc_state::{Paths, settings::SettingsFile};
use cli::{Client, Error};
use egui::{Context, Id};
use fetch::Cached;
use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

pub(crate) use ui::settings;
pub(super) use ui::{offer, show};

const ORIGIN: &str = "https://github.com/";
const CAPACITY: usize = 24;

#[derive(Default, Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Options {
    #[serde(skip_serializing_if = "Option::is_none")]
    executable: Option<PathBuf>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    repositories: Vec<Grant>,
}

impl Options {
    pub(crate) fn is_empty(&self) -> bool {
        self.executable.is_none() && self.repositories.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Grant {
    location: DaemonLocation,
    identity: String,
    repository: String,
}

fn valid(repo: &str) -> bool {
    repo.len() <= 256 && valid_repo(repo, Provider::Github)
}

impl Target {
    fn repository(&self) -> Option<&str> {
        let repo = self.project.strip_prefix(ORIGIN)?;
        (self.provider == "github" && valid(repo)).then_some(repo)
    }

    // The selected lines are a view on the blob, never part of the lookup.
    fn cache_key(&self) -> Self {
        let mut key = self.clone();
        if let Item::File { first, last, .. } = &mut key.item {
            *first = 1;
            *last = 1;
        }
        key
    }

    fn lifetime(&self) -> Duration {
        Duration::from_secs(match &self.item {
            Item::Ticket(id) if id.starts_with("issues/") => 60,
            Item::File { revision, .. } if revision != "HEAD" => 600,
            Item::Commit(id) if id.len() == 40 => 600,
            _ => 30,
        })
    }
}

struct Entry {
    key: Target,
    cached: Option<Cached>,
    error: Option<Error>,
    next: Instant,
    refresh_on_entry: bool,
}

struct Job {
    target: Option<Target>,
    cancelled: Arc<AtomicBool>,
    result: mpsc::Receiver<(Instant, Result<Answer, Error>)>,
    hover: bool,
    refresh_on_entry: bool,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
    }
}

struct Answer {
    login: String,
    data: Option<Cached>,
}

struct Session {
    paths: Paths,
    options: Options,
    viewer: Option<(DaemonLocation, String)>,
    program: Option<PathBuf>,
    login: Option<String>,
    notice: Option<&'static str>,
    draft: String,
    repo: String,
    cache: VecDeque<Entry>,
    job: Option<Job>,
    active: Option<Target>,
    seen: bool,
    retry: Option<Instant>,
}

type Handle = Arc<Mutex<Session>>;

fn key() -> Id {
    Id::unique("github-preview-session")
}
fn session(ctx: &Context) -> Option<Handle> {
    ctx.data(|d| d.get_temp(key()))
}

pub(crate) fn install(ctx: &Context, paths: Paths, options: Options) {
    let program = options.executable.clone().or_else(cli::discover);
    let draft = options
        .executable
        .as_ref()
        .map_or_default(|p| p.display().to_string());
    let state = Session {
        paths,
        options,
        viewer: None,
        program,
        login: None,
        notice: None,
        draft,
        repo: String::new(),
        cache: VecDeque::new(),
        job: None,
        active: None,
        seen: false,
        retry: None,
    };
    ctx.data_mut(|d| d.insert_temp(key(), Arc::new(Mutex::new(state))));
}

#[cfg(test)]
pub(crate) fn sample(ctx: &Context, paths: &Paths, identity: &str) {
    let location = DaemonLocation::Local {
        directory: paths.dir.clone(),
    };
    let options = Options {
        executable: Some("/opt/homebrew/bin/gh".into()),
        repositories: vec![Grant {
            location: location.clone(),
            identity: identity.into(),
            repository: "hugoferreira/airc".into(),
        }],
    };
    install(ctx, paths.clone(), options);
    select(ctx, location, identity);
}

pub(crate) fn select(ctx: &Context, location: DaemonLocation, identity: &str) {
    if let Some(handle) = session(ctx) {
        let mut s = handle.lock().unwrap();
        s.reset();
        s.viewer = Some((location, identity.to_owned()));
        s.repo.clear();
    }
}

pub(crate) fn hide(ctx: &Context) {
    if let Some(handle) = session(ctx) {
        handle.lock().unwrap().focus(None);
    }
}

pub(crate) fn invalidate(ctx: &Context) {
    if let Some(handle) = session(ctx) {
        handle.lock().unwrap().reset();
    }
}

// A new timeline position can include a bridge push. Expire mutable refs
// without parsing a participant's text or starting any background request.
pub(crate) fn activity(ctx: &Context, stream: &crate::daemon::Stream) {
    let Some(forge) = crate::forge::Links::get(ctx, &stream.channel, stream.sub.as_deref()) else {
        return;
    };
    let Some(repo) = &forge.repository else {
        return;
    };
    if forge.provider != Provider::Github || forge.base.as_str() != ORIGIN {
        return;
    }
    if let Some(handle) = session(ctx) {
        let mut s = handle.lock().unwrap();
        s.expire_moving(repo);
    }
}

// Called after all visible previews have had a chance to register this frame.
pub(super) fn finish_frame(ctx: &Context) {
    if let Some(handle) = session(ctx) {
        let mut s = handle.lock().unwrap();
        if !std::mem::take(&mut s.seen) {
            s.focus(None);
        }
    }
}

impl Session {
    fn expire_moving(&mut self, repo: &str) {
        let matches_repo = |key: &Target| {
            key.repository() == Some(repo)
                && (matches!(key.item, Item::Branch(_))
                    || matches!(&key.item, Item::File { revision, .. } if revision=="HEAD"))
        };
        for entry in &mut self.cache {
            if matches_repo(&entry.key) && entry.error.is_none() {
                entry.refresh_on_entry = true;
            }
        }
        if let Some(job) = &mut self.job
            && job.target.as_ref().is_some_and(matches_repo)
        {
            job.refresh_on_entry = true;
        }
    }

    fn focus(&mut self, key: Option<&Target>) {
        // Apply completed access denials before dropping an obsolete job.
        self.poll();
        self.seen = key.is_some();
        if self.active.as_ref() == key {
            return;
        }
        if self
            .job
            .as_ref()
            .is_some_and(|job| job.hover && job.target.as_ref() != key)
        {
            self.job = None;
        }
        self.active = key.cloned();
        if let Some(entry) = self.cache.iter_mut().find(|entry| Some(&entry.key) == key)
            && std::mem::take(&mut entry.refresh_on_entry)
        {
            entry.next = Instant::now();
        }
    }

    fn reset(&mut self) {
        self.job = None;
        self.active = None;
        self.cache.clear();
        self.login = None;
        self.notice = None;
        self.retry = None;
    }

    fn granted(&self, repo: &str) -> bool {
        self.viewer.as_ref().is_some_and(|(location, identity)| {
            self.options
                .repositories
                .iter()
                .any(|g| &g.location == location && &g.identity == identity && g.repository == repo)
        })
    }

    fn save(&mut self, change: impl FnOnce(&mut Options)) -> bool {
        let mut updated = None;
        let result = Settings::update(&self.paths, |s| {
            change(&mut s.github);
            updated = Some(s.github.clone());
        });
        if result.is_err() {
            self.notice = Some("Could not save GitHub settings.");
            return false;
        }
        let next = updated.unwrap();
        if next.executable != self.options.executable {
            self.reset();
            self.program = next.executable.clone().or_else(cli::discover);
        }
        self.options = next;
        self.notice = None;
        true
    }

    fn grant(&mut self, repository: &str, enable: bool) {
        let Some((location, identity)) = self.viewer.clone() else {
            return;
        };
        if !valid(repository) {
            return;
        }
        let grant = Grant {
            location,
            identity,
            repository: repository.to_owned(),
        };
        if !enable {
            self.job = None;
            self.cache
                .retain(|e| e.key.repository() != Some(repository));
            self.options.repositories.retain(|g| g != &grant);
        }
        self.save(|options| {
            options.repositories.retain(|g| g != &grant);
            if enable {
                options.repositories.push(grant);
            }
        });
    }

    fn start(&mut self, ctx: &Context, target: Option<Target>) {
        if self.job.is_some() || self.retry.is_some_and(|at| at > Instant::now()) {
            return;
        }
        if let Some(t) = &target
            && !t.repository().is_some_and(|r| self.granted(r))
        {
            return;
        }
        let Some(program) = self.program.clone() else {
            self.notice = Some(Error::Missing.message());
            return;
        };
        let (tx, result) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        self.job = Some(Job {
            target: target.clone(),
            hover: false,
            refresh_on_entry: false,
            cancelled: cancelled.clone(),
            result,
        });
        let previous = self
            .cache
            .iter()
            .find(|e| Some(&e.key) == target.as_ref())
            .and_then(|e| e.cached.clone());
        let login = self.login.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let client = Client::new(&program, &cancelled);
            let answer = (|| {
                let account = client.get("user", None)?.json()?;
                let user = account["login"]
                    .as_str()
                    .filter(|name| !name.is_empty() && name.len() <= 100)
                    .ok_or(Error::Denied)?;
                let data = if let Some(target) = target {
                    if login.as_deref().is_some_and(|name| name != user) {
                        return Err(Error::Denied);
                    }
                    let value = match client.fetch(&target, previous.as_ref()) {
                        Err(Error::Unchanged) => {
                            let mut old = previous.ok_or(Error::Invalid)?;
                            Arc::make_mut(&mut old.data).captured =
                                jiff::Timestamp::now().to_string();
                            old
                        }
                        other => other?,
                    };
                    Some(value)
                } else {
                    None
                };
                Ok(Answer {
                    login: user.into(),
                    data,
                })
            })();
            if tx.send((Instant::now(), answer)).is_ok() {
                ctx.request_repaint();
            }
        });
    }

    fn poll(&mut self) {
        let Some(job) = self.job.as_ref() else { return };
        let (finished, result) = match job.result.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => (Instant::now(), Err(Error::Offline)),
            Ok(r) => r,
        };
        let refresh_on_entry = job.refresh_on_entry;
        let target = job.target.clone();
        self.job = None;
        let now = Instant::now();
        let (cached, error) = match result {
            Ok(answer) => {
                if self.login.as_ref() != Some(&answer.login) {
                    self.cache.clear();
                }
                self.login = Some(answer.login);
                self.notice = None;
                (answer.data, None)
            }
            Err(e) => {
                if e == Error::Denied {
                    self.login = None;
                    self.cache.clear();
                }
                if e == Error::Rate {
                    self.retry = Some(now + Duration::from_secs(60));
                }
                self.notice = Some(e.message());
                let stale = matches!(e, Error::Offline | Error::Rate)
                    .then(|| {
                        self.cache
                            .iter()
                            .find(|entry| Some(&entry.key) == target.as_ref())
                            .and_then(|entry| entry.cached.clone())
                    })
                    .flatten();
                (stale, Some(e))
            }
        };
        let Some(key) = target else { return };
        if !key.repository().is_some_and(|r| self.granted(r)) {
            return;
        }
        let next = finished
            + if error.is_some() {
                Duration::from_secs(30)
            } else {
                key.lifetime()
            };
        self.cache.retain(|entry| entry.key != key);
        self.cache.push_front(Entry {
            key,
            cached,
            error,
            next,
            refresh_on_entry: refresh_on_entry && error.is_none(),
        });
        self.cache.truncate(CAPACITY);
    }
}
