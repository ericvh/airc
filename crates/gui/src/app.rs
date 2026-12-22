//! Desktop workspace state and frame lifecycle.

use std::collections::{BTreeSet, HashMap};
use std::time::Instant;

use airc_state::Paths;
use airc_state::settings::SettingsFile;
use egui::{Context, Ui};

use crate::attachment::{self, Destination};
use crate::daemon::{Anchor, Details, Group, Query, Stream, Worker, Workspace};
use crate::dialog::{Dialog, Retry};
use crate::finder::Finder;
use crate::panels::{Inspector, Scope, Sidebar};
use crate::participant::ParticipantView;
use crate::preferences::Preferences;
use crate::previews;
use crate::service::DaemonPane;
use crate::settings_window::{Pane, SettingsWindow};
use crate::theme::{self, literal};
use crate::thread::Thread;
use crate::timeline::Timeline;
use crate::widgets;
use airc_api::connection::Target;

mod actions;
mod alerts;
mod compose;
mod connection;
mod connections;
mod drop;
mod events;
mod feeds;
mod ignoring;
mod introductions;
mod lifecycle;
mod media;
mod members;
mod menu;
mod messages;
mod mutes;
mod navigation;
mod notify;
mod paging;
mod sources;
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
    mutes: mutes::DesktopMutes,
    /// The countdowns whose end this client notifies its user of.
    countdowns: crate::countdown::Watch,
    /// Tombstones learned for the selected daemon.
    deleted_channels: BTreeSet<String>,
    worker: Option<Worker>,
    now: Instant,
    workspace_poll: Poll,
    group_poll: Poll,
    reference_poll: Poll,
    source_poll: Poll,
    page_poll: Poll,
    retained_conversation: Poll,
    retained_thread: Poll,
    detail_poll: Poll,
    lookup_serial: u64,
    activity_poll: Poll,
    later_poll: Poll,
    ignores_poll: Poll,
    thread_poll: Poll,
    participant_poll: Poll,
    /// The file chooser that is open, and what its choice is for.
    picking: Option<(Picked, crate::picker::Pending)>,
    /// The update check and the launch install of the bundled command.
    updates: crate::update_check::Updates,
}

/// What an open file chooser picks.
enum Picked {
    /// A file to attach to this draft.
    Attachment(Destination),
    /// A destination for an original attachment.
    SaveAttachment {
        channel: String,
        message: String,
        attachment: airc_api::api::AttachmentRef,
    },
    /// A lifecycle file belonging to one channel window.
    Lifecycle {
        target: crate::channel_window::lifecycle::Target,
        pick: crate::channel_window::lifecycle::Pick,
    },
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
    introductions: introductions::Panel,
    workspace: Option<Workspace>,
    online: bool,
    connection_error: Option<String>,
    stream: Option<Stream>,
    anchor: Anchor,
    include_ignored: bool,
    ignores: Option<Result<airc_api::api::Ignores, crate::settings_window::IgnoreListError>>,
    ignore_owners: Option<Result<Vec<airc_api::api::OwnerHistory>, String>>,
    group: Option<Group>,
    names: HashMap<String, String>,
    references: Option<std::sync::Arc<crate::daemon::References>>,
    reference_names: HashMap<String, String>,
    /// Every display name read from a group channel since the client
    /// started, by identity. A direct channel publishes no names of its
    /// own: its members are shown by the names read elsewhere.
    known: HashMap<String, String>,
    /// Members of direct channels whose names were asked for, and the
    /// direct channels held when they were asked. A new direct channel
    /// asks again for the members still unnamed.
    names_asked: (std::collections::HashSet<String>, Vec<String>),
    /// Group channels whose cards were asked for. A group whose cards could
    /// not be read is asked again with the next channel list.
    groups_asked: std::collections::HashSet<String>,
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
    /// An explicit Mark as Read can follow an automatic acknowledgement in flight.
    pending_acks: usize,
    ack_retry: Option<Instant>,
    /// The stream in which a message was marked unread. Its read cursor
    /// stays where that put it until another stream is opened.
    held_unread: Option<Stream>,
    /// Which notices of the toolbar's list were dismissed.
    notices: crate::notices::Notices,
    note: Option<(String, bool)>,
    /// The participant pane of another participant, while it is open.
    participant: Option<ParticipantView>,
    /// The settings window, while it is open.
    settings: Option<SettingsWindow>,
    /// The channel window of the open conversation, while it is open.
    channel_window: Option<crate::channel_window::ChannelWindow>,
    /// Avatar textures by token, and the tokens asked for.
    faces: HashMap<String, egui::TextureHandle>,
    face_requests: HashMap<crate::daemon::AvatarRequest, Option<Instant>>,
    /// The profile's own avatar, by its hexadecimal bytes.
    own_face: Option<(String, egui::TextureHandle)>,
    /// Conversations that raise no notification.
    muted: crate::settings::Muted,
    /// Whether the daemon answered a channel policy read, and so knows
    /// edits and retractions (ADR 0035).
    revisions: bool,
}

#[derive(Default)]
pub(crate) struct Draft {
    pub(crate) text: String,
    pub(crate) error: Option<String>,
    pub(crate) saved_at: Option<Instant>,
    pub(crate) image: Option<attachment::Staged>,
    pub(crate) loading_image: bool,
    pub(crate) focus: bool,
    retry: Retry,
    countdown_send: Option<Box<compose::CountdownSend>>,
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
        crate::forge::preview::github::install(ctx, paths.clone(), settings.github.clone());
        ctx.options_mut(|options| options.zoom_with_keyboard = false);
        theme::install(ctx);
        let mut app = App::default();
        crate::forge::Links::default().store(ctx);
        app.muted = settings.muted.clone();
        let preferences = settings.preferences.clone();
        preferences.clone().store(ctx);
        let mut alerts = crate::notify::Alerts::new(crate::notify::platform(ctx));
        alerts.authorize();
        // A state directory without an identity is set up first.
        if !cfg!(test) && remote.is_none() && !paths.keys().is_file() {
            let daemon = DaemonPane::new(ctx, &paths, &paths.dir, None);
            app.settings = Some(SettingsWindow::new(Pane::Daemon, None, daemon));
        }
        let target = remote.as_ref().map_or_else(
            || Target::local(paths.clone()),
            |tunnel| tunnel.target.clone(),
        );
        let worker = Worker::start(ctx.clone(), target)
            .map_err(|error| app.connection_error = Some(error.to_string()))
            .ok();
        let updates = crate::update_check::Updates::start(
            ctx,
            &paths,
            preferences.update_check,
            settings.update_checked_ms,
            remote.is_none(),
        );
        let profile = remote.as_ref().map(|tunnel| &tunnel.profile);
        let mut countdowns = crate::countdown::Watch::kept(settings.countdowns_for(profile));
        let deleted_channels = settings.deletions_for(profile).cloned().unwrap_or_default();
        countdowns.forget_channels(|channel| {
            crate::settings::includes_deleted_channel(&deleted_channels, channel)
        });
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
            mutes: mutes::DesktopMutes::from_settings(settings),
            countdowns,
            deleted_channels,
            worker,
            now: Instant::now(),
            workspace_poll: Poll::default(),
            group_poll: Poll::default(),
            reference_poll: Poll::default(),
            source_poll: Poll::default(),
            page_poll: Poll::default(),
            retained_conversation: Poll::default(),
            retained_thread: Poll::default(),
            detail_poll: Poll::default(),
            lookup_serial: 0,
            activity_poll: Poll::default(),
            later_poll: Poll::default(),
            ignores_poll: Poll::default(),
            thread_poll: Poll::default(),
            participant_poll: Poll::default(),
            picking: None,
            updates,
        }
    }

    /// Tells the workers whether the window can be seen. A hidden window's
    /// views are not read; they are read once when it shows again.
    pub fn set_visible(&mut self, visible: bool) {
        if visible == self.visible {
            return;
        }
        self.visible = visible;
        if !visible {
            crate::reference::local::clear(&self.ctx);
            crate::forge::preview::github::hide(&self.ctx);
        }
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
        self.end_countdowns();
        self.poll_updates();
    }

    /// Draws the workspace and applies completed daemon requests.
    pub fn show(&mut self, ui: &mut Ui) {
        let ctx = &ui.ctx().clone();
        crate::accent::follow(ctx);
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
        crate::forge::preview::poll(ctx);
        self.update_question(ctx);
        theme::pointer(ctx);
        if let Some(worker) = &self.worker {
            self.app.previews.dispatch(&worker.previews);
        }
        self.poll();
    }
}

impl Chat {
    /// Applies finished update checks, saves when one answered, and starts
    /// the next when it is due.
    fn poll_updates(&mut self) {
        if let Some(checked) = self.updates.poll(&self.ctx)
            && let Err(error) = crate::settings::Settings::update(&self.paths, |settings| {
                settings.update_checked_ms = Some(checked);
            })
        {
            eprintln!("airc-gui: {error}");
        }
        self.updates
            .check_if_due(&self.ctx, self.preferences.update_check);
    }

    /// Asks once whether to check for new releases.
    fn update_question(&mut self, ctx: &Context) {
        if !self.updates.asking {
            return;
        }
        let mut answer = None;
        widgets::sheet(ctx, "update-check-question", 440.0, |ui| {
            widgets::heading(ui, "New releases");
            ui.label(egui::RichText::new(crate::update_check::QUESTION).color(theme::TEXT));
            ui.add_space(6.0);
            if widgets::sheet_buttons(ui, "Don't check", |ui| {
                if ui.add(theme::primary("Check daily")).clicked() {
                    answer = Some(true);
                }
            }) {
                answer = Some(false);
            }
        });
        if let Some(answer) = answer {
            self.set_update_check(answer);
        }
    }

    /// Records whether to check for new releases, and checks when that is
    /// now due.
    pub(super) fn set_update_check(&mut self, on: bool) {
        self.updates.asking = false;
        let preferences = Preferences {
            update_check: Some(on),
            ..self.preferences.clone()
        };
        self.set_preferences(preferences);
    }
}

fn error_text(error: &airc_api::client::Error) -> String {
    literal(&error.to_string(), true)
}

#[cfg(test)]
mod tests;
