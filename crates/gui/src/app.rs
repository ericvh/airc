use std::collections::HashMap;
use std::time::{Duration, Instant};

use airc_daemon::{
    api::{self, Request, Role},
    state::Paths,
};
use egui::{
    Align, Button, Context, Id, Key, Layout, Modifiers, RichText, TextEdit, TopBottomPanel,
};

use crate::daemon::{
    Detail, Details, Event, Group, PageKey, Query, Stream, Worker, Workspace, WriteResult,
};
use crate::dialog::{Content, Dialog, DialogAction, InviteForm, Retry, SubEdit};
use crate::message;
use crate::panels::{self, InfoAction, Inspector, NavAction, Sidebar};
use crate::theme::{
    self, ACCENT, BACKGROUND, BORDER, ERROR, SIDEBAR, SURFACE, TOOLBAR, WARNING, caption, literal,
    short,
};
use crate::timeline::Timeline;

const PAGE_REFRESH: Duration = Duration::from_millis(1200);
const WORKSPACE_REFRESH: Duration = Duration::from_secs(4);
const GROUP_REFRESH: Duration = Duration::from_secs(5);
const DETAIL_REFRESH: Duration = Duration::from_secs(3);

/// Composable chat workspace. All socket I/O runs outside the egui frame.
pub struct Chat {
    app: App,
    worker: Option<Worker>,
    now: Instant,
    workspace_poll: Poll,
    group_poll: Poll,
    page_poll: Poll,
    detail_poll: Poll,
}

#[derive(Default)]
struct App {
    workspace: Option<Workspace>,
    online: bool,
    connection_error: Option<String>,
    stream: Option<Stream>,
    page_stack: Vec<Option<u64>>,
    before: Option<u64>,
    group: Option<Group>,
    names: HashMap<String, String>,
    dm_labels: HashMap<String, String>,
    group_error: Option<String>,
    details: Option<Details>,
    detail_error: Option<String>,
    details_open: bool,
    inspector: Inspector,
    timeline: Timeline,
    page_error: Option<String>,
    filter: String,
    sidebar: Sidebar,
    drafts: HashMap<Stream, Draft>,
    focus_composer: bool,
    modal: Option<Dialog>,
    pending_write: Option<PendingWrite>,
    pending_fetch: Option<(Stream, String)>,
    pending_ack: Option<(Stream, u64)>,
    ack_retry: Option<Instant>,
    note: Option<(String, bool)>,
}

#[derive(Default)]
struct Poll {
    due: Option<Instant>,
    busy: bool,
}

impl Poll {
    fn invalidate(&mut self) {
        self.due = None;
    }

    fn run(
        &mut self,
        ctx: &Context,
        now: Instant,
        interval: Duration,
        sender: &std::sync::mpsc::Sender<Query>,
        query: impl FnOnce() -> Query,
    ) {
        if self.busy {
            return;
        }
        if let Some(due) = self.due.filter(|due| *due > now) {
            ctx.request_repaint_after(due - now);
            return;
        }
        self.due = Some(now + interval);
        self.busy = sender.send(query()).is_ok();
        ctx.request_repaint_after(interval);
    }
}

#[derive(Default)]
struct Draft {
    text: String,
    reply: Option<String>,
    retry: Retry,
    error: Option<String>,
}

enum PendingWrite {
    Send(Stream),
    Dialog,
    Subchannel(String),
    Direct(String),
}

impl Chat {
    /// Connects to the daemon serving `paths`. A stopped daemon is retried automatically.
    pub fn connect(ctx: &Context, paths: Paths) -> Self {
        theme::install(ctx);
        let mut app = App::default();
        let worker = Worker::start(ctx.clone(), paths)
            .map_err(|error| app.connection_error = Some(error.to_string()))
            .ok();
        Self {
            app,
            worker,
            now: Instant::now(),
            workspace_poll: Poll::default(),
            group_poll: Poll::default(),
            page_poll: Poll::default(),
            detail_poll: Poll::default(),
        }
    }

    /// Draws the workspace and applies completed daemon requests.
    pub fn show(&mut self, ctx: &Context) {
        self.now = Instant::now();
        while let Some(event) = self.worker.as_ref().and_then(|w| w.events.try_recv().ok()) {
            self.handle(event);
        }
        let mut actions = Vec::new();
        self.top_bar(ctx, &mut actions);
        let width = ctx.content_rect().width();
        egui::SidePanel::left("channels")
            .exact_width(if width < 840.0 { 191.0 } else { 234.0 })
            .resizable(false)
            .frame(theme::panel(SIDEBAR, 12, 12))
            .show(ctx, |ui| {
                if let Some(action) =
                    self.app
                        .sidebar
                        .show(ui, self.app.stream.as_ref(), self.app.online)
                {
                    actions.push(Action::Navigation(action));
                }
            });
        let wide_inspector = width >= 950.0;
        if self.app.details_open && wide_inspector {
            egui::SidePanel::right("details")
                .exact_width(275.0)
                .resizable(false)
                .frame(theme::panel(SIDEBAR, 13, 12))
                .show(ctx, |ui| self.inspector(ui, &mut actions));
        }
        egui::CentralPanel::default()
            .frame(theme::panel(BACKGROUND, 0, 0))
            .show(ctx, |ui| {
                self.conversation(ui, &mut actions);
            });
        if self.app.details_open && !wide_inspector {
            egui::Window::new("Channel details")
                .id(Id::new("floating-inspector"))
                .title_bar(false)
                .default_width(292.0)
                .default_height(420.0)
                .anchor(egui::Align2::RIGHT_TOP, [-12.0, 61.0])
                .show(ctx, |ui| self.inspector(ui, &mut actions));
        }

        let pending = self.app.pending_write.is_some();
        if let Some(dialog) = &mut self.app.modal
            && let Some(action) = dialog.show(ctx, pending)
        {
            actions.push(Action::DialogAction(action));
        }
        for action in actions {
            self.act(action);
        }
        self.poll(ctx);
    }

    fn poll(&mut self, ctx: &Context) {
        let Some(worker) = &self.worker else {
            return;
        };
        let sender = &worker.commands;
        self.workspace_poll
            .run(ctx, self.now, WORKSPACE_REFRESH, sender, || {
                Query::Workspace
            });
        if !self.app.online {
            return;
        }
        let Some(stream) = self.app.stream.as_ref() else {
            return;
        };
        self.page_poll.run(ctx, self.now, PAGE_REFRESH, sender, || {
            Query::Page(PageKey {
                stream: stream.clone(),
                before: self.app.before,
            })
        });
        if self.app.is_group() {
            self.group_poll
                .run(ctx, self.now, GROUP_REFRESH, sender, || {
                    Query::Group(stream.channel.clone())
                });
            if self.app.details_open && self.app.inspector.tab != Detail::Members {
                let tab = self.app.inspector.tab;
                self.detail_poll
                    .run(ctx, self.now, DETAIL_REFRESH, sender, || {
                        Query::Detail(stream.channel.clone(), tab)
                    });
            }
        }
    }

    fn enqueue(&self, query: Query) -> bool {
        self.worker
            .as_ref()
            .is_some_and(|w| w.commands.send(query).is_ok())
    }

    fn handle(&mut self, event: Event) {
        match event {
            Event::Workspace(result) => {
                self.workspace_poll.busy = false;
                match result {
                    Ok(workspace) => {
                        let fresh_identity = self.app.workspace.as_ref().is_some_and(|old| {
                            old.identity.identity != workspace.identity.identity
                        });
                        if fresh_identity {
                            self.app = App::default();
                        }
                        if !self.app.online {
                            self.page_poll.invalidate();
                            self.group_poll.invalidate();
                            self.detail_poll.invalidate();
                        }
                        self.app.online = true;
                        self.app.connection_error = None;
                        let channels_changed = self
                            .app
                            .workspace
                            .as_ref()
                            .is_none_or(|old| old.channels != workspace.channels);
                        self.app.workspace = Some(workspace);
                        if self.app.stream.is_none()
                            && let Some(channel) = self.app.workspace.as_ref().and_then(|w| {
                                w.channels.iter().max_by_key(|channel| channel.unread)
                            })
                        {
                            self.select(Stream::main(channel.channel.clone()));
                        } else if channels_changed {
                            self.app.rebuild_sidebar();
                        }
                    }
                    Err(error) => {
                        self.app.online = false;
                        self.app.connection_error = Some(error_text(&error));
                    }
                }
            }
            Event::Page(key, result) => {
                self.page_poll.busy = false;
                if self.app.stream.as_ref() != Some(&key.stream) || self.app.before != key.before {
                    return;
                }
                match result {
                    Ok(page) => {
                        self.app.page_error = None;
                        if !self.app.is_group()
                            && let Some(identity) =
                                self.app.workspace.as_ref().map(|w| &w.identity.identity)
                            && let Some(other) =
                                page.items.iter().find(|item| &item.author != identity)
                        {
                            let label = literal(short(&other.author), false);
                            if self.app.dm_labels.get(&key.stream.channel) != Some(&label) {
                                self.app.dm_labels.insert(key.stream.channel, label);
                                self.app.rebuild_sidebar();
                            }
                        }
                        self.app.timeline.accept(page);
                    }
                    Err(error) => self.app.page_error = Some(error_text(&error)),
                }
            }
            Event::Group(channel, result) => {
                self.group_poll.busy = false;
                if !self.app.in_channel(&channel) {
                    return;
                }
                match result {
                    Ok(group) => {
                        self.app.group_error = None;
                        if self.app.group.as_ref() != Some(&group) {
                            let names: HashMap<_, _> = group
                                .cards
                                .iter()
                                .filter(|card| !card.display_name.trim().is_empty())
                                .map(|card| {
                                    (card.identity.clone(), literal(&card.display_name, false))
                                })
                                .collect();
                            if names != self.app.names {
                                self.app.names = names;
                                self.app.timeline.names_changed();
                            }
                            self.app.group = Some(group);
                            self.app.rebuild_sidebar();
                            self.app.refresh_inspector();
                        }
                    }
                    Err(error) => self.app.group_error = Some(error_text(&error)),
                }
            }
            Event::Detail(channel, tab, result) => {
                self.detail_poll.busy = false;
                if self.app.in_channel(&channel) && self.app.inspector.tab == tab {
                    match result {
                        Ok(details) => {
                            self.app.detail_error = None;
                            if self.app.details.as_ref() != Some(&details) {
                                self.app.details = Some(details);
                                self.app.refresh_inspector();
                            }
                        }
                        Err(error) => self.app.detail_error = Some(error_text(&error)),
                    }
                }
            }
            Event::Write(result) => self.finish_write(result),
            Event::Ack(stream, position, result) => {
                self.app.pending_ack = None;
                match result {
                    Ok(()) => {
                        self.app.ack_retry = None;
                        if self.app.stream.as_ref() == Some(&stream)
                            && let Some(page) = &mut self.app.timeline.page
                        {
                            page.cursor = page.cursor.max(position);
                        }
                        self.workspace_poll.invalidate();
                    }
                    Err(error) => {
                        self.app.ack_retry = Some(self.now + WORKSPACE_REFRESH);
                        self.app.note = Some((error_text(&error), true));
                    }
                }
            }
            Event::Fetch(stream, id, result) => {
                if self.app.pending_fetch.take() == Some((stream, id))
                    && let Some(dialog) = &mut self.app.modal
                    && matches!(dialog.content, Content::Fetching)
                {
                    match result {
                        Ok(message) => dialog.content = Content::Message(message),
                        Err(error) => dialog.error = Some(error_text(&error)),
                    }
                }
            }
        }
    }

    fn select(&mut self, stream: Stream) {
        if self.app.stream.as_ref() == Some(&stream) {
            return;
        }
        let same_group = self.app.in_channel(&stream.channel);
        self.app.stream = Some(stream);
        self.app.before = None;
        self.app.page_stack.clear();
        self.app.page_error = None;
        self.app.note = None;
        self.app.timeline.reset(true);
        self.page_poll.invalidate();
        if !same_group {
            self.app.group = None;
            self.app.group_error = None;
            self.app.details = None;
            self.app.detail_error = None;
            self.app.names.clear();
            self.app.refresh_inspector();
            self.group_poll.invalidate();
            self.detail_poll.invalidate();
        }
        if !self.app.is_group() {
            self.app.details_open = false;
        }
        self.app.rebuild_sidebar();
    }

    fn history(&mut self, before: Option<u64>) {
        self.app.before = before;
        self.app.timeline.reset(true);
        self.app.page_error = None;
        self.page_poll.invalidate();
    }

    fn begin_write(&mut self, request: Request, target: PendingWrite) {
        if self.app.pending_write.is_none() && self.enqueue(Query::Write(request)) {
            self.app.pending_write = Some(target);
        }
    }

    fn finish_write(&mut self, result: Result<WriteResult, airc_daemon::client::Error>) {
        let Some(target) = self.app.pending_write.take() else {
            return;
        };
        let result = match result {
            Ok(result) => result,
            Err(error) => {
                let error = error_text(&error);
                if let PendingWrite::Send(stream) = target
                    && let Some(draft) = self.app.drafts.get_mut(&stream)
                {
                    draft.error = Some(error);
                } else if let Some(dialog) = &mut self.app.modal {
                    dialog.error = Some(error);
                }
                return;
            }
        };
        if let PendingWrite::Send(stream) = &target {
            self.app.drafts.remove(stream);
            if self.app.stream.as_ref() == Some(stream) {
                if self.app.before.is_some() {
                    self.app.page_stack.clear();
                    self.history(None);
                }
                self.app.timeline.jump_latest();
                self.app.focus_composer = true;
            }
        } else {
            self.app.modal = None;
        }
        match result {
            WriteResult::Channel(channel) => {
                let stream = Stream::main(channel.channel.clone());
                if let Some(workspace) = &mut self.app.workspace {
                    if let Some(old) = workspace
                        .channels
                        .iter_mut()
                        .find(|old| old.channel == channel.channel)
                    {
                        *old = channel;
                    } else {
                        workspace.channels.push(channel);
                    }
                }
                self.select(stream);
            }
            WriteResult::Invite(invite) => self.app.open(Content::Invitation(invite)),
            WriteResult::Written(written) => match target {
                PendingWrite::Subchannel(channel) => {
                    self.select(Stream {
                        channel,
                        sub: Some(written.id),
                    });
                }
                PendingWrite::Direct(label) => {
                    let channel = written.channel;
                    self.app.dm_labels.insert(channel.clone(), label);
                    self.select(Stream::main(channel));
                }
                _ => {}
            },
            WriteResult::Updated => {}
        }
        self.workspace_poll.invalidate();
        self.page_poll.invalidate();
        self.group_poll.invalidate();
        self.detail_poll.invalidate();
    }

    fn act(&mut self, action: Action) {
        match action {
            Action::Navigation(NavAction::Select(stream)) => self.select(stream),
            Action::Navigation(NavAction::Create) => self.app.open(Content::Create {
                name: String::new(),
                observers: String::new(),
            }),
            Action::Navigation(NavAction::Join) => self.app.open(Content::Join {
                token: String::new(),
            }),
            Action::Navigation(NavAction::Direct) => self.app.open(Content::NewDirect {
                contact: String::new(),
                text: String::new(),
            }),
            Action::Dialog(content) => self.app.open(content),
            Action::DialogAction(DialogAction::Close) => {
                self.app.modal = None;
                self.app.pending_fetch = None;
            }
            Action::DialogAction(DialogAction::Submit(request)) => {
                let target = match &request {
                    Request::SubchannelCreate { channel, .. } => {
                        PendingWrite::Subchannel(channel.clone())
                    }
                    Request::MessageDm { contact, .. } => PendingWrite::Direct(
                        airc_daemon::text::parse_contact(contact)
                            .map_or("Direct message".to_owned(), |c| {
                                short(&c.identity.to_string()).to_owned()
                            }),
                    ),
                    _ => PendingWrite::Dialog,
                };
                self.begin_write(request, target);
            }
            Action::Details => {
                self.app.details_open = !self.app.details_open;
                self.app.refresh_inspector();
                self.detail_poll.invalidate();
            }
            Action::Info(InfoAction::Close) => self.app.details_open = false,
            Action::Info(InfoAction::Tab(tab)) => {
                self.app.inspector.tab = tab;
                self.app.details = None;
                self.app.detail_error = None;
                self.app.refresh_inspector();
                self.detail_poll.invalidate();
            }
            Action::Info(InfoAction::Remove(identity, name)) => {
                if let Some(stream) = &self.app.stream {
                    self.app.open(Content::Revoke {
                        channel: stream.channel.clone(),
                        identity,
                        name,
                    });
                }
            }
            Action::Info(InfoAction::Inspect(title, body)) => {
                self.app.open(Content::Info { title, body })
            }
            Action::Earlier => {
                if let Some(position) = self
                    .app
                    .timeline
                    .page
                    .as_ref()
                    .and_then(|p| p.items.first())
                    .map(|m| m.position)
                {
                    self.app.page_stack.push(self.app.before);
                    self.history(Some(position));
                }
            }
            Action::Newer => {
                if let Some(before) = self.app.page_stack.pop() {
                    self.history(before);
                }
            }
            Action::Latest => {
                if self.app.before.is_some() {
                    self.app.page_stack.clear();
                    self.history(None);
                } else {
                    self.app.timeline.jump_latest();
                }
            }
            Action::Message(message::Action::Inspect(id)) => {
                if let Some(message) = self.app.timeline.item(&id) {
                    self.app.open(Content::Message(message.clone()));
                }
            }
            Action::Message(message::Action::Reply(id)) => {
                if let Some(stream) = self.app.stream.clone() {
                    self.app.drafts.entry(stream).or_default().reply = Some(id);
                    self.app.focus_composer = true;
                }
            }
            Action::Message(message::Action::Reference { sub, id }) => {
                if let Some(mut stream) = self.app.stream.clone() {
                    if let Some(sub) = sub {
                        stream.sub = Some(sub);
                        self.select(stream.clone());
                    }
                    if self.app.timeline.item(&id).is_some() {
                        self.app.timeline.jump_to(id);
                    } else if self.app.pending_fetch.is_none()
                        && self.enqueue(Query::Fetch(stream.clone(), id.clone()))
                    {
                        self.app.pending_fetch = Some((stream, id));
                        self.app.open(Content::Fetching);
                    }
                }
            }
            Action::Send => {
                let Some(stream) = self.app.stream.clone() else {
                    return;
                };
                let Some(draft) = self.app.drafts.get_mut(&stream) else {
                    return;
                };
                draft.error = None;
                match draft.retry.prepare(Request::MessageSend {
                    channel: stream.channel.clone(),
                    sub: stream.sub.clone(),
                    text: draft.text.clone(),
                    mentions: Vec::new(),
                    reply_to: draft.reply.clone(),
                    idem: None,
                }) {
                    Ok(request) => self.begin_write(request, PendingWrite::Send(stream)),
                    Err(error) => draft.error = Some(error),
                }
            }
            Action::Ack(position) => {
                if let Some(stream) = self.app.stream.clone()
                    && self.app.pending_ack.is_none()
                    && self.app.ack_retry.is_none_or(|at| at <= self.now)
                    && self.enqueue(Query::Ack(stream.clone(), position))
                {
                    self.app.pending_ack = Some((stream, position));
                }
            }
            Action::Reconnect => self.workspace_poll.invalidate(),
        }
    }

    fn top_bar(&mut self, ctx: &Context, actions: &mut Vec<Action>) {
        TopBottomPanel::top("toolbar")
            .frame(theme::panel(TOOLBAR, 14, 7))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let (mark, _) =
                        ui.allocate_exact_size(egui::vec2(26.0, 26.0), egui::Sense::hover());
                    ui.painter().rect_filled(mark, 7.0, theme::SELECTED);
                    for (x, y) in [(7.0, 16.0), (13.0, 9.0), (19.0, 16.0)] {
                        ui.painter()
                            .circle_filled(mark.min + egui::vec2(x, y), 2.0, ACCENT);
                    }
                    ui.painter().line_segment(
                        [
                            mark.min + egui::vec2(7.0, 16.0),
                            mark.min + egui::vec2(13.0, 9.0),
                        ],
                        egui::Stroke::new(1.0_f32, ACCENT),
                    );
                    ui.painter().line_segment(
                        [
                            mark.min + egui::vec2(13.0, 9.0),
                            mark.min + egui::vec2(19.0, 16.0),
                        ],
                        egui::Stroke::new(1.0_f32, ACCENT),
                    );
                    ui.label(RichText::new("airc").size(18.0).strong());
                    ui.add_space(16.0);
                    let search_width = (ui.available_width() - 230.0).clamp(120.0, 430.0);
                    let filter = ui.add(
                        TextEdit::singleline(&mut self.app.filter)
                            .id_source(panels::FILTER_ID)
                            .desired_width(search_width)
                            .hint_text("Filter channels"),
                    );
                    let shortcut = egui::KeyboardShortcut::new(Modifiers::COMMAND, Key::K);
                    if self.app.modal.is_none()
                        && ui.input_mut(|input| input.consume_shortcut(&shortcut))
                    {
                        filter.request_focus();
                    }
                    if filter.changed() {
                        self.app.rebuild_sidebar();
                    }
                    if !self.app.filter.is_empty()
                        && ui
                            .button("×")
                            .on_hover_text("Clear channel filter")
                            .clicked()
                    {
                        self.app.filter.clear();
                        self.app.rebuild_sidebar();
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if let Some(workspace) = &self.app.workspace
                            && ui.button("Identity").clicked()
                        {
                            actions.push(Action::Dialog(Content::Identity(
                                workspace.identity.clone(),
                            )));
                        }
                        if !self.app.online && ui.button("Retry").clicked() {
                            actions.push(Action::Reconnect);
                        }
                        panels::status(ui, self.app.online);
                    });
                });
            });
    }

    fn inspector(&self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let (loading, error) = match self.app.inspector.tab {
            Detail::Members => (self.group_poll.busy, self.app.group_error.as_deref()),
            _ => (
                self.detail_poll.busy || self.app.details.is_none(),
                self.app.detail_error.as_deref(),
            ),
        };
        if let Some(action) = self.app.inspector.show(ui, loading, error) {
            actions.push(Action::Info(action));
        }
    }

    fn conversation(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let Some(stream) = self.app.stream.clone() else {
            if let Some(error) = &self.app.connection_error {
                panels::empty(ui, "Connect to your daemon", error);
                ui.vertical_centered(|ui| {
                    ui.label(caption(
                        "Start the daemon for this state directory to open your workspace.",
                    ));
                });
            } else if self.app.online {
                panels::empty(
                    ui,
                    "Open a conversation",
                    "Create a channel or join with an invitation.",
                );
                ui.vertical_centered(|ui| {
                    ui.horizontal_centered(|ui| {
                        if ui.add(theme::primary("Create channel")).clicked() {
                            actions.push(Action::Navigation(NavAction::Create));
                        }
                        if ui.button("Join a channel").clicked() {
                            actions.push(Action::Navigation(NavAction::Join));
                        }
                    });
                });
            } else {
                panels::empty(
                    ui,
                    "Connecting to the daemon",
                    "Opening the local workspace…",
                );
            }
            return;
        };

        let sub = self.app.subchannel();
        let archived = sub.is_some_and(|sub| sub.archived);
        let member = self
            .app
            .group
            .as_ref()
            .and_then(|group| group.members.iter().find(|m| m.me));
        let role = member.map(|member| member.role);
        let group = self.app.is_group();
        let can_write = self.app.online
            && !archived
            && (!group || matches!(role, Some(Role::Writer | Role::Admin)))
            && (stream.sub.is_none() || sub.is_some());
        let channel_title = self.app.channel_title();
        let heading = sub.map_or_else(
            || {
                if group {
                    format!("#  {channel_title}")
                } else {
                    format!("@  {channel_title}")
                }
            },
            |sub| {
                format!(
                    "#  {channel_title}  /  {}",
                    panels::sub_title(sub).replace('.', "  /  ")
                )
            },
        );
        self.header(ui, &stream, &heading, role, actions);

        TopBottomPanel::bottom("compose")
            .frame(theme::panel(BACKGROUND, 19, 12))
            .show_inside(ui, |ui| {
                let reply_disabled = if !self.app.online {
                    "Connect to the daemon to send messages."
                } else if archived {
                    "This sub-channel is archived."
                } else if role == Some(Role::Reader) {
                    "You have read-only access."
                } else if group && member.is_none() {
                    "Posting is available after your membership syncs."
                } else {
                    "This conversation is read only."
                };
                let draft = self.app.drafts.entry(stream.clone()).or_default();
                if let Some(error) = &draft.error {
                    ui.label(RichText::new(error).color(ERROR));
                }
                let enabled = can_write && self.app.pending_write.is_none();
                let focus = std::mem::take(&mut self.app.focus_composer);
                if composer(ui, draft, enabled, can_write, reply_disabled, focus) {
                    actions.push(Action::Send);
                }
            });

        if !self.app.online
            && let Some(error) = &self.app.connection_error
        {
            ui.label(RichText::new(error).color(WARNING));
        }
        if let Some(error) = &self.app.page_error {
            ui.label(RichText::new(error).color(WARNING));
        }
        if let Some((note, error)) = &self.app.note
            && ui
                .horizontal(|ui| {
                    ui.label(RichText::new(note).color(if *error { WARNING } else { ACCENT }));
                    ui.button("Dismiss").clicked()
                })
                .inner
        {
            self.app.note = None;
        }

        if self
            .app
            .timeline
            .page
            .as_ref()
            .is_none_or(|page| page.items.is_empty())
        {
            let (title, description) = if self.app.page_error.is_some() {
                ("History unavailable", "The view will retry automatically.")
            } else if self.app.timeline.page.is_none() {
                ("Loading conversation", "Waiting for the daemon…")
            } else if self.app.before.is_some() {
                (
                    "No older messages",
                    "Use Newer to return to more recent history.",
                )
            } else {
                (
                    "No messages yet",
                    "Messages in this conversation appear here.",
                )
            };
            panels::empty(ui, title, description);
            return;
        }
        if let Some(action) = self.app.timeline.show(ui, &self.app.names, can_write) {
            actions.push(Action::Message(action));
        }
        if self.app.online
            && self.app.before.is_none()
            && self.app.timeline.at_end
            && self.app.modal.is_none()
            && ui.input(|input| input.focused)
            && let Some(page) = &self.app.timeline.page
            && let Some(last) = page.items.last()
            && last.position > page.cursor
        {
            actions.push(Action::Ack(last.position));
        }
    }

    fn header(
        &self,
        ui: &mut egui::Ui,
        stream: &Stream,
        heading: &str,
        role: Option<Role>,
        actions: &mut Vec<Action>,
    ) {
        let is_group = self.app.is_group();
        let sub = self.app.subchannel();
        theme::panel(BACKGROUND, 19, 10).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.allocate_ui_with_layout(
                    egui::vec2(
                        ui.available_width() - if is_group { 173.0 } else { 4.0 },
                        30.0,
                    ),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.add(
                            egui::Label::new(RichText::new(heading).size(20.0).strong()).truncate(),
                        )
                        .on_hover_text(heading)
                    },
                );
                if is_group {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .button(if self.app.details_open {
                                "Hide details"
                            } else {
                                "Details"
                            })
                            .clicked()
                        {
                            actions.push(Action::Details);
                        }
                        if self.app.online && role.is_some() {
                            ui.menu_button("Channel", |ui| {
                                if role == Some(Role::Admin) {
                                    if ui.button("Invite participant…").clicked() {
                                        actions.push(Action::Dialog(Content::Invite(
                                            InviteForm::new(stream.channel.clone()),
                                        )));
                                        ui.close();
                                    }
                                    if ui.button("Create sub-channel here…").clicked() {
                                        actions.push(Action::Dialog(Content::CreateSub {
                                            stream: stream.clone(),
                                            name: String::new(),
                                            description: String::new(),
                                        }));
                                        ui.close();
                                    }
                                    if let Some(sub) = sub {
                                        for (label, edit) in [
                                            (
                                                "Rename sub-channel…",
                                                SubEdit::Name(sub.name.clone()),
                                            ),
                                            (
                                                "Edit description…",
                                                SubEdit::Description(sub.description.clone()),
                                            ),
                                            (
                                                if sub.archived {
                                                    "Reopen…"
                                                } else {
                                                    "Archive…"
                                                },
                                                SubEdit::Archive(!sub.archived),
                                            ),
                                        ] {
                                            if ui.button(label).clicked() {
                                                actions.push(Action::Dialog(Content::edit_sub(
                                                    stream.channel.clone(),
                                                    sub,
                                                    edit,
                                                )));
                                                ui.close();
                                            }
                                        }
                                    }
                                    ui.separator();
                                }
                                if ui.button("Manage subscriptions…").clicked() {
                                    let patterns =
                                        self.app.group.as_ref().map_or_else(String::new, |group| {
                                            group
                                                .subscriptions
                                                .patterns
                                                .iter()
                                                .cloned()
                                                .collect::<Vec<_>>()
                                                .join("\n")
                                        });
                                    actions.push(Action::Dialog(Content::Subscriptions {
                                        channel: stream.channel.clone(),
                                        patterns,
                                    }));
                                    ui.close();
                                }
                            });
                        }
                    });
                }
            });
            if let Some(sub) = sub {
                ui.horizontal(|ui| {
                    if sub.archived {
                        ui.label(caption("Archived"));
                    }
                    if !sub.description.is_empty() {
                        ui.add(
                            egui::Label::new(caption(literal(&sub.description, false))).truncate(),
                        )
                        .on_hover_text(literal(&sub.description, true));
                    }
                });
            }
            ui.horizontal(|ui| {
                let older = self.app.timeline.page.as_ref().is_some_and(|p| p.older);
                if ui
                    .add_enabled(older, Button::new("Earlier messages").frame(false))
                    .clicked()
                {
                    actions.push(Action::Earlier);
                }
                if self.app.before.is_some() {
                    if ui.button("Newer").clicked() {
                        actions.push(Action::Newer);
                    }
                    if ui.button("Back to latest").clicked() {
                        actions.push(Action::Latest);
                    }
                } else if !self.app.timeline.at_end && ui.button("Jump to latest").clicked() {
                    actions.push(Action::Latest);
                }
            });
        });
        let (line, _) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
        ui.painter().rect_filled(line, 0.0, BORDER);
    }
}

impl App {
    fn open(&mut self, content: Content) {
        if self.pending_write.is_none() {
            self.modal = Some(Dialog::new(content));
        }
    }

    fn in_channel(&self, channel: &str) -> bool {
        self.stream.as_ref().is_some_and(|s| s.channel == channel)
    }

    fn channel(&self) -> Option<&api::Channel> {
        let current = &self.stream.as_ref()?.channel;
        self.workspace
            .as_ref()?
            .channels
            .iter()
            .find(|c| &c.channel == current)
    }

    fn is_group(&self) -> bool {
        self.channel().map_or_else(
            || {
                self.stream.as_ref().is_some_and(|s| {
                    airc_daemon::text::parse_channel(&s.channel).is_some_and(|id| !id.is_direct())
                })
            },
            |channel| channel.kind == "group",
        )
    }

    fn channel_title(&self) -> String {
        self.stream
            .as_ref()
            .and_then(|s| self.dm_labels.get(&s.channel))
            .cloned()
            .or_else(|| self.channel().map(panels::title))
            .unwrap_or_else(|| "Conversation".to_owned())
    }

    fn subchannel(&self) -> Option<&api::Subchannel> {
        let id = self.stream.as_ref()?.sub.as_ref()?;
        self.group
            .as_ref()?
            .subchannels
            .iter()
            .find(|sub| &sub.id == id)
    }

    fn rebuild_sidebar(&mut self) {
        let channels = self
            .workspace
            .as_ref()
            .map_or(&[][..], |w| w.channels.as_slice());
        self.sidebar.rebuild(
            channels,
            self.stream.as_ref(),
            self.group.as_ref(),
            &self.filter,
            &self.dm_labels,
        );
    }

    fn refresh_inspector(&mut self) {
        if !self.details_open {
            return;
        }
        self.inspector
            .refresh(self.group.as_ref(), self.details.as_ref(), &self.names);
    }
}

enum Action {
    Navigation(NavAction),
    Dialog(Content),
    DialogAction(DialogAction),
    Details,
    Info(InfoAction),
    Message(message::Action),
    Earlier,
    Newer,
    Latest,
    Send,
    Ack(u64),
    Reconnect,
}

fn composer(
    ui: &mut egui::Ui,
    draft: &mut Draft,
    enabled: bool,
    can_write: bool,
    reason: &str,
    focus: bool,
) -> bool {
    if !can_write && draft.text.is_empty() {
        ui.label(caption(reason));
        return false;
    }
    egui::Frame::new()
        .fill(SURFACE)
        .corner_radius(8)
        .stroke(egui::Stroke::new(1.0_f32, BORDER))
        .inner_margin(egui::Margin::symmetric(10, 7))
        .show(ui, |ui| {
            if let Some(reply) = &draft.reply
                && ui
                    .horizontal(|ui| {
                        ui.label(caption(format!("Replying to {}", short(reply))));
                        ui.add_enabled(enabled, Button::new("×").frame(false))
                            .on_hover_text("Cancel reply")
                            .clicked()
                    })
                    .inner
            {
                draft.reply = None;
            }
            let input_id = ui.make_persistent_id("message-composer");
            let enter = enabled
                && ui.memory(|m| m.has_focus(input_id))
                && ui.input_mut(|i| {
                    let mut send = false;
                    i.events.retain(|event| {
                        let submit = matches!(event, egui::Event::Key {
                                key: Key::Enter, pressed: true, modifiers, ..
                            } if modifiers.matches_exact(Modifiers::NONE)
                                || modifiers.matches_exact(Modifiers::COMMAND));
                        send |= submit;
                        !submit
                    });
                    send
                });
            let response = ui.add_enabled(
                enabled,
                TextEdit::multiline(&mut draft.text)
                    .id(input_id)
                    .desired_width(f32::INFINITY)
                    .desired_rows(2)
                    .return_key(egui::KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter))
                    .hint_text(if can_write {
                        "Write a message…"
                    } else {
                        reason
                    })
                    .frame(false),
            );
            if focus && enabled {
                response.request_focus();
            }
            if response.changed() {
                draft.error = None;
            }
            let valid = !draft.text.trim().is_empty();
            ui.horizontal(|ui| {
                ui.label(caption(if can_write {
                    "Shift + Enter for a new line"
                } else {
                    reason
                }));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_enabled(enabled && valid, theme::primary("Send"))
                        .clicked()
                        || (enter && valid)
                })
                .inner
            })
            .inner
        })
        .inner
}

fn error_text(error: &airc_daemon::client::Error) -> String {
    literal(&error.to_string(), true)
}

#[cfg(test)]
mod tests;
