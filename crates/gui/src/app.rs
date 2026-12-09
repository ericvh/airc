//! Desktop workspace state and frame lifecycle.

use std::collections::HashMap;
use std::time::Instant;

use airc_state::Paths;
use egui::{Context, Ui};

use crate::attachment::{self, Destination};
use crate::daemon::{Anchor, Details, Group, Query, Stream, Worker, Workspace};
use crate::dialog::{Dialog, Retry};
use crate::finder::Finder;
use crate::panels::{Inspector, Scope, Sidebar};
use crate::participant::ParticipantView;
use crate::preferences::Preferences;
use crate::previews;
use crate::profile::ProfilePane;
use crate::service::DaemonPane;
use crate::theme::{self, literal};
use crate::thread::Thread;
use crate::timeline::Timeline;
use airc_api::endpoint::Endpoint;

mod actions;
mod compose;
mod connections;
mod drop;
mod events;
mod menu;
mod notify;
mod view;
mod workspace;
mod writes;

use connections::Connections;
use events::Poll;
use writes::PendingWrite;

/// Composable chat workspace. All socket I/O runs outside the egui frame.
pub struct Chat {
    app: App,
    ctx: Context,
    paths: Paths,
    connections: Connections,
    remote: Option<airc_api::ssh::Tunnel>,
    preferences: Preferences,
    /// Whether the window could be seen when last asked.
    visible: bool,
    /// Whether the window had keyboard focus in its last frame.
    focused: bool,
    /// Desktop notifications of this workspace.
    alerts: crate::notify::Alerts,
    alerts_poll: Poll,
    worker: Option<Worker>,
    now: Instant,
    workspace_poll: Poll,
    group_poll: Poll,
    page_poll: Poll,
    detail_poll: Poll,
    lookup_serial: u64,
    activity_poll: Poll,
    later_poll: Poll,
    thread_poll: Poll,
    participant_poll: Poll,
    /// The file chooser that is open, and what its choice is for.
    picking: Option<(Picked, crate::picker::Pending)>,
}

/// What an open file chooser picks.
enum Picked {
    /// An image to attach to this draft.
    Attachment(Destination),
    /// The profile picture.
    Picture,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum JumpSource {
    Activity,
    Search,
    Conversation,
}

#[derive(Clone, Copy)]
struct PendingJump {
    serial: u64,
    source: JumpSource,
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
    /// Members of direct channels whose names were asked for, and the
    /// direct channels held when they were asked. A new direct channel
    /// asks again for the members still unnamed.
    names_asked: (std::collections::HashSet<String>, Vec<String>),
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
    activity: crate::activity::Feed,
    patch: Option<crate::patch::Pane>,
    reaction_menu: Option<(String, bool)>,
    later: crate::later::Later,
    pending_jump: Option<PendingJump>,
    pending_ack: Option<(Stream, u64)>,
    ack_retry: Option<Instant>,
    /// The stream in which a message was marked unread. Its read cursor
    /// stays where that put it until another stream is opened.
    held_unread: Option<Stream>,
    note: Option<(String, bool)>,
    profile: Option<ProfilePane>,
    /// The profile pane of another participant, while it is open.
    participant: Option<ParticipantView>,
    /// The daemon window, while it is open.
    daemon: Option<DaemonPane>,
    /// Avatar textures by token, and the tokens asked for.
    faces: HashMap<String, egui::TextureHandle>,
    face_requests: HashMap<crate::daemon::AvatarRequest, Option<Instant>>,
    /// The profile's own avatar, by its hexadecimal bytes.
    own_face: Option<(String, egui::TextureHandle)>,
    /// Conversations that raise no notification.
    muted: crate::settings::Muted,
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

impl Chat {
    /// Connects to the daemon serving `paths`. A stopped daemon is retried automatically.
    pub fn connect(ctx: &Context, paths: Paths) -> Self {
        let settings = crate::settings::Settings::load(&paths).unwrap_or_default();
        Self::connect_with_settings(ctx, paths, &settings)
    }

    /// Connects with settings already loaded by the launcher.
    pub fn connect_with_settings(
        ctx: &Context,
        paths: Paths,
        settings: &crate::settings::Settings,
    ) -> Self {
        Self::session(ctx, paths, settings, None)
    }

    fn session(
        ctx: &Context,
        paths: Paths,
        settings: &crate::settings::Settings,
        remote: Option<airc_api::ssh::Tunnel>,
    ) -> Self {
        crate::syntax::prewarm();
        settings.typography.store(ctx);
        ctx.options_mut(|options| options.zoom_with_keyboard = false);
        theme::install(ctx);
        let mut app = App::default();
        if remote.is_some() {
            crate::forge::Links::clear(ctx);
        } else if let Err(error) = crate::forge::Links::install(ctx, &paths.dir) {
            app.note = Some((literal(&error, false), true));
        }
        app.muted = settings.muted.clone();
        let preferences = settings.preferences.clone();
        preferences.clone().store(ctx);
        let mut alerts = crate::notify::Alerts::new(crate::notify::platform(ctx));
        alerts.authorize();
        // A state directory without an identity is set up first.
        if !cfg!(test) && remote.is_none() && !paths.keys().is_file() {
            app.daemon = Some(DaemonPane::new(ctx, &paths, &paths.dir, None));
        }
        let endpoint = remote.as_ref().map_or_else(
            || Endpoint::local(paths.clone()),
            |tunnel| tunnel.endpoint.clone(),
        );
        let worker = Worker::start(ctx.clone(), endpoint)
            .map_err(|error| app.connection_error = Some(error.to_string()))
            .ok();
        Self {
            app,
            ctx: ctx.clone(),
            connections: Connections::new(paths.clone(), settings),
            paths,
            remote,
            preferences,
            visible: true,
            focused: true,
            alerts,
            alerts_poll: Poll::default(),
            worker,
            now: Instant::now(),
            workspace_poll: Poll::default(),
            group_poll: Poll::default(),
            page_poll: Poll::default(),
            detail_poll: Poll::default(),
            lookup_serial: 0,
            activity_poll: Poll::default(),
            later_poll: Poll::default(),
            thread_poll: Poll::default(),
            participant_poll: Poll::default(),
            picking: None,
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

    /// Applies completed daemon requests and clicks on notifications.
    /// Runs before each frame and, while the window is hidden, in place of
    /// it, so that a hidden window still raises notifications.
    pub fn logic(&mut self) {
        self.now = Instant::now();
        while let Some(event) = self.worker.as_ref().and_then(|w| w.events.try_recv().ok()) {
            self.handle(event);
        }
        self.notification_clicks();
    }

    /// Draws the workspace and applies completed daemon requests.
    pub fn show(&mut self, ui: &mut Ui) {
        let ctx = &ui.ctx().clone();
        self.focused = ui.input(|input| input.focused);
        self.logic();
        self.poll_ssh_connection();
        self.poll_picker();
        self.desktop_shortcut(ui);
        let actions = self.paint_workspace(ui, ctx);
        self.drop_files(ctx);
        for action in actions {
            let switches_daemon = matches!(
                action,
                actions::Action::SwitchDaemon(_) | actions::Action::ConnectSsh(_)
            );
            self.act(action);
            // Remaining actions were painted for the old connection.
            if switches_daemon {
                break;
            }
        }
        self.app.previews.viewer(ctx);
        theme::pointer(ctx);
        if let Some(worker) = &self.worker {
            self.app.previews.dispatch(&worker.previews);
        }
        self.poll();
    }
}

fn error_text(error: &airc_api::client::Error) -> String {
    literal(&error.to_string(), true)
}

#[cfg(test)]
mod tests;
