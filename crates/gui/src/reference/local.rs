//! Resolve only the targets visible in this window, on the lookup worker.

use super::card;
use crate::{people::People, theme};
use airc_api::{
    api::{Message, MessageKind, Request, Task},
    client::{Client, Error},
};
use egui::{Context, Id, Ui};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Key {
    channel: String,
    id: String,
    task: bool,
}

#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) enum Value {
    #[default]
    Pending,
    Missing,
    Unavailable,
    Message(Arc<Message>, Option<usize>),
    Task(Arc<Task>),
}

pub(crate) type Keys = BTreeSet<Key>;
pub(crate) type Answers = BTreeMap<Key, Value>;

impl Key {
    pub fn new(channel: &str, id: &str, task: bool) -> Self {
        Self {
            channel: channel.into(),
            id: id.into(),
            task,
        }
    }

    fn read(
        &self,
        client: &mut Client,
        id: &str,
        wait_ms: u64,
    ) -> Result<(Message, Option<usize>), Error> {
        // A retained message has a current projection, including edits and
        // retractions. Only an absent position can be a transient fetch.
        match crate::daemon::context(client, &self.channel, id, Some(0), false) {
            Ok(context) => {
                let replies = context
                    .activity
                    .iter()
                    .find(|a| a.message == id && a.root.is_none())
                    .map(|a| a.replies);
                return context
                    .page
                    .items
                    .into_iter()
                    .find(|m| m.id == id && !m.ignored)
                    .map(|message| (message, replies))
                    .ok_or_else(|| {
                        airc_api::api::Error::new("hidden", "message unavailable").into()
                    });
            }
            Err(Error::Api(e)) if e.code == "not_found" => {}
            Err(error) => return Err(error),
        }
        client
            .call_as(&Request::MessageFetch {
                channel: self.channel.clone(),
                message: id.into(),
                include_ignored: false,
                wait_ms: Some(wait_ms),
            })
            .map(|m| (m, None))
    }

    pub fn fetch(&self, client: &mut Client) -> Result<(), Error> {
        self.read(client, &self.id, 2500).map(drop)
    }

    fn resolve(&self, client: &mut Client) -> Value {
        let (message, replies) = match self.read(client, &self.id, 0) {
            Ok((message, replies)) if message.id == self.id && !message.ignored => {
                (message, replies)
            }
            Err(Error::Api(e)) if e.code == "not_found" => return Value::Missing,
            _ => return Value::Unavailable,
        };
        if !self.task {
            return Value::Message(Arc::new(message), replies);
        }
        if message.kind != MessageKind::Request {
            return Value::Unavailable;
        }
        let Some(mut task) = airc_api::lists::tasks(client, &self.channel)
            .ok()
            .and_then(|tasks| {
                tasks
                    .into_iter()
                    .find(|t| t.channel == self.channel && t.task == self.id)
            })
        else {
            return Value::Unavailable;
        };
        // The task list alone does not apply message ignores.
        task.request = message;
        for report in [&mut task.latest_progress, &mut task.ended_by] {
            *report = report
                .as_ref()
                .and_then(|m| self.read(client, &m.id, 0).ok())
                .map(|(m, _)| m)
                .filter(|m| {
                    !m.ignored && m.retraction.is_none() && m.refers_to.as_ref() == Some(&self.id)
                });
        }
        Value::Task(Arc::new(task))
    }

    pub fn want(&self, ctx: &Context) {
        cache(ctx, |c| {
            if c.wanted.len() < 32 {
                c.wanted.insert(self.clone());
            }
        });
    }
    pub fn value(&self, ctx: &Context) -> Value {
        cache(ctx, |c| {
            if c.fetching.contains(self) {
                Value::Pending
            } else {
                c.values.get(self).cloned().unwrap_or_default()
            }
        })
    }
    pub fn load(&self, ctx: &Context) {
        cache(ctx, |c| {
            c.load = Some(self.clone());
        });
        ctx.request_repaint();
    }
}

pub(crate) fn read(client: &mut Client, keys: &Keys) -> Answers {
    keys.iter()
        .map(|k| (k.clone(), k.resolve(client)))
        .collect()
}

#[derive(Clone, Default)]
struct Cache {
    generation: u64,
    wanted: Keys,
    fetching: Keys,
    failed: Keys,
    values: Answers,
    load: Option<Key>,
}

fn cache<T>(ctx: &Context, f: impl FnOnce(&mut Cache) -> T) -> T {
    ctx.data_mut(|d| f(d.get_temp_mut_or_default(Id::unique("reference-sources"))))
}

pub(crate) fn clear(ctx: &Context) {
    cache(ctx, |c| {
        *c = Cache {
            generation: c.generation.wrapping_add(1),
            ..Default::default()
        }
    });
    super::dismiss(ctx);
}

pub(crate) fn generation(ctx: &Context) -> u64 {
    cache(ctx, |c| c.generation)
}

pub(crate) fn poll(ctx: &Context) -> (Keys, Option<Key>) {
    cache(ctx, |c| {
        let keys = std::mem::take(&mut c.wanted);
        c.values.retain(|k, _| keys.contains(k));
        c.failed.retain(|k| keys.contains(k));
        let load = c
            .load
            .take()
            .filter(|k| keys.contains(k) && c.fetching.insert(k.clone()));
        (keys, load)
    })
}

pub(crate) fn fetched(ctx: &Context, key: Key, success: bool) {
    cache(ctx, |c| {
        if c.fetching.remove(&key) && !success {
            c.values.insert(key.clone(), Value::Unavailable);
            c.failed.insert(key);
        }
    });
}

pub(crate) fn store(ctx: &Context, mut answers: Answers) {
    cache(ctx, |c| {
        for key in &c.failed {
            if matches!(answers.get(key), Some(Value::Missing)) {
                answers.insert(key.clone(), Value::Unavailable);
            }
        }
        c.values = answers;
    });
}

// MessageFetch returns a position-zero original without the stream's edits.
// Retained context entries have a read position and the current projection.
pub(crate) fn original_warning(message: &Message) -> Option<&'static str> {
    (message.position == 0
        && message.retraction.is_none()
        && message.kind != MessageKind::Retracted)
        .then_some("Original message may be outdated")
}

fn excerpt(ui: &mut Ui, message: &Message, heading: bool) {
    if message.retraction.is_some() || message.kind == MessageKind::Retracted {
        ui.label("Message retracted");
        return;
    }
    if let Some(warning) = original_warning(message) {
        ui.label(theme::caption(warning));
    }
    let text = &message.text;
    let end = text.floor_char_boundary(640.min(text.len()));
    let mut shown = theme::literal(&crate::markdown::plain_text(&text[..end]), true);
    if end < text.len() {
        shown.push('…');
    }
    card::prose(ui, shown, heading);
}

fn task_preview(ui: &mut Ui, people: &People, task: &Task) {
    let name = |who: &str| theme::display_name(people.names.get(who).map(String::as_str), who);
    card::header(ui, |ui| {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(15., 15.), egui::Sense::hover());
        card::arrow(ui, rect.center(), egui::Stroke::new(1.2, theme::accent()));
        ui.label(card::bold("Task request"));
        card::badge(ui, &format!("{:?}", task.state));
    });
    card::body(ui, |ui| {
        excerpt(ui, &task.request, true);
        let mut byline = name(&task.request.author);
        if !task.request.mentions.is_empty() {
            let recipients = task
                .request
                .mentions
                .iter()
                .map(|id| name(id))
                .collect::<Vec<_>>();
            byline.push_str(&format!(" → {}", recipients.join(", ")));
        }
        if let Some(ms) = task.deadline_ms {
            byline.push_str(&format!(
                " · Due {}",
                theme::time(ms, "%-d %b %Y at %H:%M UTC")
            ));
        }
        ui.label(card::meta(ui, byline));
        if let Some(report) = task.ended_by.as_ref().or(task.latest_progress.as_ref()) {
            let what = if task.ended_by.is_some() {
                "Outcome"
            } else {
                "Latest progress"
            };
            let mut label = format!("{what} · {}", theme::time(report.timestamp_ms, "%H:%M UTC"));
            if task.request.mentions.as_slice() != [report.author.as_str()] {
                label.push_str(&format!(" · {}", name(&report.author)));
            }
            card::excerpt(ui, &label, |ui| excerpt(ui, report, false));
        }
    });
    card::footer(ui, |ui| {
        let location = people.location(&task.channel, task.request.sub.as_deref());
        let summary = match task.progress {
            0 => location,
            1 => format!("1 progress report · {location}"),
            n => format!("{n} progress reports · {location}"),
        };
        ui.label(card::meta(ui, summary));
    });
}

fn original(ui: &mut Ui, people: &People, channel: &str, m: &Message, replies: Option<usize>) {
    let lease = crate::message::Lease::read(ui.ctx(), Some(channel), &[], m, &people.names);
    card::header(ui, |ui| {
        card::icon(
            ui,
            if lease.is_some() {
                crate::icons::Icon::Clock
            } else {
                crate::icons::Icon::Reply
            },
        );
        ui.label(card::bold(
            lease
                .as_ref()
                .map_or("Original message", |l| l.label.as_str()),
        ));
        ui.label(card::meta(ui, people.location(channel, m.sub.as_deref())));
    });
    let name = people.names.get(&m.author).map(String::as_str);
    card::body(ui, |ui| {
        card::person(ui, people, &m.author, name, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(card::bold(theme::display_name(name, &m.author)));
                ui.label(card::meta(ui, theme::time(m.timestamp_ms, "%H:%M UTC")));
            });
            if let Some(lease) = lease {
                ui.label(lease.job(&crate::typography::Typography::get(ui.ctx())));
            } else {
                excerpt(ui, m, false);
            }
        });
    });
    card::footer(ui, |ui| {
        let date = theme::time(m.timestamp_ms, "%-d %b %Y");
        ui.label(card::meta(
            ui,
            match replies {
                None | Some(0) => date,
                Some(1) => format!("{date} · 1 reply"),
                Some(n) => format!("{date} · {n} replies"),
            },
        ));
    });
}

pub(crate) fn preview(response: &egui::Response, channel: &str, id: &str, task: bool) {
    super::hover(response, |ui| {
        let key = Key::new(channel, id, task);
        key.want(ui.ctx());
        let people = People::get(ui.ctx());
        match key.value(ui.ctx()) {
            Value::Task(t) => task_preview(ui, &people, &t),
            Value::Message(m, replies) => original(ui, &people, channel, &m, replies),
            other => card::body(ui, |ui| {
                ui.label(if matches!(other, Value::Pending) {
                    "Looking up reference…"
                } else {
                    "Reference unavailable"
                });
            }),
        }
    });
}

#[test]
fn task_preview_distinguishes_deadlines_a_year_apart() {
    let ctx = Context::default();
    theme::install(&ctx);
    let mut request = crate::message::chat_message("task", "rosa");
    request.kind = MessageKind::Request;
    request.text = "Check the archive".into();
    let mut task = Task {
        task: request.id.clone(),
        channel: "channel".into(),
        request,
        state: airc_api::api::TaskState::Open,
        progress: 0,
        latest_progress: None,
        deadline_ms: None,
        ended_by: None,
    };
    for (ms, expected) in [
        (1_767_258_000_000, "1 Jan 2026 at 09:00 UTC"),
        (1_798_794_000_000, "1 Jan 2027 at 09:00 UTC"),
    ] {
        task.deadline_ms = Some(ms);
        let mut output = ctx.run_ui(Default::default(), |ui| {
            task_preview(ui, &People::default(), &task);
        });
        output.textures_delta.clear();
        let deadline = output.shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Text(text) => text.galley.text().split_once("Due ").map(|(_, date)| date),
            _ => None,
        });
        assert_eq!(deadline, Some(expected));
    }
}
