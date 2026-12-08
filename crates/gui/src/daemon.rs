use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use airc_daemon::{
    api::{self, Request},
    client::{Client, Error},
    state::Paths,
};

use crate::{activity::Filter, attachment, people, person, previews};

pub(crate) mod lists;

pub(crate) const PAGE_SIZE: usize = 80;

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) struct Stream {
    pub channel: String,
    pub sub: Option<String>,
}

impl Stream {
    pub fn main(channel: String) -> Self {
        Self { channel, sub: None }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PageKey {
    pub stream: Stream,
    pub anchor: Anchor,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Anchor {
    #[default]
    Latest,
    Before(u64),
    After(u64),
    Around(String),
    Detached(String),
}

#[derive(Clone, Debug)]
pub(crate) struct Target {
    pub channel: String,
    pub message: String,
    pub fetch: bool,
    pub activity: Option<String>,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Page {
    pub history: api::HistoryPage,
    pub newer: bool,
    pub activity: Vec<api::MessageActivity>,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Detail {
    Members,
    Tasks,
    Leases,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Workspace {
    pub identity: api::Status,
    pub channels: Vec<api::Channel>,
    pub profile: api::ProfileState,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Group {
    pub members: Vec<api::Member>,
    pub cards: Vec<api::Card>,
    pub statuses: Vec<api::MemberStatus>,
    pub subchannels: Vec<api::Subchannel>,
    pub subscriptions: api::Subscriptions,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Details {
    Tasks(Vec<api::Task>),
    Leases {
        contracts: Vec<api::Contract>,
        quorums: Vec<api::Quorum>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ThreadKey {
    pub stream: Stream,
    pub message: String,
    pub before: Option<u64>,
    pub after: Option<u64>,
}

/// What a worker re-reads on its own while the window shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Watch {
    Workspace,
    Group(String),
    Page(PageKey),
    Thread(ThreadKey),
    Detail(String, Detail),
    Activity(Filter),
    /// The unread Activity that notifications are raised from. Read while
    /// the window is hidden too.
    Alerts,
    /// The messages saved for later.
    Later,
    /// The profile of a participant.
    Person(String),
}

/// One watched view: a worker holds at most one watch per slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Slot {
    Workspace,
    Group,
    Page,
    Thread,
    Detail,
    Activity,
    Alerts,
    Later,
    Person,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct AvatarRequest {
    pub channel: String,
    pub identity: String,
    pub token: String,
}

pub(crate) enum Query {
    /// The window detached from this daemon.
    Stop,
    /// Starts, replaces, or (with `None`) ends the watch in a slot. A new
    /// watch is read at once and its first answer always delivered.
    Watch(Slot, Option<(Watch, Duration)>),
    /// Reads the watch in a slot now and delivers its answer even if it
    /// did not change.
    Refresh(Slot),
    /// The daemon's state changed: reads every watch now.
    Changed,
    /// The window can be seen again, or no longer: a hidden window's
    /// watches are not read.
    Visible(bool),
    Write(Request),
    LoadAttachment(attachment::Destination, PathBuf),
    Upload(attachment::Upload),
    Ack(Stream, u64),
    Search(u64, String),
    Jump(u64, Target),
    JumpDate(u64, Stream, Option<u64>),
    Patch(u64, String, String, api::AttachmentRef),
    ActivityRead(String),
    /// Reads the message a forward names from local history.
    Original(crate::forward::Key),
    /// Fetches the avatar with this token from an identity's card.
    Avatar(AvatarRequest),
    /// Reads the cards of the other members of these direct channels, by
    /// channel and member, so the sidebar can name them before they are
    /// opened.
    DirectNames(Vec<(String, String)>),
    /// Reads and shrinks a picture chosen for the profile.
    PrepareAvatar(PathBuf),
}

pub(crate) enum WriteResult {
    Channel(api::Channel),
    Invite(api::Invite),
    Written(api::Written),
    Profile(api::ProfileState),
    Updated,
}

pub(crate) enum Event {
    Workspace(Box<Result<Workspace, Error>>),
    Group(String, Result<Group, Error>),
    Page(PageKey, Result<Page, Error>),
    Thread(ThreadKey, Result<Box<api::ThreadPage>, Error>),
    Detail(String, Detail, Result<Details, Error>),
    Write(Result<WriteResult, Error>),
    AttachmentLoaded(attachment::Destination, Result<attachment::Staged, String>),
    Ack(Stream, u64, Result<(), Error>),
    Search(u64, Result<api::SearchResults, Error>),
    Jump(u64, Target, Result<api::MessageContext, Error>),
    Date(u64, Stream, Result<Option<String>, Error>),
    Patch(u64, Result<std::sync::Arc<crate::patch::Diff>, String>),
    Activity(Filter, Result<api::ActivityPage, Error>),
    /// The answer of [`Watch::Alerts`].
    Alerts(Result<api::ActivityPage, Error>),
    Later(Result<api::LaterList, Error>),
    Person(String, Result<Box<person::Profile>, Error>),
    ActivityRead(String, Result<api::ActivityRead, Error>),
    Original(crate::forward::Key, Result<api::Message, Error>),
    /// The cards found for the members a [`Query::DirectNames`] named.
    DirectNames(Vec<String>, Result<Vec<api::Card>, Error>),
    Preview(
        previews::Key,
        Result<previews::Preview, previews::ErrorKind>,
    ),
    /// An avatar's texture, or `None` when it cannot be shown.
    Avatar(AvatarRequest, Option<egui::TextureHandle>),
    AvatarPrepared(Result<Vec<u8>, String>),
}

/// The local endpoint used by every worker for one workspace.
#[derive(Clone)]
pub(crate) struct Endpoint {
    paths: Paths,
    identity: Option<String>,
}

impl Endpoint {
    pub fn local(paths: Paths) -> Self {
        Self {
            paths,
            identity: None,
        }
    }

    #[cfg(unix)]
    pub fn pinned(paths: Paths, identity: String) -> Self {
        Self {
            paths,
            identity: Some(identity),
        }
    }

    pub fn connect(&self, limit: Duration) -> Result<Client, Error> {
        let mut client = timeout(Client::connect(&self.paths)?, limit)?;
        if let Some(expected) = &self.identity {
            let status: api::Status = client.call_as(&Request::Status)?;
            if status.identity != *expected || status.sub.is_some() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "The SSH daemon's primary identity differs from the saved identity.",
                )
                .into());
            }
            if status.api_version != api::API_VERSION {
                return Err(Error::Protocol);
            }
            client = client.acting(Some(expected.clone()));
        }
        Ok(client)
    }
}

pub(crate) struct Worker {
    pub commands: Sender<Query>,
    pub events: Receiver<Event>,
    pub lookups: Sender<Query>,
    pub previews: Sender<previews::Key>,
    stopped: Arc<AtomicBool>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Relaxed);
        for sender in [&self.commands, &self.lookups] {
            let _ = sender.send(Query::Stop);
        }
    }
}

impl Worker {
    pub fn start(ctx: egui::Context, endpoint: Endpoint) -> std::io::Result<Self> {
        let (commands, queued) = mpsc::channel();
        let (results, events) = mpsc::channel();
        let (lookups, lookup_queue) = mpsc::channel();
        let (previews, image_requests) = mpsc::channel();
        let worker = Self {
            commands,
            events,
            lookups,
            previews,
            stopped: Arc::new(AtomicBool::new(false)),
        };
        for (name, jobs) in [
            ("airc-gui daemon", queued),
            ("airc-gui lookup", lookup_queue),
        ] {
            let (ctx, endpoint, results) = (ctx.clone(), endpoint.clone(), results.clone());
            std::thread::Builder::new()
                .name(name.into())
                .spawn(move || serve(&ctx, Connection::new(endpoint), &jobs, &results))?;
        }
        {
            let endpoint = endpoint.clone();
            let workers = [worker.commands.clone(), worker.lookups.clone()];
            let stopped = worker.stopped.clone();
            std::thread::Builder::new()
                .name("airc-gui changes".into())
                .spawn(move || watch_changes(endpoint, &workers, &stopped))?;
        }
        std::thread::Builder::new()
            .name("airc-gui image previews".into())
            .spawn(move || {
                let mut connection = Connection::new(endpoint);
                while let Ok(key) = image_requests.recv() {
                    let result = previews::load(&ctx, connection.client(), &key);
                    if matches!(result, Err(previews::ErrorKind::Temporary)) {
                        connection.client = None;
                    }
                    if results.send(Event::Preview(key, result)).is_err() {
                        break;
                    }
                    ctx.request_repaint();
                }
            })?;
        Ok(worker)
    }
}

/// A connection to the daemon that one thread keeps between requests. It
/// is opened when first needed and again after it fails.
struct Connection {
    endpoint: Endpoint,
    client: Option<Client>,
}

impl Connection {
    fn new(endpoint: Endpoint) -> Self {
        Self {
            endpoint,
            client: None,
        }
    }

    /// The open connection, or a new one.
    fn client(&mut self) -> Result<&mut Client, Error> {
        if self.client.is_none() {
            self.client = Some(self.endpoint.connect(Duration::from_secs(6))?);
        }
        Ok(self.client.as_mut().expect("connected above"))
    }

    fn call<T>(&mut self, call: impl FnOnce(&mut Client) -> Result<T, Error>) -> Result<T, Error> {
        let result = self.client().and_then(call);
        // After a transport failure the stream may hold half an answer.
        if matches!(
            result,
            Err(Error::Io(_) | Error::Protocol | Error::NotRunning(_))
        ) {
            self.client = None;
        }
        result
    }
}

/// Longest wait of one `changes` request.
const CHANGES_WAIT: Duration = Duration::from_secs(25);

/// Waits on the daemon's change counter and tells the workers to read
/// their watches when it moves, and when the daemon goes away or comes
/// back. Ends when the workers are gone.
fn watch_changes(endpoint: Endpoint, workers: &[Sender<Query>], stopped: &AtomicBool) {
    let mut client: Option<Client> = None;
    let mut generation = 0;
    let mut reachable = true;
    while !stopped.load(Ordering::Relaxed) {
        let answer = client
            .take()
            .map_or_else(|| endpoint.connect(CHANGES_WAIT * 2), Ok)
            .and_then(|mut connected| {
                let changes: api::Changes = connected.call_as(&Request::Changes {
                    after: generation,
                    wait_ms: CHANGES_WAIT.as_millis() as u64,
                })?;
                client = Some(connected);
                Ok(changes.generation)
            });
        let changed = match answer {
            Ok(next) => {
                let changed = next != generation || !reachable;
                generation = next;
                reachable = true;
                changed
            }
            Err(_) => {
                let changed = reachable;
                reachable = false;
                changed
            }
        };
        if changed
            && workers
                .iter()
                .any(|worker| worker.send(Query::Changed).is_err())
        {
            return;
        }
        if !reachable {
            std::thread::sleep(Duration::from_secs(1));
        }
    }
}

/// The last answer of a watch, kept to tell whether the next one changed.
#[derive(Clone, PartialEq)]
enum Answer {
    Workspace(Box<Workspace>),
    Group(Group),
    Page(Page),
    Thread(Box<api::ThreadPage>),
    Detail(Details),
    Activity(api::ActivityPage),
    Alerts(api::ActivityPage),
    Later(api::LaterList),
    Person(Box<person::Profile>),
}

impl Watch {
    fn read(&self, connection: &mut Connection) -> Result<Answer, Error> {
        connection.call(|client| {
            Ok(match self {
                Self::Workspace => Answer::Workspace(Box::new(workspace(client)?)),
                Self::Group(channel) => Answer::Group(group(client, channel)?),
                Self::Page(key) => Answer::Page(page(client, key)?),
                Self::Thread(key) => {
                    Answer::Thread(Box::new(client.call_as(&Request::MessageThread {
                        channel: key.stream.channel.clone(),
                        message: key.message.clone(),
                        before: key.before,
                        after: key.after,
                        limit: Some(PAGE_SIZE - 1),
                    })?))
                }
                Self::Detail(channel, detail) => Answer::Detail(details(client, channel, *detail)?),
                Self::Activity(filter) => Answer::Activity(client.call_as(&filter.request())?),
                Self::Alerts => Answer::Alerts(client.call_as(&Request::ActivityList {
                    kind: None,
                    unread_only: true,
                    query: None,
                    before: None,
                    limit: Some(crate::notify::PAGE),
                })?),
                Self::Later => {
                    Answer::Later(client.call_as(&Request::MessageLater { limit: Some(100) })?)
                }
                Self::Person(identity) => Answer::Person(Box::new(person::read(client, identity)?)),
            })
        })
    }

    /// The event that reports `result` for this watch.
    fn event(&self, result: Result<Answer, Error>) -> Event {
        macro_rules! take {
            ($variant:ident) => {
                result.map(|answer| match answer {
                    Answer::$variant(value) => value,
                    _ => unreachable!("a watch answers with its own kind"),
                })
            };
        }
        match self {
            Self::Workspace => Event::Workspace(Box::new(take!(Workspace).map(|w| *w))),
            Self::Group(channel) => Event::Group(channel.clone(), take!(Group)),
            Self::Page(key) => Event::Page(key.clone(), take!(Page)),
            Self::Thread(key) => Event::Thread(key.clone(), take!(Thread)),
            Self::Detail(channel, detail) => Event::Detail(channel.clone(), *detail, take!(Detail)),
            Self::Activity(filter) => Event::Activity(filter.clone(), take!(Activity)),
            Self::Alerts => Event::Alerts(take!(Alerts)),
            Self::Later => Event::Later(take!(Later)),
            Self::Person(identity) => Event::Person(identity.clone(), take!(Person)),
        }
    }
}

struct Watched {
    watch: Watch,
    every: Duration,
    due: Instant,
    /// The last answer delivered; `None` delivers the next one whatever it
    /// holds.
    last: Option<Answer>,
    /// Whether this pass sent an answer.
    delivered: bool,
}

impl Watched {
    /// Whether the watch is read now: notifications are raised from a
    /// hidden window too, the views it shows are not.
    fn read_while(&self, visible: bool) -> bool {
        visible || self.watch == Watch::Alerts
    }
}

/// Makes every watch due now.
fn mark_due(watches: &mut BTreeMap<Slot, Watched>) {
    let now = Instant::now();
    for watched in watches.values_mut() {
        watched.due = now;
    }
}

/// Reads the watches that are due. Once one answer changed, reads the
/// others too, so that views that change together reach the window in one
/// frame. False when the window is gone.
fn read_due(
    watches: &mut BTreeMap<Slot, Watched>,
    connection: &mut Connection,
    results: &Sender<Event>,
    visible: bool,
) -> bool {
    let now = Instant::now();
    let due: Vec<Slot> = watches
        .iter()
        .filter(|(_, watched)| watched.due <= now && watched.read_while(visible))
        .map(|(slot, _)| *slot)
        .collect();
    let mut changed = false;
    for slot in &due {
        let Some(delivered) = read_one(watches.get_mut(slot).expect("listed"), connection, results)
        else {
            return false;
        };
        changed |= delivered;
    }
    if changed {
        for (slot, watched) in watches.iter_mut() {
            if !due.contains(slot)
                && watched.read_while(visible)
                && read_one(watched, connection, results).is_none()
            {
                return false;
            }
        }
    }
    true
}

/// Reads one watch and sends its answer if it changed. `None` when the
/// window is gone, else whether it sent an answer.
fn read_one(
    watched: &mut Watched,
    connection: &mut Connection,
    results: &Sender<Event>,
) -> Option<bool> {
    watched.due = Instant::now() + watched.every;
    let result = watched.watch.read(connection);
    if let (Ok(answer), Some(last)) = (&result, &watched.last)
        && answer == last
    {
        return Some(false);
    }
    watched.last = result.as_ref().ok().cloned();
    watched.delivered = true;
    results.send(watched.watch.event(result)).ok()?;
    Some(true)
}

/// Answers the queries of one thread and re-reads its watches when they
/// fall due. A watch whose answer did not change sends nothing and leaves
/// the window asleep.
fn serve(
    ctx: &egui::Context,
    mut connection: Connection,
    jobs: &Receiver<Query>,
    results: &Sender<Event>,
) {
    let mut watches: BTreeMap<Slot, Watched> = BTreeMap::new();
    let mut visible = true;
    loop {
        let next = watches
            .values()
            .filter(|watched| watched.read_while(visible))
            .map(|watched| watched.due)
            .min();
        let received = match next {
            Some(due) => jobs.recv_timeout(due.saturating_duration_since(Instant::now())),
            None => jobs.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match received {
            Ok(Query::Stop) | Err(RecvTimeoutError::Disconnected) => return,
            Ok(Query::Watch(slot, Some((watch, every)))) => {
                watches.insert(
                    slot,
                    Watched {
                        watch,
                        every,
                        due: Instant::now(),
                        last: None,
                        delivered: false,
                    },
                );
            }
            Ok(Query::Watch(slot, None)) => {
                watches.remove(&slot);
            }
            Ok(Query::Changed) => {
                mark_due(&mut watches);
            }
            Ok(Query::Visible(now_visible)) => {
                // What changed while the window was hidden is read once,
                // when it shows again.
                if now_visible && !visible {
                    mark_due(&mut watches);
                }
                visible = now_visible;
            }
            Ok(Query::Refresh(slot)) => {
                if let Some(watched) = watches.get_mut(&slot) {
                    watched.due = Instant::now();
                    watched.last = None;
                }
            }
            Ok(query) => {
                // A write or a read cursor changes what the watches show.
                let changes = matches!(
                    query,
                    Query::Write(_) | Query::Upload(_) | Query::Ack(..) | Query::ActivityRead(..)
                );
                let event = answer(ctx, &mut connection, query);
                // A cursor that moved needs no frame of its own: the
                // watches it changes wake the window below.
                let quiet = matches!(event, Event::Ack(_, _, Ok(())));
                if results.send(event).is_err() {
                    return;
                }
                if !quiet {
                    ctx.request_repaint();
                }
                if changes {
                    mark_due(&mut watches);
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
        if !read_due(&mut watches, &mut connection, results, visible) {
            return;
        }
        if watches.values().any(|watched| watched.delivered) {
            for watched in watches.values_mut() {
                watched.delivered = false;
            }
            ctx.request_repaint();
        }
    }
}

/// Answers a one-off query.
fn answer(ctx: &egui::Context, connection: &mut Connection, query: Query) -> Event {
    match query {
        Query::Stop | Query::Watch(..) | Query::Refresh(_) | Query::Changed | Query::Visible(_) => {
            unreachable!("watches are kept by the caller")
        }
        Query::Write(request) => Event::Write(connection.call(|c| write(c, &request))),
        Query::LoadAttachment(destination, path) => {
            Event::AttachmentLoaded(destination, attachment::read(&path))
        }
        Query::Upload(upload) => Event::Write(connection.call(|c| write(c, &upload.request()))),
        Query::Ack(stream, position) => {
            let result = connection.call(|c| {
                c.call(&Request::MessageAck {
                    channel: stream.channel.clone(),
                    sub: stream.sub.clone(),
                    position,
                })
                .map(drop)
            });
            Event::Ack(stream, position, result)
        }
        Query::Search(serial, query) => Event::Search(
            serial,
            connection.call(|c| {
                c.call_as(&Request::MessageSearch {
                    query,
                    limit: Some(60),
                })
            }),
        ),
        Query::Original(key) => {
            let result = connection.call(|c| {
                c.call_as(&Request::MessageFetch {
                    channel: key.0.clone(),
                    message: key.1.clone(),
                    wait_ms: Some(0),
                })
            });
            Event::Original(key, result)
        }
        Query::ActivityRead(event) => {
            let result = connection.call(|c| {
                c.call_as(&Request::ActivityRead {
                    event: Some(event.clone()),
                    through: None,
                })
            });
            Event::ActivityRead(event, result)
        }
        Query::Avatar(request) => {
            let face = connection
                .call(|client| {
                    client.call_as::<api::AvatarData>(&Request::AvatarGet {
                        channel: request.channel.clone(),
                        identity: request.identity.clone(),
                    })
                })
                .ok()
                .filter(|avatar| avatar.info.token == request.token)
                .and_then(|avatar| hex::decode(avatar.data).ok())
                .and_then(|bytes| people::texture(ctx, &bytes));
            Event::Avatar(request, face)
        }
        Query::PrepareAvatar(path) => Event::AvatarPrepared(people::prepare(&path)),
        Query::DirectNames(wanted) => {
            let result = connection.call(|client| direct_cards(client, &wanted));
            Event::DirectNames(wanted.into_iter().map(|(_, peer)| peer).collect(), result)
        }
        Query::Patch(serial, channel, message, attachment) => {
            let result = connection.call(|client| {
                Ok(previews::attachment_bytes(
                    Ok(client),
                    &channel,
                    &message,
                    &attachment.blob,
                    attachment.size,
                ))
            });
            let result = match result {
                Ok(Ok(bytes)) => std::str::from_utf8(&bytes)
                    .ok()
                    .and_then(crate::patch::parse)
                    .map(std::sync::Arc::new)
                    .ok_or_else(|| "No unified diff found in this attachment.".to_owned()),
                _ => Err("The verified attachment could not be read.".to_owned()),
            };
            Event::Patch(serial, result)
        }
        Query::JumpDate(serial, stream, at_ms) => {
            let result = connection.call(|client| {
                let found: api::MessageAt = client.call_as(&Request::MessageAt {
                    channel: stream.channel.clone(),
                    sub: stream.sub.clone(),
                    at_ms,
                })?;
                Ok(found.anchor.map(|anchor| anchor.message))
            });
            Event::Date(serial, stream, result)
        }
        Query::Jump(serial, target) => {
            let result = connection.call(|c| jump(c, &target));
            Event::Jump(serial, target, result)
        }
    }
}

fn context(
    client: &mut Client,
    channel: &str,
    message: &str,
) -> Result<api::MessageContext, Error> {
    client.call_as(&Request::MessageContext {
        channel: channel.to_owned(),
        message: message.to_owned(),
        radius: None,
    })
}

fn jump(client: &mut Client, target: &Target) -> Result<api::MessageContext, Error> {
    let local = context(client, &target.channel, &target.message);
    if !target.fetch || !matches!(&local, Err(Error::Api(error)) if error.code == "not_found") {
        return local;
    }
    let message: api::Message = client.call_as(&Request::MessageFetch {
        channel: target.channel.clone(),
        message: target.message.clone(),
        wait_ms: Some(2500),
    })?;
    // Sync may have filled the stream during the explicit fetch.
    if let Ok(context) = context(client, &target.channel, &target.message) {
        return Ok(context);
    }
    let sub = if message.kind == "sub_mention" {
        None
    } else {
        message.sub.clone()
    };
    Ok(api::MessageContext {
        sub,
        activity: Vec::new(),
        page: api::HistoryPage {
            items: vec![message],
            cursor: 0,
            older: false,
        },
        newer: false,
    })
}

fn page(client: &mut Client, key: &PageKey) -> Result<Page, Error> {
    let Stream { channel, sub } = &key.stream;
    if let Anchor::Around(message) | Anchor::Detached(message) = &key.anchor {
        let mut context = context(client, channel, message)?;
        if &context.sub != sub {
            return Err(Error::Protocol);
        }
        context.page.items.retain(|item| {
            &item.id == message
                || !context
                    .activity
                    .iter()
                    .any(|activity| activity.message == item.id && activity.root.is_some())
        });
        return Ok(Page {
            history: context.page,
            newer: context.newer,
            activity: context.activity,
        });
    }
    let before = if let Anchor::Before(position) = key.anchor {
        Some(position)
    } else {
        None
    };
    let after = if let Anchor::After(position) = key.anchor {
        Some(position)
    } else {
        None
    };
    let timeline: api::TimelinePage = client.call_as(&Request::MessageTimeline {
        channel: channel.clone(),
        sub: sub.clone(),
        before,
        after,
        limit: Some(PAGE_SIZE),
    })?;
    Ok(Page {
        history: timeline.page,
        newer: timeline.newer,
        activity: timeline.activity,
    })
}

/// Bounds each read and write on the connection by `limit`.
#[cfg_attr(not(unix), allow(unused_variables))]
fn timeout(client: Client, limit: Duration) -> Result<Client, Error> {
    // Unix streams support blocking I/O timeouts. The Windows local
    // transport provides its own named-pipe implementation.
    #[cfg(unix)]
    {
        let socket = client.handle()?;
        let timeout = Some(limit);
        socket.set_read_timeout(timeout)?;
        socket.set_write_timeout(timeout)?;
    }
    Ok(client)
}

fn workspace(client: &mut Client) -> Result<Workspace, Error> {
    let identity: api::Status = client.call_as(&Request::Status)?;
    if identity.api_version != api::API_VERSION {
        return Err(Error::Protocol);
    }
    let channels = lists::channels(client)?;
    let profile = client.call_as(&Request::ProfileGet)?;
    Ok(Workspace {
        identity,
        channels,
        profile,
    })
}

/// The named cards of the other members of direct channels, given as
/// channel and member. A member without a card in the direct channel is
/// looked up in the group channels, each read at most once.
fn direct_cards(client: &mut Client, wanted: &[(String, String)]) -> Result<Vec<api::Card>, Error> {
    let named = |card: &api::Card| !card.display_name.trim().is_empty();
    let mut found = Vec::new();
    let mut missing = std::collections::BTreeSet::new();
    for (channel, peer) in wanted {
        match lists::cards(client, channel)?
            .into_iter()
            .find(|card| &card.identity == peer && named(card))
        {
            Some(card) => found.push(card),
            None => {
                missing.insert(peer.as_str());
            }
        }
    }
    if missing.is_empty() {
        return Ok(found);
    }
    for held in lists::channels(client)?
        .iter()
        .filter(|held| held.kind == "group")
    {
        let Ok(cards) = lists::cards(client, &held.channel) else {
            continue;
        };
        for card in cards {
            if named(&card) && missing.remove(card.identity.as_str()) {
                found.push(card);
            }
        }
        if missing.is_empty() {
            break;
        }
    }
    Ok(found)
}

fn group(client: &mut Client, channel: &str) -> Result<Group, Error> {
    let direct = airc_daemon::text::parse_channel(channel).is_some_and(|id| id.is_direct());
    if direct {
        let mut cards = lists::cards(client, channel)?;
        // The other member has no card here before its daemon tracks the
        // channel. Its card is then read from a group channel it is in.
        let channels = lists::channels(client)?;
        let peer = channels
            .iter()
            .find(|held| held.channel == channel)
            .and_then(|held| held.peer.clone());
        if let Some(peer) = peer.filter(|peer| cards.iter().all(|card| &card.identity != peer)) {
            let found = channels
                .iter()
                .filter(|held| held.kind == "group")
                .find_map(|held| {
                    lists::cards(client, &held.channel)
                        .ok()?
                        .into_iter()
                        .find(|card| card.identity == peer)
                })
                // The picture of that card is held by the group channel
                // and cannot be read through this one.
                .map(|card| api::Card {
                    avatar: None,
                    ..card
                });
            cards.extend(found);
        }
        // A direct channel has cards and neither a member list nor
        // sub-channels.
        return Ok(Group {
            members: Vec::new(),
            cards,
            statuses: Vec::new(),
            subchannels: Vec::new(),
            subscriptions: api::Subscriptions {
                patterns: Default::default(),
            },
        });
    }
    let lists::Roster {
        members,
        cards,
        statuses,
    } = lists::roster(client, channel)?;
    let subchannels = lists::subchannels(client, channel)?;
    let subscriptions = client.call_as(&Request::SubchannelSubscriptions {
        channel: channel.to_owned(),
    })?;
    Ok(Group {
        members,
        cards,
        statuses,
        subchannels,
        subscriptions,
    })
}

fn details(client: &mut Client, channel: &str, detail: Detail) -> Result<Details, Error> {
    match detail {
        Detail::Members => unreachable!("members are in the group snapshot"),
        Detail::Tasks => lists::tasks(client, channel).map(Details::Tasks),
        Detail::Leases => {
            let contracts = lists::contracts(client, channel)?;
            let quorums = lists::quorums(client, channel)?;
            Ok(Details::Leases { contracts, quorums })
        }
    }
}

fn write(client: &mut Client, request: &Request) -> Result<WriteResult, Error> {
    match request {
        Request::ChannelCreate { .. }
        | Request::ChannelJoin { .. }
        | Request::ChannelDirect { .. } => client.call_as(request).map(WriteResult::Channel),
        Request::ChannelInvite { .. } => client.call_as(request).map(WriteResult::Invite),
        Request::ProfileSet { .. } | Request::ProfileStatus { .. } => {
            client.call_as(request).map(WriteResult::Profile)
        }
        Request::MessageSend { .. }
        | Request::MessageAttach { .. }
        | Request::MessageDm { .. }
        | Request::ChannelChangeMemberRole { .. }
        | Request::SubchannelCreate { .. } => client.call_as(request).map(WriteResult::Written),
        _ => client.call(request).map(|_| WriteResult::Updated),
    }
}
