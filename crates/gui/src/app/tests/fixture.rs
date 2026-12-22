//! Isolated daemons and an egui screen for display-free scenarios.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use airc_api::{
    api::{self, Invite, Request, Written},
    client,
};
use airc_daemon::{Options, state::Keys};
use airc_net::Relays;
use airc_state::Paths;
use egui::{
    Context, Event, FullOutput, Id, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape,
    pos2, vec2,
};
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::runtime::Runtime;
use tokio::sync::oneshot;

use crate::dialog::{Content, Dialog};

use super::super::Chat;

/// Several loopback daemons per scenario can exceed the test process's
/// file descriptor limit when many scenarios start together.
static DAEMONS: Mutex<()> = Mutex::new(());

pub(super) struct Fixture {
    // Shut down the runtime before removing its state directories.
    runtime: Runtime,
    pub(super) root: tempfile::TempDir,
    // Hold the slot until the runtime has stopped and its files are gone.
    _daemons: MutexGuard<'static, ()>,
}

impl Fixture {
    pub(super) fn new(workers: usize) -> Self {
        let daemons = DAEMONS.lock().unwrap_or_else(PoisonError::into_inner);
        let mut temporary = tempfile::Builder::new();
        temporary.prefix("airc-gui-");
        #[cfg(unix)]
        let root = temporary.tempdir_in("/tmp").unwrap();
        #[cfg(not(unix))]
        let root = temporary.tempdir().unwrap();
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(workers)
            .enable_all()
            .build()
            .unwrap();
        Self {
            runtime,
            root,
            _daemons: daemons,
        }
    }

    pub(super) fn state(&self, name: &str) -> Paths {
        let paths = Paths::at(self.root.path().join(name));
        Keys::create(&paths, None).unwrap();
        paths
    }

    pub(super) fn start<'a>(&'a self, paths: &'a Paths) -> FixtureApi<'a> {
        self.start_with(paths, false)
    }

    /// Starts a daemon that sends its name advertisement frame when
    /// `advertise_name`.
    pub(super) fn start_with<'a>(
        &'a self,
        paths: &'a Paths,
        advertise_name: bool,
    ) -> FixtureApi<'a> {
        self.start_on(paths, advertise_name, Relays::Disabled)
    }

    /// Starts a daemon configured with `relays`, which it need not reach:
    /// the daemons of a fixture also connect over loopback.
    pub(super) fn start_on<'a>(
        &'a self,
        paths: &'a Paths,
        advertise_name: bool,
        relays: Relays,
    ) -> FixtureApi<'a> {
        let options = Options {
            paths: paths.clone(),
            local_registry: Some(self.root.path().join(airc_api::discovery::DIRECTORY)),
            relays,
            direct: true,
            require_hybrid: false,
            require_peer_auth: false,
            share_known_peers: false,
            discover_lan: false,
            dns_discovery: None,
            passphrase: None,
            loopback: true,
            advertise_name,
            peer_retry_max_secs: 60,
            restored: false,
            program_check: None,
        };
        let (ready, wait) = oneshot::channel();
        let daemon = self.runtime.spawn(airc_daemon::run(options, move || {
            let _ = ready.send(());
        }));
        self.runtime.block_on(async {
            let startup = async {
                match wait.await {
                    Ok(()) => Ok(()),
                    Err(_) => Err(daemon.await),
                }
            };
            match tokio::time::timeout(Duration::from_secs(10), startup).await {
                Ok(Ok(())) => (),
                Ok(Err(result)) => panic!(
                    "daemon at {} exited before readiness: {result:?}",
                    paths.dir.display()
                ),
                Err(_) => panic!(
                    "waiting for daemon at {} to start timed out",
                    paths.dir.display()
                ),
            }
        });
        FixtureApi {
            runtime: &self.runtime,
            paths,
        }
    }
}

/// Local API calls from a headless test with a deadline on every platform.
pub(super) struct FixtureApi<'a> {
    runtime: &'a Runtime,
    paths: &'a Paths,
}

impl FixtureApi<'_> {
    pub(super) fn call(&self, request: &Request) -> Result<Value, client::Error> {
        self.call_before(request, Instant::now() + Duration::from_secs(5))
    }

    pub(super) fn call_before(
        &self,
        request: &Request,
        deadline: Instant,
    ) -> Result<Value, client::Error> {
        self.runtime
            .block_on(async {
                tokio::time::timeout_at(deadline.into(), client::call(self.paths, request)).await
            })
            .unwrap_or_else(|_| panic!("timed out waiting for local request {request:?}"))
    }

    pub(super) fn call_as<T: DeserializeOwned>(
        &self,
        request: &Request,
    ) -> Result<T, client::Error> {
        serde_json::from_value(self.call(request)?).map_err(|_| client::Error::Protocol)
    }

    /// Creates a channel named `name` and returns its token.
    pub(super) fn create(&self, name: &str) -> String {
        self.call_as::<api::Channel>(&Request::ChannelCreate(api::op::ChannelCreate {
            name: name.into(),
            observers: Vec::new(),
            max_hops: None,
            sub_ttl_ms: None,
            max_subs: None,
            idem: None,
        }))
        .unwrap()
        .channel
    }

    /// Invites `guest` to `channel` as a writer with full history and joins
    /// it.
    pub(super) fn share(&self, guest: &FixtureApi<'_>, channel: &str) {
        let invite: Invite = self
            .call_as(&Request::ChannelInvite(api::op::ChannelInvite {
                channel: channel.to_owned(),
                role: api::Role::Writer,
                history: api::History::Full,
                ttl_ms: 60_000,
                uses: 1,
                name: true,
            }))
            .unwrap();
        guest
            .call(&Request::ChannelJoin(api::op::ChannelJoin {
                channel: super::loopback_ticket(&invite),
            }))
            .unwrap();
    }

    /// Writes `text` in `channel`, mentioning `mentions`, once a join has
    /// synced the channel. Returns the message ID.
    pub(super) fn send(&self, channel: &str, text: &str, mentions: &[&str]) -> String {
        let deadline = Instant::now() + SYNC;
        loop {
            match self.call_as::<Written>(&Request::MessageSend(api::op::MessageSend {
                channel: channel.to_owned(),
                sub: None,
                text: text.to_owned(),
                mentions: mentions.iter().map(|key| (*key).to_owned()).collect(),
                reply_to: None,
                idem: None,
            })) {
                Ok(written) => return written.id,
                Err(error) => assert!(Instant::now() < deadline, "{error}"),
            }
            std::thread::sleep(RETRY);
        }
    }

    /// Waits until `request` answers with a value `check` accepts.
    pub(super) fn until(&self, request: &Request, what: &str, check: impl Fn(&Value) -> bool) {
        let deadline = Instant::now() + SYNC;
        while !self.call(request).is_ok_and(|value| check(&value)) {
            assert!(Instant::now() < deadline, "{what}");
            std::thread::sleep(RETRY);
        }
    }

    /// The Activity event of the unread mention of `message`, once listed.
    pub(super) fn mention_event(&self, message: &str) -> String {
        let deadline = Instant::now() + SYNC;
        loop {
            let page: api::ActivityPage = self
                .call_as(&Request::ActivityList(api::op::ActivityList {
                    include_mutes: false,
                    kind: Some(api::ActivityKind::Mention),
                    unread_only: true,
                    query: None,
                    before: None,
                    limit: Some(20),
                }))
                .unwrap();
            if let Some(item) = page
                .items
                .iter()
                .find(|item| item.target.message == message)
            {
                return item.cursor.event.clone();
            }
            assert!(Instant::now() < deadline, "the mention did not sync");
            std::thread::sleep(RETRY);
        }
    }
}

/// How long a helper of [`FixtureApi`] waits for daemons to sync.
const SYNC: Duration = Duration::from_secs(15);
/// Pause between the attempts of a helper of [`FixtureApi`].
const RETRY: Duration = Duration::from_millis(30);

pub(super) struct Screen {
    pub(super) ctx: Context,
    pub(super) chat: Chat,
    frame: u64,
    pub(super) size: egui::Vec2,
    pub(super) labels: Vec<(String, Pos2)>,
    pub(super) highlighted: Vec<(String, String)>,
    pub(super) copied_text: Option<String>,
}

impl Screen {
    pub(super) fn new(paths: &Paths) -> Self {
        let ctx = Context::default();
        let chat = Chat::connect(&ctx, paths.clone());
        Self {
            ctx,
            chat,
            frame: 0,
            size: vec2(1180.0, 780.0),
            labels: Vec::new(),
            highlighted: Vec::new(),
            copied_text: None,
        }
    }

    pub(super) fn paint(&mut self, events: Vec<Event>) {
        self.paint_input(RawInput {
            events,
            ..Default::default()
        });
    }

    /// Paints one frame of `input`, with this screen's size and clock.
    pub(super) fn paint_input(&mut self, input: RawInput) {
        self.frame += 1;
        let mut out = self.ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
                time: Some(self.frame as f64 / 60.0),
                ..input
            },
            |ui| self.chat.show(ui),
        );
        out.textures_delta.clear();
        if let Some(text) = out
            .platform_output
            .commands
            .iter()
            .rev()
            .find_map(|command| match command {
                egui::OutputCommand::CopyText(text) => Some(text.clone()),
                _ => None,
            })
        {
            self.copied_text = Some(text);
        }
        self.highlighted.clear();
        self.labels = labels(out, &mut self.highlighted);
    }

    pub(super) fn wait_for<T>(
        &mut self,
        expected: &str,
        mut find: impl FnMut(&mut Self) -> Option<T>,
    ) -> T {
        let timeout = Instant::now() + Duration::from_secs(20);
        loop {
            self.paint(Vec::new());
            if let Some(found) = find(self) {
                return found;
            }
            assert!(
                Instant::now() < timeout,
                "expected {expected:?}; seen {:?}",
                self.labels
            );
            std::thread::sleep(Duration::from_millis(30));
        }
    }

    pub(super) fn wait_for_label(
        &mut self,
        text: &str,
        matches: impl Fn(&str, Pos2) -> bool,
    ) -> Pos2 {
        self.wait_for(text, |screen| {
            screen
                .labels
                .iter()
                .rev()
                .find(|(label, position)| matches(label, *position))
                .map(|(_, position)| *position)
        })
    }

    pub(super) fn until(&mut self, text: &str) {
        self.wait_for_label(text, |label, _| label.contains(text));
    }

    pub(super) fn click(&mut self, text: &str) {
        let position = self.wait_for_label(text, |label, _| label == text);
        self.click_at(position);
    }

    /// Clicks the lowest of the labels that read `text`, such as a button in
    /// the bar under a pane whose navigation names it too.
    pub(super) fn click_bottom(&mut self, text: &str) {
        let position = self.wait_for(text, |screen| {
            screen
                .labels
                .iter()
                .filter(|(label, _)| label == text)
                .map(|(_, position)| *position)
                .max_by(|a, b| a.y.total_cmp(&b.y))
        });
        self.click_at(position);
    }

    /// Opens the channel window of the open conversation from its menu.
    pub(super) fn open_channel_window(&mut self) {
        self.click_control(Id::unique("conversation-options"));
        self.click("Channel settings…");
    }

    /// Closes the channel window.
    pub(super) fn close_channel_window(&mut self) {
        self.click_control(Id::unique(crate::channel_window::CLOSE));
    }

    /// Clicks the topmost of the labels that read `text`.
    pub(super) fn click_top(&mut self, text: &str) {
        let position = self.wait_for(text, |screen| {
            screen
                .labels
                .iter()
                .filter(|(label, _)| label == text)
                .map(|(_, position)| *position)
                .min_by(|a, b| a.y.total_cmp(&b.y))
        });
        self.click_at(position);
    }

    pub(super) fn click_at(&mut self, pos: Pos2) {
        self.click_at_checked(pos, |_| {});
    }

    fn click_at_checked(&mut self, pos: Pos2, check_press: impl FnOnce(&Context)) {
        self.paint(vec![Event::PointerMoved(pos), primary_button(pos, true)]);
        check_press(&self.ctx);
        self.paint(vec![primary_button(pos, false)]);
        self.paint(Vec::new());
    }

    pub(super) fn click_control(&mut self, id: Id) {
        self.click_widget(&format!("control {id:?}"), |_| Some(id));
    }

    pub(super) fn click_reaction(&mut self, message: &str, emoji: &str) {
        let probe = crate::message::reaction_probe(message, emoji);
        self.click_widget(&format!("reaction {emoji} on {message}"), |ctx| {
            ctx.data(|data| data.get_temp::<Id>(probe))
        });
    }

    pub(super) fn click_widget(&mut self, name: &str, find: impl Fn(&Context) -> Option<Id>) {
        // A panel that has just grown can move or cover a control.
        let mut last = None;
        let (id, position) = self.wait_for(name, |screen| {
            let response = find(&screen.ctx).and_then(|id| screen.ctx.read_response(id));
            let current = response
                .filter(|response| response.enabled() && response.interact_rect.is_positive())
                .map(|response| (response.id, response.interact_rect));
            let previous = std::mem::replace(&mut last, current);
            let (id, rect) = current?;
            if current != previous {
                return None;
            }
            let position = rect.center();
            screen.paint(vec![Event::PointerMoved(position)]);
            // egui hit-tests the preceding frame's widgets.
            screen.paint(Vec::new());
            (find(&screen.ctx) == Some(id) && can_press_widget(&screen.ctx, id, rect))
                .then_some((id, position))
        });
        self.click_at_checked(position, |ctx| {
            // A widget that appeared on the last hover frame can steal the press.
            assert!(
                widget_owns_press(ctx, id),
                "pointer press did not reach {name}"
            );
        });
    }

    pub(super) fn input(&mut self, text: &str) {
        self.paint(vec![Event::Text(text.to_owned())]);
    }

    pub(super) fn key(&mut self, key: Key, modifiers: Modifiers) {
        self.paint(vec![Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }]);
    }

    pub(super) fn create_subchannel(&mut self, name: &str, heading: &str) -> String {
        self.open_channel_window();
        self.click_top("Sub-channels");
        self.click("e.g. build");
        self.input(name);
        self.click("Create sub-channel");
        self.until(heading);
        self.chat
            .app
            .stream
            .as_ref()
            .and_then(|s| s.sub.clone())
            .unwrap()
    }

    pub(super) fn invite(&mut self, observer: bool) -> Invite {
        // The control takes a press with the pointer elsewhere, as an
        // accessibility client gives it.
        self.paint(vec![Event::PointerGone]);
        self.paint(Vec::new());
        assert!(
            self.ctx
                .read_response(Id::unique("conversation-options"))
                .is_some_and(|response| response.sense.senses_click())
        );
        self.click_control(Id::unique("conversation-options"));
        self.click("Invite participants…");
        if observer {
            self.click("Reader");
            self.copied_text = None;
            self.click("Generate and copy");
        } else {
            self.click("Generate invitation");
        }
        self.until("Invitation ready");
        let Some(Dialog {
            content: Content::Invitation(invite),
            ..
        }) = &self.chat.app.modal
        else {
            panic!("the invite dialog should contain the generated token");
        };
        let result = invite.clone();
        if observer {
            assert_eq!(self.copied_text.as_deref(), Some(result.invite.as_str()));
        }
        self.click("Done");
        self.close_channel_window();
        result
    }
}

fn can_press_widget(ctx: &Context, id: Id, rect: Rect) -> bool {
    ctx.read_response(id).is_some_and(|response| {
        response.enabled()
            && response.sense.senses_click()
            && response.interact_rect == rect
            && response.hovered()
    })
}

fn widget_owns_press(ctx: &Context, id: Id) -> bool {
    ctx.read_response(id).is_some_and(|response| {
        // A drag candidate can also report the button as down.
        response.enabled()
            && response.sense.senses_click()
            && !response.sense.senses_drag()
            && response.is_pointer_button_down_on()
    })
}

fn primary_button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

fn labels(output: FullOutput, highlighted: &mut Vec<(String, String)>) -> Vec<(String, Pos2)> {
    fn gather(
        shape: &Shape,
        clip: Rect,
        labels: &mut Vec<(String, Pos2)>,
        highlighted: &mut Vec<(String, String)>,
    ) {
        match shape {
            Shape::Text(shape) => {
                let at = shape.pos + shape.galley.rect.center().to_vec2();
                if clip.contains(at) {
                    let job = &shape.galley.job;
                    for section in &job.sections {
                        if section.format.background == crate::theme::selected_fill() {
                            let range = &section.byte_range;
                            highlighted.push((
                                job.text.clone(),
                                job.text[range.start.0..range.end.0].to_owned(),
                            ));
                        }
                    }
                    labels.push((job.text.clone(), pos2(at.x, at.y)));
                }
            }
            Shape::Vec(children) => {
                for shape in children {
                    gather(shape, clip, labels, highlighted);
                }
            }
            _ => {}
        }
    }
    let mut labels = Vec::new();
    for shape in output.shapes {
        gather(&shape.shape, shape.clip_rect, &mut labels, highlighted);
    }
    labels
}

#[test]
fn a_covering_widget_blocks_presses_until_it_is_gone() {
    use egui::Sense;

    let ctx = Context::default();
    let target = Id::unique("target");
    let cover = Id::unique("cover");
    let rect = Rect::from_min_size(pos2(20.0, 20.0), vec2(60.0, 40.0));
    let pos = rect.center();
    let paint = |covered, events| {
        let mut output = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(150.0, 100.0))),
                events,
                ..Default::default()
            },
            |ui| {
                ui.interact(rect, target, Sense::click());
                if covered {
                    ui.interact(rect, cover, Sense::click());
                }
            },
        );
        output.textures_delta.clear();
    };

    paint(true, vec![Event::PointerMoved(pos)]);
    paint(true, Vec::new());
    assert_eq!(ctx.read_response(target).unwrap().interact_rect, rect);
    assert!(can_press_widget(&ctx, cover, rect));
    assert!(!can_press_widget(&ctx, target, rect));

    paint(false, Vec::new());
    paint(false, Vec::new());
    assert!(can_press_widget(&ctx, target, rect));

    paint(true, Vec::new());
    assert!(can_press_widget(&ctx, target, rect));
    paint(true, vec![primary_button(pos, true)]);
    assert!(widget_owns_press(&ctx, cover));
    assert!(!widget_owns_press(&ctx, target));
}
