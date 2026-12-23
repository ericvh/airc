use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use airc_api::{
    api::{self, Request},
    client::{Client, Error},
    connection::{self, Connection},
    lists,
};

use crate::{activity::Filter, attachment, participant, people, previews};

use crate::reference::local;
mod mutes;
pub(crate) use mutes::MuteChanges;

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
    pub archive_proof: Option<String>,
    pub anchor: Anchor,
    pub include_ignored: bool,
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
    pub introductions: Option<api::IntroductionActivity>,
    pub identity: api::Status,
    pub channels: Vec<api::Channel>,
    pub profile: api::ProfileState,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Group {
    pub members: Vec<api::Member>,
    /// Active helpers this daemon holds for the acting member in this group.
    pub renewable_helpers: Result<BTreeSet<String>, String>,
    pub cards: Vec<api::Card>,
    pub statuses: Vec<api::MemberStatus>,
    pub subchannels: Vec<api::Subchannel>,
    pub subscriptions: api::Subscriptions,
    /// This identity's entries that arrived in the conversation's source
    /// channel after its cutover: stored, not valid, and offered for a
    /// resend in the successor. With the source's channel token.
    pub pending: Option<(String, Vec<api::Message>)>,
    /// The channel policy of a group channel; absent for a direct channel
    /// and from daemons that predate it.
    pub policy: Option<api::ChannelPolicy>,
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
    pub include_ignored: bool,
}

/// A one-shot extension of one of the two open timelines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum HistoryRequest {
    Conversation(PageKey),
    Thread(ThreadKey),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RetainedHistory {
    pub request: HistoryRequest,
    pub generation: u64,
    pub ranges: Vec<std::ops::RangeInclusive<u64>>,
}

/// What a worker re-reads on its own while the window shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Watch {
    Sources(u64, local::Keys),
    Workspace(Option<String>),
    Group(String),
    References(Arc<References>),
    Page(PageKey),
    Thread(ThreadKey),
    RetainedHistory(RetainedHistory),
    Detail(String, Detail),
    Activity(Filter),
    /// The unread Activity that notifications are raised from. Read while
    /// the window is hidden too.
    Alerts(String),
    /// The messages saved for later.
    Later,
    Ignores,
    /// The profile of a participant.
    Participant(String),
}

/// One watched view: a worker holds at most one watch per slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Slot {
    Sources,
    Workspace,
    Group,
    References,
    Page,
    Thread,
    RetainedConversation,
    RetainedThread,
    Detail,
    Activity,
    Alerts,
    Later,
    Ignores,
    Participant,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct AvatarRequest {
    pub channel: String,
    pub identity: String,
    pub token: String,
}

pub(crate) enum Query {
    LoadSource(u64, local::Key),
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
    WriteChannelGuide(Request, String),
    ChannelLifecycle(
        crate::channel_window::lifecycle::Target,
        crate::channel_window::lifecycle::Job,
    ),
    ChangeMutes {
        serial: u64,
        target: crate::settings::MuteTarget,
        edits: Vec<(api::Mute, bool)>,
    },
    LoadAttachment(attachment::Destination, PathBuf, attachment::Mode),
    SaveAttachment(String, String, api::AttachmentRef, PathBuf),
    Upload(attachment::Upload),
    /// Only an explicit Mark as Read on the latest page uses the stream end.
    Ack(Stream, Option<u64>),
    Search(u64, String, bool),
    /// Reads a guide for the identity shown in channel settings.
    ChannelGuide(u64, String, String),
    IgnoreOwners,
    MembershipRevocationPlan(String),
    Jump(u64, Target, bool),
    History(u64, crate::timeline::Edge, u64, bool, HistoryRequest),
    JumpDate(u64, Stream, Option<u64>),
    JumpUnread(u64, Stream, bool),
    Patch(u64, String, String, api::AttachmentRef),
    ActivityRead(String),
    /// Reads the message a forward names from local history.
    Original(u64, crate::forward::Key),
    CheckDeletions(crate::settings::MuteTarget, BTreeSet<String>),
    /// Reads the message of a countdown that ended: channel and message.
    Countdown(String, String),
    /// Reads the revisions of a chat message: channel and message.
    Revisions(PageKey, String),
    /// Fetches the avatar with this token from an identity's card.
    Avatar(AvatarRequest),
    /// Reads the cards of the other members of these direct channels, by
    /// channel and member, so the sidebar can name them before they are
    /// opened.
    DirectNames(Vec<(String, String)>),
    /// Reads the cards of these group channels, so that names from a group
    /// the desktop has not opened can label participants and be offered
    /// as references in direct messages.
    GroupNames(Vec<String>),
    /// Reads and shrinks a picture chosen for the profile.
    PrepareAvatar(PathBuf),
}

pub(crate) enum WriteResult {
    Channel(api::Channel),
    Invite(api::Invite),
    CompactContact(api::CompactContactIssued),
    Written(api::Written),
    Profile(api::ProfileState),
    Ignores(api::Ignores),
    MembershipRevocations(api::MembershipRevocations),
    Introduction(String),
    IntroductionStarted(api::IntroductionStarted),
    Updated,
}

pub(crate) enum Event {
    Sources(u64, local::Keys, Result<local::Answers, Error>),
    LoadedSource(u64, local::Key, bool),
    DaemonConnectionChanged,
    Workspace(Box<Result<Workspace, Error>>),
    References(Arc<References>, Result<BTreeMap<String, String>, Error>),
    Group(String, Result<Group, Error>),
    Page(PageKey, Result<Page, Error>),
    History(
        u64,
        crate::timeline::Edge,
        u64,
        bool,
        bool,
        Result<Box<Page>, Error>,
    ),
    Thread(ThreadKey, Result<Box<api::ThreadPage>, Error>),
    RetainedHistory(RetainedHistory, Result<Vec<Page>, Error>),
    Detail(String, Detail, Result<Details, Error>),
    Write(Result<WriteResult, Error>),
    AttachmentLoaded(attachment::Destination, Result<attachment::Staged, String>),
    AttachmentSaved(Result<PathBuf, String>),
    Ack(Stream, Result<u64, Error>),
    Search(u64, Result<api::SearchResults, Error>),
    ChannelGuide(u64, Result<api::ChannelGuide, Error>),
    ChannelLifecycle(u64, Result<crate::channel_window::lifecycle::Reply, String>),
    Ignores(Result<api::Ignores, Error>),
    IgnoreOwners(Result<Vec<api::OwnerHistory>, Error>),
    Jump(u64, Target, Result<api::MessageContext, Error>),
    TimelineAnchor(
        u64,
        Stream,
        Result<Option<String>, Error>,
        Option<&'static str>,
    ),
    Patch(u64, Result<std::sync::Arc<crate::patch::Diff>, String>),
    Activity(Filter, Result<api::ActivityPage, Error>),
    /// The answer of [`Watch::Alerts`].
    Alerts(String, Result<api::ActivityPage, Error>),
    MutesChanged(u64, crate::settings::MuteTarget, Result<MuteChanges, Error>),
    Later(Result<api::LaterList, Error>),
    Participant(String, Result<Box<participant::Participant>, Error>),
    MembershipRevocationPlan(String, Result<api::MembershipRevocationPlan, Error>),
    ActivityRead(String, Result<api::ActivityRead, Error>),
    Original(u64, crate::forward::Key, Result<Box<api::Message>, Error>),
    /// The current local view of a countdown's message, if readable.
    Countdown(String, String, Option<Box<api::Message>>),
    /// The daemon has retired the countdown's channel.
    CountdownDeleted(String),
    Deletions(crate::settings::MuteTarget, BTreeSet<String>),
    Revisions(PageKey, Result<api::Revisions, Error>),
    /// The cards found for the members a [`Query::DirectNames`] named.
    DirectNames(Vec<String>, Result<Vec<api::Card>, Error>),
    /// The cards of the groups a [`Query::GroupNames`] named, and the
    /// groups whose cards could not be read.
    GroupNames(Vec<api::Card>, Vec<String>),
    Preview(
        previews::Key,
        Result<previews::Preview, previews::ErrorKind>,
    ),
    /// An avatar's texture, or `None` when it cannot be shown.
    Avatar(AvatarRequest, Option<egui::TextureHandle>),
    AvatarPrepared(Result<Vec<u8>, String>),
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
    pub fn start(ctx: egui::Context, daemon: connection::Target) -> std::io::Result<Self> {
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
            let (ctx, daemon, results) = (ctx.clone(), daemon.clone(), results.clone());
            std::thread::Builder::new()
                .name(name.into())
                .spawn(move || serve(&ctx, Connection::new(daemon, CALL_LIMIT), &jobs, &results))?;
        }
        {
            let daemon = daemon.clone();
            let workers = [worker.commands.clone(), worker.lookups.clone()];
            let stopped = worker.stopped.clone();
            let (ctx, results) = (ctx.clone(), results.clone());
            std::thread::Builder::new()
                .name("airc-gui changes".into())
                .spawn(move || watch_changes(daemon, &workers, &stopped, &results, &ctx))?;
        }
        std::thread::Builder::new()
            .name("airc-gui image previews".into())
            .spawn(move || {
                let mut connection = Connection::new(daemon, CALL_LIMIT);
                while let Ok(key) = image_requests.recv() {
                    let result = previews::load(&ctx, connection.client(), &key);
                    if matches!(result, Err(previews::ErrorKind::Temporary)) {
                        connection.reset();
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

/// Longest wait of one read or write of a worker's connection.
const CALL_LIMIT: Duration = Duration::from_secs(6);

/// Longest wait of one `changes` request.
const CHANGES_WAIT: Duration = Duration::from_secs(25);

/// Waits on the daemon's change counter and tells the workers to read
/// their watches when it moves, and when the daemon goes away or comes
/// back. Ends when the workers are gone.
fn watch_changes(
    daemon: connection::Target,
    workers: &[Sender<Query>],
    stopped: &AtomicBool,
    results: &Sender<Event>,
    ctx: &egui::Context,
) {
    let mut client: Option<Client> = None;
    let mut generation = 0;
    let mut reachable = true;
    while !stopped.load(Ordering::Relaxed) {
        let answer = client
            .take()
            .map_or_else(|| daemon.connect(CHANGES_WAIT * 2), Ok)
            .and_then(|mut connected| {
                let changes: api::Changes =
                    connected.call_as(&Request::Changes(api::op::Changes {
                        after: generation,
                        wait_ms: CHANGES_WAIT.as_millis() as u64,
                    }))?;
                client = Some(connected);
                Ok(changes.generation)
            });
        let was_reachable = reachable;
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
        if was_reachable != reachable {
            if results.send(Event::DaemonConnectionChanged).is_err() {
                return;
            }
            ctx.request_repaint();
        }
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
    Sources(local::Answers),
    Workspace(Box<Workspace>),
    Group(Group),
    References(BTreeMap<String, String>),
    Page(Page),
    Thread(Box<api::ThreadPage>),
    RetainedHistory(Vec<Page>),
    Detail(Details),
    Activity(api::ActivityPage),
    Alerts(api::ActivityPage),
    Later(api::LaterList),
    Ignores(api::Ignores),
    Participant(Box<participant::Participant>),
}

impl Watch {
    fn read(&self, connection: &mut Connection) -> Result<Answer, Error> {
        connection.call(|client| {
            Ok(match self {
                Self::Workspace(after) => {
                    Answer::Workspace(Box::new(workspace(client, after.clone())?))
                }
                Self::Sources(_, keys) => Answer::Sources(local::read(client, keys)),
                Self::References(keys) => Answer::References(keys.names(client)?),
                Self::Group(channel) => Answer::Group(group(client, channel)?),
                Self::Page(key) => Answer::Page(page(client, key)?),
                Self::Thread(key) => Answer::Thread(Box::new(thread_page(client, key)?)),
                Self::RetainedHistory(key) => {
                    Answer::RetainedHistory(retained_history(client, key)?)
                }
                Self::Detail(channel, detail) => Answer::Detail(details(client, channel, *detail)?),
                Self::Activity(filter) => Answer::Activity(client.call_as(&filter.request())?),
                Self::Alerts(identity) => {
                    let activity: api::ActivityPage =
                        client.call_as(&Request::ActivityList(api::op::ActivityList {
                            include_mutes: true,
                            kind: None,
                            unread_only: true,
                            query: None,
                            before: None,
                            limit: Some(crate::notify::PAGE),
                        }))?;
                    let same_identity = if let Some(mutes) = &activity.notification_mutes {
                        mutes.identity == *identity
                    } else {
                        let status = client.check_version()?;
                        status.identity == *identity && status.sub.is_none()
                    };
                    if !same_identity {
                        return Err(api::Error::new(
                            airc_api::api::code::UNKNOWN_IDENTITY,
                            "the daemon changed identities while reading notifications",
                        )
                        .into());
                    }
                    Answer::Alerts(activity)
                }
                Self::Later => Answer::Later(client.call_as(&Request::MessageLater(
                    api::op::MessageLater { limit: Some(100) },
                ))?),
                Self::Ignores => Answer::Ignores(client.call_as(&Request::IgnoreList)?),
                Self::Participant(identity) => {
                    Answer::Participant(Box::new(participant::read(client, identity)?))
                }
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
            Self::Workspace(_) => Event::Workspace(Box::new(take!(Workspace).map(|w| *w))),
            Self::Sources(generation, keys) => {
                Event::Sources(*generation, keys.clone(), take!(Sources))
            }
            Self::References(keys) => Event::References(keys.clone(), take!(References)),
            Self::Group(channel) => Event::Group(channel.clone(), take!(Group)),
            Self::Page(key) => Event::Page(key.clone(), take!(Page)),
            Self::Thread(key) => Event::Thread(key.clone(), take!(Thread)),
            Self::RetainedHistory(key) => {
                Event::RetainedHistory(key.clone(), take!(RetainedHistory))
            }
            Self::Detail(channel, detail) => Event::Detail(channel.clone(), *detail, take!(Detail)),
            Self::Activity(filter) => Event::Activity(filter.clone(), take!(Activity)),
            Self::Alerts(identity) => Event::Alerts(identity.clone(), take!(Alerts)),
            Self::Later => Event::Later(take!(Later)),
            Self::Ignores => Event::Ignores(take!(Ignores)),
            Self::Participant(identity) => Event::Participant(identity.clone(), take!(Participant)),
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
    next_slice: usize,
}

impl Watched {
    /// Whether the watch is read now: notifications are raised from a
    /// hidden window too, the views it shows are not.
    fn read_while(&self, visible: bool) -> bool {
        visible || matches!(self.watch, Watch::Alerts(_))
    }
}

/// Refresh on change. A reference scan reads every shared group's cards,
/// so coalesce successive changes for up to five seconds.
fn mark_due(watches: &mut BTreeMap<Slot, Watched>) {
    let now = Instant::now();
    for watched in watches.values_mut() {
        watched.due = match watched.watch {
            Watch::References(_) => watched.due.min(now + Duration::from_secs(5)),
            Watch::RetainedHistory(_) => watched.due.min(now + Duration::from_secs(1)),
            _ => now,
        };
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
                && !matches!(
                    slot,
                    Slot::References | Slot::RetainedConversation | Slot::RetainedThread
                )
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
    const SLICES_PER_REFRESH: usize = 6;
    let selection;
    let watch = if let Watch::RetainedHistory(key) = &watched.watch
        && key.ranges.len() > SLICES_PER_REFRESH
    {
        let start = watched.next_slice;
        let end = (start + SLICES_PER_REFRESH).min(key.ranges.len());
        watched.next_slice = end % key.ranges.len();
        selection = Watch::RetainedHistory(RetainedHistory {
            request: key.request.clone(),
            generation: key.generation,
            ranges: key.ranges[start..end].to_vec(),
        });
        &selection
    } else {
        &watched.watch
    };
    let result = watch.read(connection);
    if std::ptr::eq(watch, &watched.watch)
        && let (Ok(answer), Some(last)) = (&result, &watched.last)
        && answer == last
    {
        return Some(false);
    }
    watched.last = result.as_ref().ok().cloned();
    watched.delivered = true;
    results.send(watch.event(result)).ok()?;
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
                        next_slice: 0,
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
                    Query::Write(_)
                        | Query::WriteChannelGuide(..)
                        | Query::ChannelLifecycle(
                            _,
                            crate::channel_window::lifecycle::Job::Apply { .. }
                        )
                        | Query::ChangeMutes { .. }
                        | Query::Upload(_)
                        | Query::Ack(..)
                        | Query::ActivityRead(..)
                );
                let event = answer(ctx, &mut connection, query);
                // A cursor that moved needs no frame of its own: the
                // watches it changes wake the window below.
                let quiet = matches!(event, Event::Ack(_, Ok(_)));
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
        Query::Write(request) => Event::Write(connection.call(|c| write(c, request))),
        Query::WriteChannelGuide(request, identity) => Event::Write(connection.call(|client| {
            check_primary_identity(client, &identity)?;
            write(client, request)
        })),
        Query::ChannelLifecycle(target, job) => {
            let result = job.run(&target, connection);
            Event::ChannelLifecycle(target.serial, result)
        }
        Query::ChannelGuide(serial, channel, identity) => {
            let result = connection.call(|client| {
                check_primary_identity(client, &identity)?;
                client.call_as(&Request::ChannelGuide(api::op::ChannelGuide {
                    channel,
                    known_revision: None,
                }))
            });
            Event::ChannelGuide(serial, result)
        }
        Query::ChangeMutes {
            serial,
            target,
            edits,
        } => {
            let result = mutes::change(connection, &target.identity, edits);
            Event::MutesChanged(serial, target, result)
        }
        Query::LoadAttachment(destination, path, mode) => {
            Event::AttachmentLoaded(destination, attachment::read(&path, mode))
        }
        Query::SaveAttachment(channel, message, reference, path) => {
            let bytes = connection
                .call(|client| {
                    Ok(previews::attachment_bytes(
                        Ok(client),
                        &channel,
                        &message,
                        &reference.blob,
                        reference.size,
                    ))
                })
                .map_err(|error| error.to_string())
                .and_then(|bytes| {
                    bytes.map_err(|kind| match kind {
                        previews::ErrorKind::Temporary => {
                            "The attachment is unavailable. Try again after it syncs.".into()
                        }
                        previews::ErrorKind::Unsupported => {
                            "Could not read a verified copy of the attachment.".into()
                        }
                    })
                });
            Event::AttachmentSaved(bytes.and_then(|bytes| {
                attachment::save(&path, &bytes)
                    .map(|()| path)
                    .map_err(|error| format!("Could not save the attachment: {error}"))
            }))
        }
        Query::Upload(upload) => Event::Write(connection.call(|c| write(c, upload.request()))),
        Query::Ack(stream, position) => {
            let result = connection.call(|c| {
                let position = match position {
                    Some(position) => position,
                    None => {
                        // History includes replies after the last top-level message.
                        let page: api::HistoryPage =
                            c.call_as(&Request::MessageHistory(api::op::MessageHistory {
                                channel: stream.channel.clone(),
                                sub: stream.sub.clone(),
                                include_ignored: true,
                                before: None,
                                limit: Some(1),
                            }))?;
                        let Some(last) = page.items.last() else {
                            return Ok(page.cursor);
                        };
                        last.position
                    }
                };
                c.call(&Request::MessageAck(api::op::MessageAck {
                    channel: stream.channel.clone(),
                    sub: stream.sub.clone(),
                    position,
                }))
                .map(|_| position)
            });
            Event::Ack(stream, result)
        }
        Query::Search(serial, query, include_ignored) => Event::Search(
            serial,
            connection.call(|c| {
                c.call_as(&Request::MessageSearch(api::op::MessageSearch {
                    include_ignored,
                    query,
                    limit: Some(60),
                }))
            }),
        ),
        Query::IgnoreOwners => Event::IgnoreOwners(connection.call(lists::owners)),
        Query::LoadSource(generation, key) => {
            let success = connection.call(|c| key.fetch(c)).is_ok();
            Event::LoadedSource(generation, key, success)
        }
        Query::Original(serial, key) => {
            let result = connection.call(|c| {
                c.call_as(&Request::MessageFetch(api::op::MessageFetch {
                    include_ignored: false,
                    channel: key.0.clone(),
                    message: key.1.clone(),
                    wait_ms: Some(0),
                }))
            });
            Event::Original(serial, key, result.map(Box::new))
        }
        Query::CheckDeletions(target, channels) => {
            let mut deleted = BTreeSet::new();
            // A missing channel can also mean we left it. Require a matching
            // positive answer from the pinned primary on this connection.
            let _ = connection.call(|client| {
                check_primary_identity(client, &target.identity)?;
                for channel in channels {
                    let request =
                        Request::ChannelLifecycleStatus(api::op::ChannelLifecycleStatus {
                            channel: channel.clone(),
                        });
                    match client.call_as::<api::ChannelLifecycle>(&request) {
                        Ok(status)
                            if status.channel == channel
                                && status.state == api::ChannelLifecycleState::Deleted =>
                        {
                            deleted.insert(channel);
                        }
                        Ok(_) | Err(Error::Api(_)) => {}
                        Err(error) => return Err(error),
                    }
                }
                Ok(())
            });
            Event::Deletions(target, deleted)
        }
        Query::Countdown(channel, message) => {
            // A stream read projects effective edits and retracted placeholders.
            let result =
                connection.call(|client| context(client, &channel, &message, Some(0), true));
            if matches!(&result, Err(Error::Api(error)) if error.code == airc_api::api::code::DELETED_CHANNEL)
            {
                return Event::CountdownDeleted(channel);
            }
            let read = result
                .ok()
                .and_then(|context| {
                    context
                        .page
                        .items
                        .into_iter()
                        .find(|item| item.id == message)
                })
                .map(Box::new);
            Event::Countdown(channel, message, read)
        }
        Query::MembershipRevocationPlan(identity) => {
            let result = connection.call(|c| {
                c.call_as(&Request::ChannelRevokePlan(api::op::ChannelRevokePlan {
                    identity: identity.clone(),
                }))
            });
            Event::MembershipRevocationPlan(identity, result)
        }
        Query::Revisions(key, message) => {
            let request = Request::MessageRevisions(api::op::MessageRevisions {
                channel: key.stream.channel.clone(),
                message,
            });
            Event::Revisions(key, connection.call(|client| client.call_as(&request)))
        }
        Query::ActivityRead(event) => {
            let result = connection.call(|c| {
                c.call_as(&Request::ActivityRead(api::op::ActivityRead {
                    event: Some(event.clone()),
                    through: None,
                }))
            });
            Event::ActivityRead(event, result)
        }
        Query::Avatar(request) => {
            let face = connection
                .call(|client| {
                    client.call_as::<api::AvatarData>(&Request::AvatarGet(api::op::AvatarGet {
                        channel: request.channel.clone(),
                        identity: request.identity.clone(),
                    }))
                })
                .ok()
                .filter(|avatar| avatar.info.token == request.token)
                .and_then(|avatar| airc_api::text::unhex(&avatar.data))
                .and_then(|bytes| people::texture(ctx, &bytes));
            Event::Avatar(request, face)
        }
        Query::PrepareAvatar(path) => Event::AvatarPrepared(people::prepare(&path)),
        Query::GroupNames(groups) => {
            let mut cards = Vec::new();
            let mut failed = Vec::new();
            for group in groups {
                match connection.call(|client| lists::cards(client, &group)) {
                    Ok(found) => cards.extend(found),
                    Err(_) => failed.push(group),
                }
            }
            Event::GroupNames(cards, failed)
        }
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
                let found: api::MessageAt =
                    client.call_as(&Request::MessageAt(api::op::MessageAt {
                        channel: stream.channel.clone(),
                        sub: stream.sub.clone(),
                        at_ms,
                    }))?;
                Ok(found.anchor.map(|anchor| anchor.message))
            });
            Event::TimelineAnchor(
                serial,
                stream,
                result,
                Some("No readable messages in this stream."),
            )
        }
        Query::JumpUnread(serial, stream, include_ignored) => {
            let result = connection.call(|client| first_unread(client, &stream, include_ignored));
            Event::TimelineAnchor(serial, stream, result, None)
        }
        Query::History(serial, edge, position, follow, request) => {
            let in_thread = matches!(request, HistoryRequest::Thread(_));
            let result = connection.call(|client| match &request {
                HistoryRequest::Conversation(key) => page(client, key),
                HistoryRequest::Thread(key) => {
                    let thread = thread_page(client, key)?;
                    if thread.sub != key.stream.sub || thread.root.id != key.message {
                        return Err(Error::Protocol);
                    }
                    Ok(thread_history(thread))
                }
            });
            Event::History(
                serial,
                edge,
                position,
                follow,
                in_thread,
                result.map(Box::new),
            )
        }
        Query::Jump(serial, target, include_ignored) => {
            let result = connection.call(|c| jump(c, &target, include_ignored));
            Event::Jump(serial, target, result)
        }
    }
}

pub(crate) fn check_primary_identity(client: &mut Client, identity: &str) -> Result<(), Error> {
    let status = client.check_version()?;
    if status.identity != identity || status.sub.is_some() {
        return Err(api::Error::new(
            airc_api::api::code::UNKNOWN_IDENTITY,
            "The daemon changed identities. Reconnect before continuing.",
        )
        .into());
    }
    Ok(())
}

fn first_unread(
    client: &mut Client,
    stream: &Stream,
    include_ignored: bool,
) -> Result<Option<String>, Error> {
    let mut timeline = |after, limit| {
        client.call_as::<api::TimelinePage>(&Request::MessageTimeline(api::op::MessageTimeline {
            include_ignored: true,
            channel: stream.channel.clone(),
            sub: stream.sub.clone(),
            before: None,
            after,
            limit: Some(limit),
        }))
    };
    let start = timeline(None, 1)?;
    let mut after = start.page.cursor;
    loop {
        let page = timeline(Some(after), PAGE_SIZE)?;
        if page.page.cursor > after {
            after = page.page.cursor;
            continue;
        }
        if let Some(first) = page
            .page
            .items
            .iter()
            .find(|item| (include_ignored || !item.ignored) && crate::timeline::has_row(item))
        {
            return Ok(Some(first.id.clone()));
        }
        if !page.newer {
            return Ok(None);
        }
        after = page
            .page
            .items
            .last()
            .map(|item| item.position)
            .filter(|&position| position > after)
            .ok_or(Error::Protocol)?;
    }
}

pub(crate) fn context(
    client: &mut Client,
    channel: &str,
    message: &str,
    radius: Option<usize>,
    include_ignored: bool,
) -> Result<api::MessageContext, Error> {
    let mut context: api::MessageContext =
        client.call_as(&Request::MessageContext(api::op::MessageContext {
            include_ignored,
            channel: channel.to_owned(),
            message: message.to_owned(),
            radius,
        }))?;
    // Measure the same rows on the first jump and on every refresh.
    // Keep a targeted reply so the caller can open its thread.
    context.page.items.retain(|item| {
        item.id == message
            || !context
                .activity
                .iter()
                .any(|activity| activity.message == item.id && activity.root.is_some())
    });
    Ok(context)
}

fn jump(
    client: &mut Client,
    target: &Target,
    include_ignored: bool,
) -> Result<api::MessageContext, Error> {
    let local = context(
        client,
        &target.channel,
        &target.message,
        None,
        include_ignored,
    );
    if !target.fetch
        || !matches!(&local, Err(Error::Api(error)) if error.code == airc_api::api::code::NOT_FOUND)
    {
        return local;
    }
    let message: api::Message = client.call_as(&Request::MessageFetch(api::op::MessageFetch {
        include_ignored,
        channel: target.channel.clone(),
        message: target.message.clone(),
        wait_ms: Some(2500),
    }))?;
    // Sync may have filled the stream during the explicit fetch.
    if let Ok(context) = context(
        client,
        &target.channel,
        &target.message,
        None,
        include_ignored,
    ) {
        return Ok(context);
    }
    let sub = if message.kind == api::MessageKind::SubMention {
        None
    } else {
        message.sub.clone()
    };
    Ok(api::MessageContext {
        sub,
        activity: Vec::new(),
        page: api::HistoryPage {
            items: vec![message],
            omitted: 0,
            cursor: 0,
            older: false,
        },
        newer: false,
    })
}

fn retained_history(client: &mut Client, key: &RetainedHistory) -> Result<Vec<Page>, Error> {
    key.ranges
        .iter()
        .map(|range| {
            // A slice covers only positions from one result. Paging before filtering
            // means returning fewer visible rows still covers the original slice.
            let after = range.start().saturating_sub(1);
            let mut result = match &key.request {
                HistoryRequest::Conversation(request) => {
                    let mut request = request.clone();
                    request.anchor = Anchor::After(after);
                    page(client, &request)?
                }
                HistoryRequest::Thread(request) => {
                    let mut request = request.clone();
                    request.before = None;
                    request.after = Some(after);
                    let thread = thread_page(client, &request)?;
                    if thread.sub != request.stream.sub || thread.root.id != request.message {
                        return Err(Error::Protocol);
                    }
                    thread_history(thread)
                }
            };
            let root = match &key.request {
                HistoryRequest::Thread(request) => Some(request.message.as_str()),
                HistoryRequest::Conversation(_) => None,
            };
            result
                .history
                .items
                .retain(|item| root != Some(item.id.as_str()) && range.contains(&item.position));
            Ok(result)
        })
        .collect()
}

fn thread_page(client: &mut Client, key: &ThreadKey) -> Result<api::ThreadPage, Error> {
    client.call_as(&Request::MessageThread(api::op::MessageThread {
        include_ignored: key.include_ignored,
        channel: key.stream.channel.clone(),
        message: key.message.clone(),
        before: key.before,
        after: key.after,
        limit: Some(PAGE_SIZE - 1),
    }))
}

/// A thread uses the same history window as a conversation, with its root kept once.
pub(crate) fn thread_history(page: api::ThreadPage) -> Page {
    let mut activity = page.activity;
    for item in &mut activity {
        if item.message == page.root.id {
            item.replies = 0;
            item.participants.clear();
        }
    }
    Page {
        history: api::HistoryPage {
            items: std::iter::once(page.root).chain(page.replies).collect(),
            omitted: page.omitted,
            cursor: 0,
            older: page.older,
        },
        newer: page.newer,
        activity,
    }
}

fn page(client: &mut Client, key: &PageKey) -> Result<Page, Error> {
    let Stream { channel, sub } = &key.stream;
    if let Anchor::Around(message) | Anchor::Detached(message) = &key.anchor {
        let context = context(client, channel, message, None, key.include_ignored)?;
        if &context.sub != sub {
            return Err(Error::Protocol);
        }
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
    let timeline: api::TimelinePage =
        client.call_as(&Request::MessageTimeline(api::op::MessageTimeline {
            include_ignored: key.include_ignored,
            channel: channel.clone(),
            sub: sub.clone(),
            before,
            after,
            limit: Some(PAGE_SIZE),
        }))?;
    Ok(Page {
        history: timeline.page,
        newer: timeline.newer,
        activity: timeline.activity,
    })
}

/// Keep only the status data used by the desktop. A change to a workspace
/// also refreshes the conversation, even when only a counter advanced.
pub(crate) fn workspace_status(mut status: api::Status) -> api::Status {
    status.local_connections = None;
    for notice in &mut status.version_notices {
        notice.count = 0;
    }
    for notice in &mut status.suite_notices {
        notice.count = 0;
    }
    status
}

// Each daemon page counts *all* private rows, including unrelated records.
// Follow short or empty pages without giving a large journal unbounded
// work on the workspace thread. The selected range stays under watch.
fn introductions(
    after: Option<String>,
    mut fetch: impl FnMut(Option<String>) -> Result<api::IntroductionActivity, Error>,
) -> Result<api::IntroductionActivity, Error> {
    let mut activity = fetch(after)?;
    for _ in 1..4 {
        let Some(next) = activity.next.take() else {
            break;
        };
        let page = fetch(Some(next))?;
        activity.requests.extend(page.requests);
        activity.outgoing.extend(page.outgoing);
        activity.handoffs.extend(page.handoffs);
        activity.outcomes.extend(page.outcomes);
        activity.next = page.next;
    }
    Ok(activity)
}

#[test]
fn introductions_follow_empty_pages_and_refresh_the_selected_range() {
    let read = |start, pending| {
        introductions(start, |after| {
            let index = after.map_or(0, |s| s.parse::<u32>().unwrap());
            let mut page = api::IntroductionActivity {
                next: (index < 5).then(|| (index + 1).to_string()),
                ..Default::default()
            };
            if pending && matches!(index, 1 | 5) {
                page.requests.push(api::IntroductionRequest {
                    request: index.to_string(),
                    introducer: "Alice".into(),
                    approved: false,
                    expires_ms: 42,
                    route_hints: Vec::new(),
                });
            }
            Ok(page)
        })
        .unwrap()
    };
    let first = read(None, true);
    assert_eq!(first.requests[0].request, "1");
    assert_eq!(first.next.as_deref(), Some("4"));
    let next = read(first.next.clone(), true);
    assert_eq!(next.requests[0].request, "5");
    assert!(next.next.is_none());
    assert!(read(first.next, false).requests.is_empty());
}

fn workspace(client: &mut Client, after: Option<String>) -> Result<Workspace, Error> {
    let identity = workspace_status(client.check_version()?);
    let channels = lists::channels(client)?;
    let profile = client.call_as(&Request::ProfileGet)?;
    // Optional on older daemons.
    let introductions = if identity.private_dm_references {
        introductions(after, |after| {
            client.call_as(&Request::IntroductionActivity(
                api::op::IntroductionActivity { after },
            ))
        })
        .ok()
    } else {
        None
    };
    Ok(Workspace {
        introductions,
        identity,
        channels,
        profile,
    })
}

/// Signed third-party targets on screen in one identity's direct conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct References {
    pub identity: String,
    pub channel: String,
    pub targets: BTreeSet<String>,
}

impl References {
    /// One local card list per shared group, regardless of how many keys
    /// appear in a message. Follow the participant view's timestamp rule.
    fn names(&self, client: &mut Client) -> Result<BTreeMap<String, String>, Error> {
        check_primary_identity(client, &self.identity)?;
        let mut latest = BTreeMap::new();
        for channel in lists::channels(client)?
            .iter()
            .filter(|channel| airc_api::participant::shared(channel))
        {
            for card in lists::cards(client, &channel.channel)? {
                if self.targets.contains(&card.identity) {
                    let entry = latest
                        .entry(card.identity)
                        .or_insert((card.timestamp_ms, card.display_name.clone()));
                    if card.timestamp_ms > entry.0 {
                        *entry = (card.timestamp_ms, card.display_name);
                    }
                }
            }
        }
        Ok(latest
            .into_iter()
            .map(|(key, (_, name))| (key, name))
            .collect())
    }
}

/// The named cards of the other members of direct channels, given as
/// channel and member. A member without a card in the direct channel is
/// looked up in the group channels, each read at most once.
fn direct_cards(client: &mut Client, wanted: &[(String, String)]) -> Result<Vec<api::Card>, Error> {
    let named = |card: &api::Card| !card.display_name.trim().is_empty();
    let mut found = Vec::new();
    let mut missing = std::collections::BTreeSet::new();
    for (channel, peer) in wanted {
        match lists::card(client, channel, peer)?.filter(named) {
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
        .filter(|held| held.kind == api::ChannelKind::Group)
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

/// The pending resends of `channel`'s conversation: of `channel` when it is
/// a source with a successor, else of the source it succeeds.
fn pending(
    client: &mut Client,
    channels: &[api::Channel],
    channel: &str,
) -> Result<Option<(String, Vec<api::Message>)>, Error> {
    let Some(held) = channels.iter().find(|held| held.channel == channel) else {
        return Ok(None);
    };
    let source = if held.successor.is_some() {
        channel.to_owned()
    } else if let Some(predecessor) = &held.predecessor {
        predecessor.clone()
    } else {
        return Ok(None);
    };
    /// The result of `message_pending`.
    #[derive(serde::Deserialize)]
    struct Pending {
        items: Vec<api::Message>,
    }
    let pending: Pending = client.call_as(&Request::MessagePending(api::op::MessagePending {
        channel: source.clone(),
    }))?;
    Ok(Some((source, pending.items)))
}

fn group(client: &mut Client, channel: &str) -> Result<Group, Error> {
    let direct = airc_api::text::parse_channel(channel).is_some_and(|id| id.is_direct());
    let channels = lists::channels(client)?;
    let pending = pending(client, &channels, channel)?;
    if direct {
        let mut cards = lists::cards(client, channel)?;
        // The other member has no card here before its daemon tracks the
        // channel. Its card is then read from a group channel it is in.
        let peer = channels
            .iter()
            .find(|held| held.channel == channel)
            .and_then(|held| held.peer.clone());
        if let Some(peer) = peer.filter(|peer| cards.iter().all(|card| &card.identity != peer)) {
            let found = channels
                .iter()
                .filter(|held| held.kind == api::ChannelKind::Group)
                .find_map(|held| lists::card(client, &held.channel, &peer).ok().flatten())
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
            renewable_helpers: Ok(BTreeSet::new()),
            cards,
            statuses: Vec::new(),
            subchannels: Vec::new(),
            subscriptions: api::Subscriptions {
                patterns: Default::default(),
            },
            pending,
            policy: None,
        });
    }
    let lists::Roster {
        members,
        cards,
        statuses,
    } = lists::roster(client, channel)?;
    let renewable_helpers = match members.iter().find(|member| member.me) {
        Some(me)
            if members
                .iter()
                .any(|member| member.issuer.as_deref() == Some(&me.identity)) =>
        {
            lists::subs(client)
                .map(|subs| {
                    subs.into_iter()
                        .filter(|sub| sub.channel == channel && sub.member)
                        .map(|sub| sub.identity)
                        .collect()
                })
                .map_err(|error| error.to_string())
        }
        _ => Ok(BTreeSet::new()),
    };
    let subchannels = lists::subchannels(client, channel)?;
    let subscriptions = client.call_as(&Request::SubchannelSubscriptions(
        api::op::SubchannelSubscriptions {
            channel: channel.to_owned(),
        },
    ))?;
    // A daemon that predates channel policies refuses the request.
    let policy = client
        .call_as(&Request::ChannelPolicy(api::op::ChannelPolicy {
            channel: channel.to_owned(),
        }))
        .ok();
    Ok(Group {
        members,
        renewable_helpers,
        cards,
        statuses,
        subchannels,
        subscriptions,
        pending,
        policy,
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

/// An older authoring daemon would sign every target supplied by the desktop.
pub(crate) fn protect_dm_references(status: &api::Status, mentions: &mut Vec<String>) {
    if !status.private_dm_references {
        mentions.clear();
    }
}

fn write(client: &mut Client, mut request: Request) -> Result<WriteResult, Error> {
    match &mut request {
        Request::ChannelGrant(api::op::ChannelGrant { contact, .. })
        | Request::MessageDm(api::op::MessageDm { contact, .. })
            if contact.starts_with("contact:v") =>
        {
            let bundle: api::CompactContactResolved =
                client.call_as(&Request::ContactResolve(api::op::ContactResolve {
                    token: contact.clone(),
                }))?;
            *contact = bundle.contact;
        }
        Request::MessageSend(api::op::MessageSend {
            channel, mentions, ..
        })
        | Request::MessageEdit(api::op::MessageEdit {
            channel, mentions, ..
        })
        | Request::MessageForward(api::op::MessageForward {
            channel, mentions, ..
        }) if !mentions.is_empty()
            && airc_api::text::parse_channel(channel).is_some_and(|id| id.is_direct()) =>
        {
            // Check on the writing connection. An older daemon may have
            // replaced the one that supplied the workspace.
            protect_dm_references(&client.check_version()?, mentions);
        }
        _ => {}
    }
    let request = &request;
    match request {
        Request::ChannelCreate(_) | Request::ChannelJoin(_) | Request::ChannelDirect(_) => {
            client.call_as(request).map(WriteResult::Channel)
        }
        Request::ChannelInvite(_) | Request::ChannelInviteCompact(_) => {
            client.call_as(request).map(WriteResult::Invite)
        }
        Request::IntroductionPrivate(_) => client
            .call_as::<api::IntroductionValue>(request)
            .map(|v| WriteResult::Introduction(v.value)),
        Request::IntroductionStart(_) => client
            .call_as(request)
            .map(WriteResult::IntroductionStarted),
        Request::ContactIssue(_) => client.call_as(request).map(WriteResult::CompactContact),
        Request::IgnoreSet(_) => client.call_as(request).map(WriteResult::Ignores),
        Request::ChannelRevokeBatch(_) => client
            .call_as(request)
            .map(WriteResult::MembershipRevocations),
        Request::ProfileSet(_) | Request::ProfileStatus(_) => {
            client.call_as(request).map(WriteResult::Profile)
        }
        Request::MessageSend(_)
        | Request::MessageAttach(_)
        | Request::MessageDm(_)
        | Request::ChannelChangeMemberRole(_)
        | Request::SubchannelCreate(_) => client.call_as(request).map(WriteResult::Written),
        _ => client.call(request).map(|_| WriteResult::Updated),
    }
}
