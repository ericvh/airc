use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use airc_daemon::{
    api::{self, Request, Role},
    state::Paths,
};
use egui::{Align, Context, Id, Layout, Panel, RichText, Ui};

use crate::attachment::{self, Destination};
use crate::composer;
use crate::daemon::{
    Anchor, Detail, Details, Event, Group, PageKey, Query, Slot, Stream, Target, Watch, Worker,
    Workspace, WriteResult,
};
use crate::dialog::{Content, Dialog, DialogAction, ForwardForm, InviteForm, Retry, SubEdit};
use crate::discovery::{Finder, FinderAction};
use crate::icons::Icon;
use crate::identifiers;
use crate::later::LaterAction;
use crate::message;
use crate::panels::{self, InfoAction, Inspector, NavAction, RailAction, Scope, Sidebar};
use crate::people::{self, People};
use crate::person::{self, PaneAction as PersonAction, PersonView};
use crate::preferences::Preferences;
use crate::previews;
use crate::profile::{self, ProfileAction, ProfilePane};
use crate::service::{DaemonPane, PaneAction};
use crate::theme::{
    self, ACCENT, BACKGROUND, BORDER, RAIL, SIDEBAR, TOOLBAR, WARNING, caption, literal, short,
};
use crate::thread::{self, Thread};
use crate::timeline::Timeline;

// Watches are read again when the daemon reports a change; these
// intervals catch what changes with time alone, such as an expired status
// or a peer that connected.
const PAGE_REFRESH: Duration = Duration::from_secs(30);
const WORKSPACE_REFRESH: Duration = Duration::from_secs(15);
const GROUP_REFRESH: Duration = Duration::from_secs(30);
const DETAIL_REFRESH: Duration = Duration::from_secs(30);
const MENTIONS_REFRESH: Duration = Duration::from_secs(30);

/// Composable chat workspace. All socket I/O runs outside the egui frame.
pub struct Chat {
    app: App,
    ctx: Context,
    paths: Paths,
    preferences: Preferences,
    /// Whether the window could be seen when last asked.
    visible: bool,
    worker: Option<Worker>,
    now: Instant,
    workspace_poll: Poll,
    group_poll: Poll,
    page_poll: Poll,
    detail_poll: Poll,
    lookup_serial: u64,
    mentions_poll: Poll,
    later_poll: Poll,
    thread_poll: Poll,
    person_poll: Poll,
}

#[derive(Default)]
struct App {
    workspace: Option<Workspace>,
    online: bool,
    connection_error: Option<String>,
    stream: Option<Stream>,
    anchor: Anchor,
    newer: bool,
    group: Option<Group>,
    names: HashMap<String, String>,
    /// Every display name read from a group channel since the client
    /// started, by identity. A direct channel publishes no names of its
    /// own: its members are shown by the names read elsewhere.
    known: HashMap<String, String>,
    dm_labels: HashMap<String, String>,
    group_error: Option<String>,
    details: Option<Details>,
    detail_error: Option<String>,
    details_open: bool,
    inspector: Inspector,
    timeline: Timeline,
    previews: previews::Cache,
    page_error: Option<String>,
    filter: String,
    scope: Scope,
    sidebar: Sidebar,
    drafts: HashMap<Destination, Draft>,
    thread: Option<Thread>,
    focus_composer: bool,
    modal: Option<Dialog>,
    pending_write: Option<PendingWrite>,
    finder: Finder,
    later: crate::later::Later,
    pending_jump: Option<u64>,
    pending_ack: Option<(Stream, u64)>,
    ack_retry: Option<Instant>,
    /// The stream in which a message was marked unread. Its read cursor
    /// stays where that put it until another stream is opened.
    held_unread: Option<Stream>,
    note: Option<(String, bool)>,
    profile: Option<ProfilePane>,
    /// The profile pane of another participant, while it is open.
    person: Option<PersonView>,
    /// The daemon window, while it is open.
    daemon: Option<DaemonPane>,
    /// Avatar textures by token, and the tokens asked for.
    faces: HashMap<String, egui::TextureHandle>,
    face_requests: HashSet<String>,
    /// The profile's own avatar, by its hexadecimal bytes.
    own_face: Option<(String, egui::TextureHandle)>,
}

/// One view the worker keeps fresh. The worker re-reads the watch on its
/// own and wakes the window only when the answer changes.
#[derive(Default)]
struct Poll {
    /// The watch the worker holds for this view.
    declared: Option<Watch>,
    /// Waiting for the first answer since the watch was declared or
    /// refreshed.
    busy: bool,
    /// A refresh is wanted at the end of this frame.
    stale: bool,
}

impl Poll {
    fn invalidate(&mut self) {
        self.stale = true;
    }

    /// Declares the watch the view wants now. Sends nothing when it is the
    /// one declared already and no refresh is wanted.
    fn watch(
        &mut self,
        sender: &std::sync::mpsc::Sender<Query>,
        slot: Slot,
        wanted: Option<Watch>,
        every: Duration,
    ) {
        if wanted != self.declared {
            self.stale = false;
            if sender
                .send(Query::Watch(
                    slot,
                    wanted.clone().map(|watch| (watch, every)),
                ))
                .is_ok()
            {
                self.busy = wanted.is_some();
                self.declared = wanted;
            }
        } else if std::mem::take(&mut self.stale)
            && self.declared.is_some()
            && sender.send(Query::Refresh(slot)).is_ok()
        {
            self.busy = true;
        }
    }
}

#[derive(Default)]
pub(crate) struct Draft {
    pub(crate) text: String,
    pub(crate) error: Option<String>,
    pub(crate) image: Option<attachment::Staged>,
    pub(crate) loading_image: bool,
    pub(crate) focus: bool,
    retry: Retry,
}

enum PendingWrite {
    Send(Destination),
    Reaction,
    /// A choice to watch a thread or to stop.
    Watch,
    /// A message marked unread.
    Unread,
    /// A message saved for later, or taken off the list.
    Later,
    Dialog,
    Subchannel(String),
    Direct(String),
    Profile,
}

impl Chat {
    /// Connects to the daemon serving `paths`. A stopped daemon is retried automatically.
    pub fn connect(ctx: &Context, paths: Paths) -> Self {
        let settings = crate::settings::Settings::load(&paths).unwrap_or_default();
        settings.typography.store(ctx);
        theme::install(ctx);
        let mut app = App::default();
        let preferences = settings.preferences;
        preferences.clone().store(ctx);
        // A state directory without an identity is set up first.
        if !cfg!(test) && !paths.keys().is_file() {
            app.daemon = Some(DaemonPane::new(ctx, &paths));
        }
        let worker = Worker::start(ctx.clone(), paths.clone())
            .map_err(|error| app.connection_error = Some(error.to_string()))
            .ok();
        Self {
            app,
            ctx: ctx.clone(),
            paths,
            preferences,
            visible: true,
            worker,
            now: Instant::now(),
            workspace_poll: Poll::default(),
            group_poll: Poll::default(),
            page_poll: Poll::default(),
            detail_poll: Poll::default(),
            lookup_serial: 0,
            mentions_poll: Poll::default(),
            later_poll: Poll::default(),
            thread_poll: Poll::default(),
            person_poll: Poll::default(),
        }
    }

    /// Tells the workers whether the window can be seen. A hidden window's
    /// views are not read; they are read once when it shows again.
    pub fn set_visible(&mut self, visible: bool) {
        if visible == self.visible {
            return;
        }
        self.visible = visible;
        if let Some(worker) = &self.worker {
            for sender in [&worker.commands, &worker.lookups] {
                let _ = sender.send(Query::Visible(visible));
            }
        }
    }

    /// Draws the workspace and applies completed daemon requests.
    pub fn show(&mut self, ui: &mut Ui) {
        let ctx = &ui.ctx().clone();
        self.now = Instant::now();
        while let Some(event) = self.worker.as_ref().and_then(|w| w.events.try_recv().ok()) {
            self.handle(event);
        }
        let mut actions = Vec::new();
        self.top_bar(ui, &mut actions);
        let width = ctx.content_rect().width();
        self.left_navigation(ui, width, &mut actions);
        let wide_inspector = width >= 1020.0;
        let person = self.app.person.is_some();
        if person && width >= 900.0 {
            Panel::right("person")
                .exact_size(300.0)
                .resizable(false)
                .frame(theme::panel(SIDEBAR, 13, 12))
                .show(ui, |ui| self.person_pane(ui, &mut actions));
        }
        // The profile pane takes the place of the thread and the details
        // while it is open.
        if !person && self.app.thread.is_some() && width >= 900.0 {
            Panel::right("conversation-thread")
                .default_size((width * 0.32).clamp(320.0, 410.0))
                .size_range(300.0..=width * 0.5)
                .frame(theme::panel(BACKGROUND, 10, 8))
                .show(ui, |ui| self.thread_panel(ui, &mut actions));
        }
        if !person && self.app.thread.is_none() && self.app.details_open && wide_inspector {
            Panel::right("details")
                .exact_size(275.0)
                .resizable(false)
                .frame(theme::panel(SIDEBAR, 13, 12))
                .show(ui, |ui| self.inspector(ui, &mut actions));
        }
        egui::CentralPanel::default()
            .frame(theme::panel(BACKGROUND, 0, 0))
            .show(ui, |ui| {
                self.conversation(ui, &mut actions);
            });
        if person && width < 900.0 {
            egui::Window::new("Profile")
                .id(Id::unique("floating-person"))
                .title_bar(false)
                .default_width(300.0)
                .default_height((ctx.content_rect().height() - 96.0).max(360.0))
                .anchor(egui::Align2::RIGHT_TOP, [-12.0, 50.0])
                .show(ctx, |ui| self.person_pane(ui, &mut actions));
        }
        if !person && self.app.thread.is_some() && width < 900.0 {
            egui::Window::new("Thread")
                .id(Id::unique("floating-thread"))
                .title_bar(false)
                .default_width((width - 90.0).clamp(285.0, 425.0))
                .default_height((ctx.content_rect().height() - 96.0).max(360.0))
                .anchor(egui::Align2::RIGHT_TOP, [-12.0, 50.0])
                .show(ctx, |ui| self.thread_panel(ui, &mut actions));
        }
        if !person && self.app.thread.is_none() && self.app.details_open && !wide_inspector {
            egui::Window::new("Channel details")
                .id(Id::unique("floating-inspector"))
                .title_bar(false)
                .default_width(292.0)
                .default_height(420.0)
                .anchor(egui::Align2::RIGHT_TOP, [-12.0, 61.0])
                .show(ctx, |ui| self.inspector(ui, &mut actions));
        }

        let pending = self.app.pending_write.is_some();
        if let (Some(pane), Some(workspace)) = (&mut self.app.profile, &self.app.workspace)
            && let Some(action) = pane.show(
                ctx,
                workspace,
                self.app.own_face.as_ref().map(|(_, face)| face),
                &self.preferences,
                pending,
            )
        {
            actions.push(Action::Profile(action));
        }
        if let Some(dialog) = &mut self.app.modal
            && let Some(action) = dialog.show(ctx, pending)
        {
            actions.push(Action::DialogAction(action));
        }
        if let Some(pane) = &mut self.app.daemon {
            let status = self
                .app
                .workspace
                .as_ref()
                .map(|workspace| &workspace.identity);
            match pane.show(ctx, status, self.app.online) {
                Some(PaneAction::Close) => actions.push(Action::CloseDaemon),
                Some(PaneAction::Reconnect) => actions.push(Action::Reconnect),
                None => {}
            }
        }
        if self.app.modal.is_none()
            && self.app.profile.is_none()
            && self.app.daemon.is_none()
            && let Some(action) = self.app.finder.show(ctx, self.app.pending_jump.is_some())
        {
            actions.push(Action::Finder(action));
        }
        for action in actions {
            self.act(action);
        }
        self.app.previews.viewer(ctx);
        theme::pointer(ctx);
        if let Some(worker) = &self.worker {
            self.app.previews.dispatch(&worker.previews);
        }
        self.poll();
    }

    fn left_navigation(&mut self, ui: &mut Ui, width: f32, actions: &mut Vec<Action>) {
        Panel::left("workspace-rail")
            .exact_size(panels::RAIL_WIDTH)
            .resizable(false)
            .frame(theme::panel(RAIL, 6, 9))
            .show(ui, |ui| {
                if let Some(action) = panels::rail(
                    ui,
                    (!self.app.later.open).then_some(self.app.scope),
                    self.app.sidebar.unread(),
                    (
                        self.app.finder.showing_mentions(),
                        self.app.finder.unread_mentions(),
                    ),
                    (self.app.later.open, self.app.later.due()),
                    self.app.online,
                    self.app.workspace.as_ref().map(|workspace| {
                        (
                            workspace.identity.identity.as_str(),
                            workspace
                                .profile
                                .card
                                .as_ref()
                                .map(|card| card.display_name.as_str()),
                        )
                    }),
                ) {
                    actions.push(Action::Rail(action));
                }
            });
        Panel::left("channels")
            .exact_size(if width < 860.0 { 186.0 } else { 237.0 })
            .resizable(false)
            .frame(theme::panel(SIDEBAR, 10, 13))
            .show(ui, |ui| {
                if self.app.later.open {
                    ui.label(RichText::new("Later").strong().size(18.0));
                    ui.add_space(10.0);
                    let labels = crate::later::Labels {
                        channels: self
                            .app
                            .workspace
                            .as_ref()
                            .map_or(&[][..], |workspace| workspace.channels.as_slice()),
                        dms: &self.app.dm_labels,
                        names: &self.app.names,
                    };
                    if let Some(action) = self.app.later.show(ui, &labels) {
                        actions.push(Action::Later(action));
                    }
                    return;
                }
                panels::sidebar_title(ui, self.app.scope);
                if panels::filter_field(
                    ui,
                    &mut self.app.filter,
                    self.app.modal.is_none() && !self.app.finder.open,
                ) {
                    self.app.rebuild_sidebar();
                }
                ui.add_space(11.0);
                if let Some(action) = self.app.sidebar.show(
                    ui,
                    self.app.stream.as_ref(),
                    !self.app.filter.trim().is_empty(),
                ) {
                    actions.push(Action::Navigation(action));
                }
            });
    }

    /// Declares what the worker keeps fresh for the current view.
    fn poll(&mut self) {
        let Some(worker) = &self.worker else {
            return;
        };
        let online = self.app.online;
        let stream = self.app.stream.clone().filter(|_| online);
        // A direct channel is read too, for the cards published in it.
        let group = stream.as_ref().map(|stream| stream.channel.clone());
        self.workspace_poll.watch(
            &worker.commands,
            Slot::Workspace,
            Some(Watch::Workspace),
            WORKSPACE_REFRESH,
        );
        self.mentions_poll.watch(
            &worker.lookups,
            Slot::Mentions,
            online.then_some(Watch::Mentions),
            MENTIONS_REFRESH,
        );
        self.later_poll.watch(
            &worker.lookups,
            Slot::Later,
            online.then_some(Watch::Later),
            MENTIONS_REFRESH,
        );
        self.page_poll.watch(
            &worker.commands,
            Slot::Page,
            stream.clone().map(|stream| {
                Watch::Page(PageKey {
                    stream,
                    anchor: self.app.anchor.clone(),
                })
            }),
            PAGE_REFRESH,
        );
        self.thread_poll.watch(
            &worker.commands,
            Slot::Thread,
            self.app
                .thread
                .as_ref()
                .filter(|_| online)
                .map(|thread| Watch::Thread(thread.key.clone())),
            PAGE_REFRESH,
        );
        self.group_poll.watch(
            &worker.commands,
            Slot::Group,
            group.clone().map(Watch::Group),
            GROUP_REFRESH,
        );
        self.person_poll.watch(
            &worker.lookups,
            Slot::Person,
            self.app
                .person
                .as_ref()
                .filter(|_| online)
                .map(|view| Watch::Person(view.identity.clone())),
            GROUP_REFRESH,
        );
        let tab = self.app.inspector.tab;
        self.detail_poll.watch(
            &worker.commands,
            Slot::Detail,
            group
                .filter(|_| self.app.details_open && tab != Detail::Members)
                .map(|channel| Watch::Detail(channel, tab)),
            DETAIL_REFRESH,
        );
    }

    fn enqueue(&self, query: Query) -> bool {
        self.worker
            .as_ref()
            .is_some_and(|w| w.commands.send(query).is_ok())
    }

    fn handle(&mut self, event: Event) {
        match event {
            Event::Preview(key, result) => self.app.previews.complete(key, result),
            Event::Workspace(result) => {
                self.workspace_poll.busy = false;
                match *result {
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
                            self.mentions_poll.invalidate();
                        }
                        self.app.online = true;
                        self.app.connection_error = None;
                        let channels_changed = self
                            .app
                            .workspace
                            .as_ref()
                            .is_none_or(|old| old.channels != workspace.channels);
                        if channels_changed {
                            self.mentions_poll.invalidate();
                        }
                        self.app.workspace = Some(workspace);
                        self.refresh_own_face();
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
                if self.app.stream.as_ref() != Some(&key.stream) || self.app.anchor != key.anchor {
                    return;
                }
                match result {
                    Ok(page) => {
                        self.app.page_error = None;
                        self.app.newer = page.newer;
                        if let Anchor::Detached(target) = &self.app.anchor {
                            let target = target.clone();
                            if let Some(root) = page
                                .activity
                                .iter()
                                .find(|activity| activity.message == target)
                                .and_then(|activity| activity.root.clone())
                            {
                                self.history(Anchor::Around(root.clone()));
                                self.app.timeline.jump_to(root);
                                self.open_thread(target, false, None);
                                return;
                            }
                            self.history(Anchor::Around(target.clone()));
                            self.app.newer = page.newer;
                            self.app.timeline.jump_to(target);
                        }
                        let activity = page.activity;
                        let page = page.history;
                        if !self.app.is_group()
                            && let Some(identity) =
                                self.app.workspace.as_ref().map(|w| &w.identity.identity)
                            && let Some(other) =
                                page.items.iter().find(|item| &item.author != identity)
                        {
                            let label = literal(short(&other.author), false);
                            if let std::collections::hash_map::Entry::Vacant(entry) =
                                self.app.dm_labels.entry(key.stream.channel)
                            {
                                entry.insert(label);
                                self.app.rebuild_sidebar();
                            }
                        }
                        self.request_originals(&page.items);
                        self.app.timeline.accept_with_activity(page, activity);
                    }
                    Err(airc_daemon::client::Error::Api(error))
                        if matches!(key.anchor, Anchor::Detached(_))
                            && error.code == "not_found" => {}
                    Err(error) => {
                        if matches!(key.anchor, Anchor::Around(_)) {
                            self.app.timeline.reset(false);
                        }
                        self.app.page_error = Some(error_text(&error));
                    }
                }
            }
            Event::Thread(key, result) => {
                self.thread_poll.busy = false;
                let Some(thread) = self.app.thread.as_mut().filter(|thread| thread.key == key)
                else {
                    return;
                };
                match result {
                    Ok(page) if page.sub == key.stream.sub => {
                        let wanted = crate::forward::unknown(
                            &self.ctx,
                            std::iter::once(&page.root).chain(&page.replies),
                        );
                        thread.accept(*page);
                        let notice = thread.notice.take();
                        for wanted in wanted {
                            self.lookup(Query::Original(wanted));
                        }
                        if let Some(notice) = notice {
                            self.lookup(Query::MentionRead(key.stream.channel, notice));
                        }
                    }
                    Ok(_) => thread.error = Some("This message belongs to another stream.".into()),
                    Err(error) => {
                        thread.timeline.reset(false);
                        thread.error = Some(error_text(&error));
                    }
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
                            let cards: HashMap<_, _> = group
                                .cards
                                .iter()
                                .filter(|card| !card.display_name.trim().is_empty())
                                .map(|card| {
                                    (card.identity.clone(), literal(&card.display_name, false))
                                })
                                .collect();
                            self.app
                                .known
                                .extend(cards.iter().map(|(k, v)| (k.clone(), v.clone())));
                            // The other member of a direct channel has no
                            // card in it before its daemon tracks it.
                            let mut names = if self.app.is_group() {
                                HashMap::new()
                            } else {
                                self.app.direct_names()
                            };
                            names.extend(cards);
                            if names != self.app.names {
                                self.app.names = names;
                                self.app.timeline.names_changed();
                                if let Some(thread) = &mut self.app.thread {
                                    thread.timeline.names_changed();
                                }
                            }
                            self.app.group = Some(group);
                            self.request_faces();
                            self.refresh_people();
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
            Event::Person(identity, result) => {
                self.person_poll.busy = false;
                if let Some(view) = self
                    .app
                    .person
                    .as_mut()
                    .filter(|view| view.identity == identity)
                {
                    match result {
                        Ok(profile) => {
                            view.error = None;
                            view.profile = Some(*profile);
                        }
                        Err(error) => view.error = Some(error_text(&error)),
                    }
                    self.request_person_face();
                }
            }
            Event::Write(result) => self.finish_write(result),
            Event::Avatar(token, face) => {
                if let Some(face) = face {
                    self.app.faces.insert(token, face);
                    self.refresh_people();
                }
            }
            Event::AvatarPrepared(result) => {
                if let Some(pane) = &mut self.app.profile {
                    pane.picture_ready(&self.ctx, result);
                }
            }
            Event::AttachmentLoaded(destination, result) => {
                if let Some(draft) = self.app.drafts.get_mut(&destination) {
                    draft.loading_image = false;
                    draft.focus = true;
                    match result {
                        Ok(image) => draft.image = Some(image),
                        Err(error) => draft.error = Some(error),
                    }
                }
            }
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
                        self.mentions_poll.invalidate();
                    }
                    Err(error) => {
                        self.app.ack_retry = Some(self.now + WORKSPACE_REFRESH);
                        self.app.note = Some((error_text(&error), true));
                    }
                }
            }
            Event::Search(serial, result) => {
                self.app.finder.receive(
                    serial,
                    result.map_err(|error| error_text(&error)),
                    self.app
                        .workspace
                        .as_ref()
                        .map_or(&[][..], |workspace| workspace.channels.as_slice()),
                    &self.app.dm_labels,
                );
            }
            Event::Mentions(result) => {
                self.mentions_poll.busy = false;
                self.app.finder.receive_mentions(
                    result.map_err(|error| error_text(&error)),
                    self.app
                        .workspace
                        .as_ref()
                        .map_or(&[][..], |workspace| workspace.channels.as_slice()),
                    &self.app.dm_labels,
                );
            }
            Event::Later(result) => {
                self.later_poll.busy = false;
                let changed = self
                    .app
                    .later
                    .receive(&self.ctx, result.map_err(|error| error_text(&error)));
                if changed {
                    self.app.timeline.names_changed();
                    if let Some(thread) = &mut self.app.thread {
                        thread.timeline.names_changed();
                    }
                }
            }
            Event::Original(key, result) => {
                let original = match result {
                    Ok(message) if !message.text.is_empty() || message.forwarded.is_some() => {
                        let location = self
                            .app
                            .dm_labels
                            .get(&key.0)
                            .cloned()
                            .or_else(|| {
                                self.app.workspace.as_ref().and_then(|workspace| {
                                    workspace
                                        .channels
                                        .iter()
                                        .find(|channel| channel.channel == key.0)
                                        .map(|channel| {
                                            if channel.kind == "group" {
                                                format!("#{}", panels::title(channel))
                                            } else {
                                                panels::title(channel)
                                            }
                                        })
                                })
                            })
                            .unwrap_or_else(|| short(&key.0).to_owned());
                        crate::forward::Original::Held {
                            author: self
                                .app
                                .names
                                .get(&message.author)
                                .cloned()
                                .unwrap_or_else(|| short(&message.author).to_owned()),
                            location,
                            timestamp_ms: message.timestamp_ms,
                            text: message.text,
                        }
                    }
                    _ => crate::forward::Original::Unreadable,
                };
                crate::forward::store(&self.ctx, key, original);
                self.app.timeline.names_changed();
                if let Some(thread) = &mut self.app.thread {
                    thread.timeline.names_changed();
                }
            }
            Event::MentionRead(notice, result) => {
                match result {
                    Ok(()) => self.app.finder.remove_mention(&notice),
                    Err(error) => self.app.note = Some((error_text(&error), true)),
                }
                self.mentions_poll.invalidate();
            }
            Event::Jump(serial, target, result) => {
                if self.app.pending_jump != Some(serial) {
                    return;
                }
                self.app.pending_jump = None;
                match result {
                    Ok(context) => {
                        self.app.finder.open = false;
                        self.app.scope = Scope::Home;
                        self.app.filter.clear();
                        self.select(Stream {
                            channel: target.channel.clone(),
                            sub: context.sub,
                        });
                        self.app.rebuild_sidebar();
                        let detached = context
                            .page
                            .items
                            .first()
                            .is_some_and(|item| item.position == 0);
                        let root = context
                            .activity
                            .iter()
                            .find(|activity| activity.message == target.message)
                            .and_then(|activity| activity.root.clone());
                        if let Some(root) = root {
                            self.history(Anchor::Around(root.clone()));
                            self.app.timeline.jump_to(root);
                            self.open_thread(target.message, false, target.notice);
                        } else {
                            self.app.thread = None;
                            self.history(if detached {
                                Anchor::Detached(target.message.clone())
                            } else {
                                Anchor::Around(target.message.clone())
                            });
                            self.app.newer = context.newer;
                            self.app
                                .timeline
                                .accept_with_activity(context.page, context.activity);
                            self.app.timeline.jump_to(target.message);
                            if let Some(notice) = target.notice {
                                self.lookup(Query::MentionRead(target.channel, notice));
                            }
                        }
                    }
                    Err(error) => {
                        let note = error_text(&error);
                        if self.app.finder.open {
                            self.app.finder.jump_error = Some(note);
                        } else {
                            self.app.note = Some((note, true));
                        }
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
        self.app.held_unread = None;
        self.app.stream = Some(stream);
        self.app.thread = None;
        self.app.anchor = Anchor::Latest;
        self.app.newer = false;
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
            if !self.app.is_group() {
                self.app.names = self.app.direct_names();
            }
            self.app.refresh_inspector();
            self.group_poll.invalidate();
            self.detail_poll.invalidate();
        }
        if !self.app.is_group() {
            self.app.details_open = false;
        }
        self.app.rebuild_sidebar();
    }

    fn history(&mut self, anchor: Anchor) {
        self.app
            .timeline
            .reset(matches!(anchor, Anchor::Latest | Anchor::Before(_)));
        self.app.anchor = anchor;
        self.app.newer = false;
        self.app.note = None;
        self.app.page_error = None;
        self.page_poll.invalidate();
    }

    /// Opens the profile pane of `identity`, or the profile window for this
    /// identity's own.
    fn open_person(&mut self, identity: String) {
        let Some(workspace) = &self.app.workspace else {
            return;
        };
        if workspace.identity.identity == identity {
            let tab = profile::Tab::Profile;
            self.app.profile = Some(ProfilePane::new(workspace, tab));
            return;
        }
        if self.app.person.as_ref().map(|view| &view.identity) != Some(&identity) {
            self.app.person = Some(PersonView::new(identity));
        }
        self.person_poll.invalidate();
    }

    /// Asks for the picture of the participant whose profile is open.
    fn request_person_face(&mut self) {
        if !self.preferences.pictures {
            return;
        }
        let Some((profile, channel)) = self.app.person.as_ref().and_then(|view| {
            let profile = view.profile.as_ref()?;
            Some((profile, profile.card_channel.clone()?))
        }) else {
            return;
        };
        let Some(token) = profile
            .card
            .as_ref()
            .and_then(|card| card.avatar.as_ref())
            .map(|avatar| avatar.token.clone())
        else {
            return;
        };
        let identity = profile.identity.clone();
        if !self.app.faces.contains_key(&token) && self.app.face_requests.insert(token.clone()) {
            self.lookup(Query::Avatar {
                channel,
                identity,
                token,
            });
        }
    }

    fn person_pane(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let Some(view) = &self.app.person else {
            return;
        };
        let face = view
            .profile
            .as_ref()
            .and_then(|profile| profile.card.as_ref())
            .and_then(|card| card.avatar.as_ref())
            .filter(|_| self.preferences.pictures)
            .and_then(|avatar| self.app.faces.get(&avatar.token));
        if let Some(action) = person::pane(ui, view, face) {
            actions.push(Action::Person(action));
        }
    }

    /// Shows the direct channel with `identity`, opening it when the daemon
    /// does not track it yet. `name` is what the click showed; without it
    /// the name the open channel knows the identity by is used.
    fn direct(&mut self, identity: String, name: Option<String>) {
        let Some(workspace) = &self.app.workspace else {
            return;
        };
        if workspace.identity.identity == identity {
            return;
        }
        let label = name
            .or_else(|| self.app.names.get(&identity).cloned())
            .or_else(|| self.app.known.get(&identity).cloned())
            .unwrap_or_else(|| literal(short(&identity), false));
        let held = workspace
            .channels
            .iter()
            .find(|channel| channel.peer.as_deref() == Some(identity.as_str()))
            .map(|channel| channel.channel.clone());
        match held {
            Some(channel) => {
                self.app.dm_labels.insert(channel.clone(), label);
                self.select(Stream::main(channel));
            }
            None => self.begin_write(
                Request::ChannelDirect { identity },
                PendingWrite::Direct(label),
            ),
        }
    }

    fn begin_write(&mut self, request: Request, target: PendingWrite) {
        self.begin_operation(Query::Write(request), target);
    }

    fn begin_operation(&mut self, query: Query, target: PendingWrite) {
        if self.app.pending_write.is_none() && self.enqueue(query) {
            self.app.pending_write = Some(target);
        }
    }

    fn finish_write(&mut self, result: Result<WriteResult, airc_daemon::client::Error>) {
        let Some(target) = self.app.pending_write.take() else {
            return;
        };
        if let PendingWrite::Send(destination) = target {
            match result {
                Ok(_) => self.finish_send(destination),
                Err(error) => {
                    self.app.drafts.entry(destination).or_default().error =
                        Some(error_text(&error));
                }
            }
            return;
        }
        if matches!(target, PendingWrite::Profile) {
            match result {
                Ok(WriteResult::Profile(state)) => {
                    if let Some(pane) = &mut self.app.profile {
                        pane.saved(&state);
                    }
                    if let Some(workspace) = &mut self.app.workspace {
                        workspace.profile = state;
                    }
                    self.refresh_own_face();
                    self.group_poll.invalidate();
                    self.workspace_poll.invalidate();
                }
                Ok(_) => {}
                Err(error) => {
                    if let Some(pane) = &mut self.app.profile {
                        pane.error = Some(error_text(&error));
                    }
                }
            }
            return;
        }
        if matches!(
            target,
            PendingWrite::Reaction
                | PendingWrite::Watch
                | PendingWrite::Unread
                | PendingWrite::Later
        ) {
            match result {
                Ok(_) => {
                    self.page_poll.invalidate();
                    self.thread_poll.invalidate();
                    if matches!(target, PendingWrite::Unread) {
                        self.workspace_poll.invalidate();
                    }
                    if matches!(target, PendingWrite::Later) {
                        self.later_poll.invalidate();
                    }
                }
                Err(error) => self.app.note = Some((error_text(&error), true)),
            }
            return;
        }
        let result = match result {
            Ok(result) => result,
            Err(error) => {
                let error = error_text(&error);
                if let Some(dialog) = &mut self.app.modal {
                    dialog.error = Some(error);
                } else if matches!(target, PendingWrite::Direct(_)) {
                    self.app.note = Some((error, true));
                }
                return;
            }
        };
        self.app.modal = None;
        match result {
            WriteResult::Channel(channel) => {
                if let PendingWrite::Direct(label) = target {
                    self.app.dm_labels.insert(channel.channel.clone(), label);
                }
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
            WriteResult::Profile(_) | WriteResult::Updated => {}
        }
        self.workspace_poll.invalidate();
        self.page_poll.invalidate();
        self.group_poll.invalidate();
        self.detail_poll.invalidate();
    }

    fn act(&mut self, action: Action) {
        match action {
            Action::Rail(RailAction::Scope(scope)) => {
                self.app.later.open = false;
                if scope != self.app.scope {
                    self.app.scope = scope;
                    self.app.filter.clear();
                    self.app.rebuild_sidebar();
                }
            }
            Action::Rail(RailAction::Conversation(action)) => self.act(Action::Navigation(action)),
            Action::Rail(RailAction::Mentions) => {
                self.app.finder.open_mentions();
                self.mentions_poll.invalidate();
            }
            Action::Rail(RailAction::Later) => {
                self.app.later.open = true;
                self.later_poll.invalidate();
            }
            Action::Later(LaterAction::Open(target)) => self.jump(target),
            Action::Later(LaterAction::Done(target)) => self.begin_write(
                Request::MessageSave {
                    channel: target.channel,
                    message: target.message,
                    remind_ms: None,
                    remove: true,
                },
                PendingWrite::Later,
            ),
            Action::Rail(RailAction::Identity) => {
                if let Some(workspace) = &self.app.workspace {
                    let tab = if workspace.profile.card.is_none() {
                        profile::Tab::Profile
                    } else {
                        profile::Tab::Status
                    };
                    self.app.profile = Some(ProfilePane::new(workspace, tab));
                }
            }
            Action::Profile(ProfileAction::Close) => {
                if self.app.pending_write.is_none() {
                    self.app.profile = None;
                }
            }
            Action::Profile(ProfileAction::Submit(request)) => {
                self.begin_write(request, PendingWrite::Profile);
            }
            Action::Profile(ProfileAction::PickPicture) => {
                if let Some(path) = attachment::pick() {
                    let queued = self.lookup(Query::PrepareAvatar(path));
                    if let Some(pane) = &mut self.app.profile {
                        pane.preparing = queued;
                    }
                }
            }
            Action::Profile(ProfileAction::Preferences(preferences)) => {
                self.set_preferences(preferences);
            }
            Action::Navigation(NavAction::Select(stream)) => {
                self.app.pending_jump = None;
                if self.app.stream.as_ref() == Some(&stream) && self.app.anchor != Anchor::Latest {
                    self.history(Anchor::Latest);
                }
                self.select(stream);
            }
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
                self.app.details_open = self.app.person.take().is_some() || !self.app.details_open;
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
            Action::Info(InfoAction::Direct(identity, name)) => self.direct(identity, Some(name)),
            Action::Message(message::Action::Direct(identity)) => self.direct(identity, None),
            Action::Message(message::Action::Person(identity))
            | Action::Info(InfoAction::Person(identity)) => self.open_person(identity),
            Action::Person(PersonAction::Close) => {
                self.app.person = None;
            }
            Action::Person(PersonAction::Open(identity)) => self.open_person(identity),
            Action::Person(PersonAction::Direct(identity, name)) => self.direct(identity, name),
            Action::Person(PersonAction::Channel(channel)) => self.select(Stream::main(channel)),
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
                    self.history(Anchor::Before(position));
                }
            }
            Action::Newer => {
                if let Some(last) = self
                    .app
                    .timeline
                    .page
                    .as_ref()
                    .and_then(|page| page.items.last())
                {
                    self.history(Anchor::After(last.position));
                }
            }
            Action::Latest => {
                self.app.pending_jump = None;
                if self.app.anchor != Anchor::Latest {
                    self.history(Anchor::Latest);
                } else {
                    self.app.timeline.jump_latest();
                }
            }
            Action::Message(message::Action::Inspect(id)) => {
                let item = self
                    .app
                    .timeline
                    .item(&id)
                    .or_else(|| self.app.thread.as_ref()?.timeline.item(&id))
                    .cloned();
                if let Some(item) = item {
                    self.app.open(Content::Message(item));
                }
            }
            Action::Message(message::Action::Reply(id)) => self.open_thread(id, true, None),
            Action::Message(message::Action::Watch { id, watch }) => {
                if let Some(stream) = &self.app.stream {
                    self.begin_write(
                        Request::MessageWatch {
                            channel: stream.channel.clone(),
                            message: id,
                            watch: Some(watch),
                        },
                        PendingWrite::Watch,
                    );
                }
            }
            Action::Message(message::Action::Save {
                id,
                remind_ms,
                remove,
            }) => {
                if let Some(stream) = &self.app.stream {
                    self.begin_write(
                        Request::MessageSave {
                            channel: stream.channel.clone(),
                            message: id,
                            remind_ms,
                            remove,
                        },
                        PendingWrite::Later,
                    );
                }
            }
            Action::Message(message::Action::Original { channel, message }) => {
                self.jump(Target {
                    channel,
                    message,
                    fetch: false,
                    notice: None,
                });
            }
            Action::Message(message::Action::Forward(id)) => {
                if let Some(stream) = &self.app.stream {
                    let choices = self
                        .app
                        .workspace
                        .as_ref()
                        .map_or(&[][..], |workspace| workspace.channels.as_slice())
                        .iter()
                        .filter(|channel| channel.member)
                        .map(|channel| {
                            let title = self
                                .app
                                .dm_labels
                                .get(&channel.channel)
                                .cloned()
                                .unwrap_or_else(|| panels::title(channel));
                            (channel.channel.clone(), title)
                        })
                        .collect();
                    self.app.open(Content::Forward(ForwardForm::new(
                        stream.channel.clone(),
                        id,
                        choices,
                    )));
                }
            }
            Action::Message(message::Action::Unread(id)) => {
                if let Some(stream) = &self.app.stream {
                    self.app.held_unread = Some(stream.clone());
                    self.begin_write(
                        Request::MessageUnread {
                            channel: stream.channel.clone(),
                            message: id,
                        },
                        PendingWrite::Unread,
                    );
                }
            }
            Action::Message(message::Action::React { id, emoji, active }) => {
                if let Some(stream) = &self.app.stream {
                    self.begin_write(
                        Request::MessageReact {
                            channel: stream.channel.clone(),
                            message: id,
                            emoji,
                            active,
                            idem: None,
                        },
                        PendingWrite::Reaction,
                    );
                }
            }
            Action::Thread(thread::Action::Close) => self.app.thread = None,
            Action::Thread(thread::Action::Watch(watch)) => {
                if let Some(thread) = &self.app.thread {
                    self.begin_write(
                        Request::MessageWatch {
                            channel: thread.key.stream.channel.clone(),
                            message: thread.key.message.clone(),
                            watch: Some(watch),
                        },
                        PendingWrite::Watch,
                    );
                }
            }
            Action::Thread(thread::Action::Message(action)) => self.act(Action::Message(action)),
            Action::Thread(thread::Action::Page { before, after }) => {
                if let Some(thread) = &mut self.app.thread {
                    thread.key.before = before;
                    thread.key.after = after;
                    thread.timeline.reset(after.is_none());
                    self.thread_poll.invalidate();
                }
            }
            Action::Thread(thread::Action::Latest) => {
                if let Some(thread) = &mut self.app.thread {
                    if let Some(root) = &thread.root {
                        thread.key.message.clone_from(root);
                    }
                    thread.key.before = None;
                    thread.key.after = None;
                    thread.timeline.reset(true);
                    self.thread_poll.invalidate();
                }
            }
            Action::Thread(thread::Action::Composer(action)) => {
                if let Some(thread) = &self.app.thread
                    && let Some(root) = &thread.root
                {
                    self.compose(
                        Destination {
                            stream: thread.key.stream.clone(),
                            reply_to: Some(root.clone()),
                        },
                        action,
                    );
                }
            }
            Action::Message(message::Action::Reference { id }) => {
                if let Some(stream) = &self.app.stream {
                    self.jump(Target {
                        channel: stream.channel.clone(),
                        message: id,
                        fetch: true,
                        notice: None,
                    });
                }
            }
            Action::OpenSearch => self.app.finder.open(),
            Action::Finder(FinderAction::Close) => {
                self.app.pending_jump = None;
                self.app.finder.open = false;
            }
            Action::Finder(FinderAction::Open(target)) => self.jump(target),
            Action::Finder(FinderAction::Search(query)) => {
                self.app.pending_jump = None;
                self.lookup_serial += 1;
                let serial = self.lookup_serial;
                if self.lookup(Query::Search(serial, query.clone())) {
                    self.app.finder.begin(serial, query);
                }
            }
            Action::Composer(destination, action) => self.compose(destination, action),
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
            Action::Daemon => {
                self.app.daemon = Some(DaemonPane::new(&self.ctx, &self.paths));
                self.workspace_poll.invalidate();
            }
            Action::CloseDaemon => self.app.daemon = None,
        }
    }

    /// Decodes the profile's own avatar when it changes.
    fn refresh_own_face(&mut self) {
        let hex = self
            .app
            .workspace
            .as_ref()
            .and_then(|workspace| workspace.profile.card.as_ref())
            .and_then(|card| card.avatar.clone());
        if self.app.own_face.as_ref().map(|(old, _)| old) == hex.as_ref() {
            return;
        }
        self.app.own_face = hex.and_then(|hex| {
            let face = hex::decode(&hex)
                .ok()
                .and_then(|bytes| people::texture(&self.ctx, &bytes))?;
            Some((hex, face))
        });
        self.refresh_people();
    }

    /// Asks for the avatars of the channel in view that are not loaded.
    fn request_faces(&mut self) {
        let Some(group) = &self.app.group else {
            return;
        };
        let Some(stream) = &self.app.stream else {
            return;
        };
        let wanted: Vec<_> = group
            .cards
            .iter()
            .filter(|card| self.preferences.pictures || card.me)
            .filter_map(|card| Some((card.identity.clone(), card.avatar.as_ref()?.token.clone())))
            .filter(|(_, token)| !self.app.faces.contains_key(token))
            .collect();
        for (identity, token) in wanted {
            if self.app.face_requests.insert(token.clone()) {
                self.lookup(Query::Avatar {
                    channel: stream.channel.clone(),
                    identity,
                    token,
                });
            }
        }
    }

    /// Publishes pictures and statuses of the channel in view, and of the
    /// local identity, to the views painted from now on.
    fn refresh_people(&self) {
        let mut people = People::default();
        if let Some(group) = &self.app.group {
            for card in &group.cards {
                if let Some(face) = card
                    .avatar
                    .as_ref()
                    .filter(|_| self.preferences.pictures || card.me)
                    .and_then(|avatar| self.app.faces.get(&avatar.token))
                {
                    people.faces.insert(card.identity.clone(), face.clone());
                }
            }
            people.glances = person::glances(&group.cards);
            for status in &group.statuses {
                people
                    .statuses
                    .insert(status.identity.clone(), status.status.clone());
            }
        }
        if let Some(workspace) = &self.app.workspace {
            let me = &workspace.identity.identity;
            if let Some((_, face)) = &self.app.own_face {
                people
                    .faces
                    .entry(me.clone())
                    .or_insert_with(|| face.clone());
            }
            match &workspace.profile.status {
                Some(status) => {
                    people.statuses.insert(me.clone(), status.clone());
                }
                None => {
                    people.statuses.remove(me);
                }
            }
        }
        people.store(&self.ctx);
    }

    fn set_preferences(&mut self, preferences: Preferences) {
        let before = std::mem::replace(&mut self.preferences, preferences.clone());
        preferences.clone().store(&self.ctx);
        let saved = crate::settings::Settings::load(&self.paths).and_then(|settings| {
            crate::settings::Settings {
                preferences: preferences.clone(),
                ..settings
            }
            .save(&self.paths)
        });
        if let Err(error) = saved
            && let Some(pane) = &mut self.app.profile
        {
            pane.error = Some(format!("Could not save preferences: {error}"));
        }
        if before.clock != preferences.clock {
            self.app.timeline.names_changed();
            if let Some(thread) = &mut self.app.thread {
                thread.timeline.names_changed();
            }
        }
        if before.pictures != preferences.pictures {
            self.request_faces();
            self.refresh_people();
        }
    }

    fn open_thread(&mut self, message: String, focus: bool, notice: Option<String>) {
        if let Some(stream) = self.app.stream.clone() {
            self.app.person = None;
            self.app.thread = Some(Thread::new(stream, message, focus, notice));
            self.thread_poll.invalidate();
        }
    }

    fn compose(&mut self, destination: Destination, action: composer::Action) {
        if !self.app.can_write() || self.app.pending_write.is_some() {
            return;
        }
        let people = self.app.people();
        let Some(draft) = self.app.drafts.get_mut(&destination) else {
            return;
        };
        if draft.loading_image {
            return;
        }
        match action {
            composer::Action::PickImage => {
                draft.focus = true;
                if let Some(path) = attachment::pick() {
                    self.stage_image(destination, path);
                }
            }
            composer::Action::Send => {
                draft.error = None;
                let query = if let Some(staged) = &mut draft.image {
                    staged.retry.key(draft.text.clone()).map(|idem| {
                        Query::Upload(attachment::Upload {
                            destination: destination.clone(),
                            image: staged.image.clone(),
                            text: draft.text.clone(),
                            idem,
                        })
                    })
                } else if !draft.text.trim().is_empty() {
                    draft
                        .retry
                        .prepare(Request::MessageSend {
                            channel: destination.stream.channel.clone(),
                            sub: destination.stream.sub.clone(),
                            text: draft.text.clone(),
                            mentions: composer::mentioned(&draft.text, &people),
                            reply_to: destination.reply_to.clone(),
                            idem: None,
                        })
                        .map(Query::Write)
                } else {
                    return;
                };
                match query {
                    Ok(query) => self.begin_operation(query, PendingWrite::Send(destination)),
                    Err(error) => draft.error = Some(error),
                }
            }
        }
    }

    fn stage_image(&mut self, destination: Destination, path: std::path::PathBuf) {
        let queued = self.lookup(Query::LoadAttachment(destination.clone(), path));
        if let Some(draft) = self.app.drafts.get_mut(&destination) {
            draft.loading_image = queued;
            draft.error = (!queued).then(|| "Could not load the image.".to_owned());
            draft.focus = true;
        }
    }

    fn finish_send(&mut self, destination: Destination) {
        self.app.drafts.remove(&destination);
        self.page_poll.invalidate();
        if let Some(root) = destination.reply_to {
            if let Some(thread) = &mut self.app.thread
                && thread.key.stream == destination.stream
                && thread.root.as_ref() == Some(&root)
            {
                thread.key.message = root;
                thread.key.before = None;
                thread.key.after = None;
                thread.focus = true;
                thread.timeline.jump_latest();
            }
            self.thread_poll.invalidate();
        } else {
            if self.app.stream.as_ref() == Some(&destination.stream) {
                if self.app.anchor != Anchor::Latest {
                    self.history(Anchor::Latest);
                }
                self.app.timeline.jump_latest();
                self.app.focus_composer = true;
            }
            self.workspace_poll.invalidate();
            self.group_poll.invalidate();
            self.detail_poll.invalidate();
        }
    }

    fn thread_panel(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let can_write = self.app.can_write();
        let people = self.app.people();
        if let Some(thread) = &mut self.app.thread {
            let draft = thread.root.as_ref().map(|root| {
                self.app
                    .drafts
                    .entry(Destination {
                        stream: thread.key.stream.clone(),
                        reply_to: Some(root.clone()),
                    })
                    .or_default()
            });
            if let Some(action) = thread.show(
                ui,
                &self.app.names,
                &people,
                draft,
                can_write,
                self.app.pending_write.is_some(),
                &mut self.app.previews,
            ) {
                actions.push(Action::Thread(action));
            }
        }
    }

    /// Asks for the originals that forwards among `messages` name, once
    /// each.
    fn request_originals(&self, messages: &[airc_daemon::api::Message]) {
        for key in crate::forward::unknown(&self.ctx, messages) {
            self.lookup(Query::Original(key));
        }
    }

    fn lookup(&self, query: Query) -> bool {
        self.worker
            .as_ref()
            .is_some_and(|worker| worker.lookups.send(query).is_ok())
    }

    fn jump(&mut self, target: Target) {
        self.lookup_serial += 1;
        if self.lookup(Query::Jump(self.lookup_serial, target)) {
            self.app.pending_jump = Some(self.lookup_serial);
            self.app.finder.jump_error = None;
        }
    }

    fn top_bar(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        // On macOS the window has no title bar: its controls sit at the
        // toolbar's left edge.
        let margin = if cfg!(target_os = "macos") { 4 } else { 7 };
        Panel::top("toolbar")
            .frame(theme::panel(TOOLBAR, 14, margin))
            .show(ui, |ui| {
                let bar = ui.max_rect().expand2(egui::vec2(14.0, f32::from(margin)));
                let (rect, _) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), 26.0),
                    egui::Sense::hover(),
                );
                // Empty toolbar moves and zooms the window, as a title bar
                // would. Controls added after it take their own clicks.
                let sense = if cfg!(target_os = "macos") {
                    egui::Sense::click_and_drag()
                } else {
                    egui::Sense::hover()
                };
                let handle = ui.interact(bar, Id::unique("toolbar-drag"), sense);
                if handle.drag_started_by(egui::PointerButton::Primary) {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }
                if handle.double_clicked() {
                    let zoomed = ui.input(|input| input.viewport().maximized == Some(true));
                    ui.ctx()
                        .send_viewport_cmd(egui::ViewportCommand::Maximized(!zoomed));
                }
                if crate::discovery::search_button(
                    ui,
                    rect,
                    self.app.modal.is_none() && !self.app.finder.open,
                ) {
                    actions.push(Action::OpenSearch);
                }
                // The status button ends short of the window's edge.
                let status = rect.with_max_x(rect.max.x - 6.0);
                if panels::status(ui, status, self.app.online) {
                    actions.push(Action::Daemon);
                }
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
            if self.app.connection_error.is_some() {
                panels::empty(
                    ui,
                    "The daemon is offline",
                    "Start the daemon to open your workspace.",
                );
                ui.add_space(10.0);
                ui.vertical_centered(|ui| {
                    if ui.button("Show daemon").clicked() {
                        actions.push(Action::Daemon);
                    }
                });
            } else if self.app.online {
                panels::empty(
                    ui,
                    "Open a conversation",
                    "Create a channel or join with an invitation.",
                );
                ui.add_space(14.0);
                let (create, join) =
                    panels::centered_actions(ui, "Create channel", "Join a channel");
                if create {
                    actions.push(Action::Navigation(NavAction::Create));
                }
                if join {
                    actions.push(Action::Navigation(NavAction::Join));
                }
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
        let people = self.app.people();
        let member = self
            .app
            .group
            .as_ref()
            .and_then(|group| group.members.iter().find(|m| m.me));
        let role = member.map(|member| member.role);
        let group = self.app.is_group();
        let can_write = self.app.can_write();
        let channel_title = self.app.channel_title();
        let heading = sub.map_or_else(
            || channel_title.clone(),
            |sub| {
                format!(
                    "{channel_title}  /  {}",
                    panels::sub_title(sub).replace('.', "  /  ")
                )
            },
        );
        let destination = sub.map_or(channel_title.as_str(), |sub| {
            sub.path.as_deref().unwrap_or(sub.name.as_str())
        });
        let destination = literal(destination, false);
        let hint = if group {
            format!("Message #{destination}")
        } else {
            format!("Message {destination}")
        };
        self.header(ui, &stream, &heading, role, actions);

        Panel::bottom("compose")
            .show_separator_line(false)
            .frame(theme::panel(BACKGROUND, 19, 12))
            .show(ui, |ui| {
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
                let destination = Destination {
                    stream: stream.clone(),
                    reply_to: None,
                };
                let draft = self.app.drafts.entry(destination.clone()).or_default();
                let enabled = can_write && self.app.pending_write.is_none();
                let focus = std::mem::take(&mut self.app.focus_composer);
                if let Some(action) = composer::show(
                    ui,
                    draft,
                    &people,
                    enabled,
                    can_write,
                    &hint,
                    reply_disabled,
                    focus,
                    Id::unique("send-message"),
                ) {
                    actions.push(Action::Composer(destination, action));
                }
            });

        // Offline, every request fails for the one reason the banner gives.
        if !self.app.online && self.app.connection_error.is_some() {
            egui::Frame::new()
                .inner_margin(egui::Margin::symmetric(19, 6))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(
                                "The daemon is offline. Nothing is sent or received until \
                                 it runs.",
                            )
                            .color(WARNING),
                        );
                        if ui.button("Show daemon").clicked() {
                            actions.push(Action::Daemon);
                        }
                    });
                });
        }
        if matches!(self.app.anchor, Anchor::Detached(_)) {
            ui.label(caption(
                "Surrounding history is unavailable on this device.",
            ));
        }
        if let Some(error) = self.app.page_error.as_ref().filter(|_| self.app.online) {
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
            } else if self.app.anchor != Anchor::Latest {
                (
                    "No messages on this page",
                    "Use Back to latest to return to the conversation.",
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
        let can = message::Permissions {
            write: can_write,
            watch: self.app.online && self.app.is_group(),
            unread: self.app.online,
        };
        let previews = previews::View {
            cache: &mut self.app.previews,
            channel: &stream.channel,
        };
        let pane = ui.available_rect_before_wrap();
        if let Some(action) = self
            .app
            .timeline
            .show(ui, &self.app.names, can, Some(previews))
        {
            actions.push(Action::Message(action));
        }
        // Drawn over the messages: a row of its own would change the height
        // of the pane, and with it the place of every message, as it comes
        // and goes.
        if self.app.anchor == Anchor::Latest && !self.app.timeline.at_end {
            let button = egui::Rect::from_center_size(
                egui::pos2(pane.center().x, pane.bottom() - 24.0),
                egui::vec2(124.0, 28.0),
            );
            let jump = egui::Button::new("Jump to latest")
                .fill(theme::TOOLBAR)
                .stroke(egui::Stroke::new(1.0_f32, theme::BORDER))
                .corner_radius(14);
            if ui.put(button, jump).clicked() {
                actions.push(Action::Latest);
            }
        }
        if self.app.online
            && self.app.anchor == Anchor::Latest
            && self.app.held_unread.is_none()
            && self.app.pending_jump.is_none()
            && self.app.timeline.at_end
            && self.app.modal.is_none()
            && !self.app.finder.open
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
            let width = ui.available_width();
            ui.allocate_ui_with_layout(
                egui::vec2(width, 36.0),
                Layout::left_to_right(Align::Center),
                |ui| {
                    let icon = if sub.is_some() {
                        Icon::Branch
                    } else if is_group {
                        Icon::Channel
                    } else {
                        Icon::Direct
                    };
                    let (bounds, _) =
                        ui.allocate_exact_size(egui::vec2(24.0, 30.0), egui::Sense::hover());
                    icon.paint(ui.painter(), bounds.center(), 20.0, theme::MUTED);
                    ui.allocate_ui_with_layout(
                        egui::vec2(
                            (ui.available_width() - if is_group { 76.0 } else { 0.0 }).max(40.0),
                            30.0,
                        ),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.add(
                                egui::Label::new(identifiers::styled(
                                    heading,
                                    egui::FontId::new(20.0, theme::bold_family()),
                                    theme::TEXT,
                                ))
                                .truncate(),
                            )
                            .on_hover_ui(|ui| {
                                ui.label(identifiers::label(heading, 12.0, theme::TEXT));
                            })
                        },
                    );
                    if is_group {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let label = if self.app.details_open {
                                "Hide channel details"
                            } else {
                                "Show channel details"
                            };
                            if Icon::Details
                                .button(
                                    ui,
                                    Id::unique("conversation-details"),
                                    label,
                                    true,
                                    self.app.details_open,
                                )
                                .clicked()
                            {
                                actions.push(Action::Details);
                            }
                            if self.app.online && role.is_some() {
                                Icon::More.menu(
                                    ui,
                                    Id::unique("conversation-options"),
                                    "Channel actions",
                                    // Always shown: a control that waits
                                    // for the pointer takes no press from
                                    // an accessibility client.
                                    true,
                                    |ui| {
                                        if role == Some(Role::Admin) {
                                            if ui.button("Invite participants…").clicked() {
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
                                                        SubEdit::Description(
                                                            sub.description.clone(),
                                                        ),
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
                                                        actions.push(Action::Dialog(
                                                            Content::edit_sub(
                                                                stream.channel.clone(),
                                                                sub,
                                                                edit,
                                                            ),
                                                        ));
                                                        ui.close();
                                                    }
                                                }
                                            }
                                            ui.separator();
                                        }
                                        if ui.button("Follow sub-channels…").clicked() {
                                            let form = crate::dialog::SubscriptionForm::new(
                                                stream.channel.clone(),
                                                self.app.channel_title(),
                                                self.app
                                                    .group
                                                    .as_ref()
                                                    .map_or(&Default::default(), |group| {
                                                        &group.subscriptions.patterns
                                                    }),
                                                self.app.group.iter().flat_map(|group| {
                                                    group.subchannels.iter().map(|sub| {
                                                        (
                                                            sub.id.clone(),
                                                            sub.path.clone(),
                                                            panels::sub_title(sub),
                                                        )
                                                    })
                                                }),
                                            );
                                            actions
                                                .push(Action::Dialog(Content::Subscriptions(form)));
                                            ui.close();
                                        }
                                    },
                                );
                            }
                        });
                    }
                },
            );
            if let Some(sub) = sub
                && (sub.archived || !sub.description.is_empty())
            {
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
            let older = self
                .app
                .timeline
                .page
                .as_ref()
                .is_some_and(|page| page.older);
            if older || self.app.anchor != Anchor::Latest {
                ui.horizontal(|ui| {
                    if older && ui.button("Load earlier messages").clicked() {
                        actions.push(Action::Earlier);
                    }
                    if self.app.anchor != Anchor::Latest {
                        if self.app.newer && ui.button("Newer").clicked() {
                            actions.push(Action::Newer);
                        }
                        if ui.button("Back to latest").clicked() {
                            actions.push(Action::Latest);
                        }
                    }
                });
            }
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

    fn can_write(&self) -> bool {
        self.online
            && self.stream.as_ref().is_some_and(|stream| {
                let sub = self.subchannel();
                (stream.sub.is_none() || sub.is_some_and(|sub| !sub.archived))
                    && (!self.is_group()
                        || self.group.as_ref().is_some_and(|group| {
                            group.members.iter().any(|member| {
                                member.me && matches!(member.role, Role::Writer | Role::Admin)
                            })
                        }))
            })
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

    /// The other members of the open channel that have a display name, by
    /// name: those a message can address with `@`.
    fn people(&self) -> Vec<(String, String)> {
        let me = self
            .workspace
            .as_ref()
            .map(|w| w.identity.identity.as_str());
        let mut people: Vec<_> = self
            .names
            .iter()
            .filter(|(identity, _)| Some(identity.as_str()) != me)
            .map(|(identity, name)| (identity.clone(), name.clone()))
            .collect();
        people.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(&b.0)));
        people
    }

    /// The names a direct channel shows its members by: those read from
    /// group channels, and this identity's own.
    fn direct_names(&self) -> HashMap<String, String> {
        let mut names = self.known.clone();
        if let Some(workspace) = &self.workspace
            && let Some(card) = &workspace.profile.card
            && !card.display_name.trim().is_empty()
        {
            names.insert(
                workspace.identity.identity.clone(),
                literal(&card.display_name, false),
            );
        }
        names
    }

    fn rebuild_sidebar(&mut self) {
        // A direct channel is listed under the known name of its other
        // member.
        if let Some(workspace) = &self.workspace {
            for channel in &workspace.channels {
                if let Some(name) = channel.peer.as_ref().and_then(|peer| self.known.get(peer)) {
                    self.dm_labels.insert(channel.channel.clone(), name.clone());
                }
            }
        }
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
            self.scope,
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
    Rail(RailAction),
    Profile(ProfileAction),
    Navigation(NavAction),
    Dialog(Content),
    DialogAction(DialogAction),
    Details,
    Info(InfoAction),
    Message(message::Action),
    Thread(thread::Action),
    Person(PersonAction),
    OpenSearch,
    Finder(FinderAction),
    Later(LaterAction),
    Earlier,
    Newer,
    Latest,
    Composer(Destination, composer::Action),
    Ack(u64),
    Reconnect,
    Daemon,
    CloseDaemon,
}

fn error_text(error: &airc_daemon::client::Error) -> String {
    literal(&error.to_string(), true)
}

#[cfg(test)]
mod tests;
