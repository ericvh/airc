use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
#[cfg(unix)]
use std::time::Duration;

use airc_daemon::{
    api::{self, Request},
    client::{Client, Error},
    state::Paths,
};
use serde::Deserialize;

use crate::{attachment, people, previews};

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
    pub notice: Option<String>,
}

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

#[derive(PartialEq, Eq)]
pub(crate) struct Workspace {
    pub identity: api::Status,
    pub channels: Vec<api::Channel>,
    pub profile: api::ProfileState,
}

#[derive(PartialEq, Eq)]
pub(crate) struct Group {
    pub members: Vec<api::Member>,
    pub cards: Vec<api::Card>,
    pub statuses: Vec<api::MemberStatus>,
    pub subchannels: Vec<api::Subchannel>,
    pub subscriptions: api::Subscriptions,
}

#[derive(PartialEq, Eq)]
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

pub(crate) enum Query {
    Workspace,
    Group(String),
    Page(PageKey),
    Thread(ThreadKey),
    Detail(String, Detail),
    Write(Request),
    LoadAttachment(attachment::Destination, PathBuf),
    Upload(attachment::Upload),
    Ack(Stream, u64),
    Search(u64, String),
    Jump(u64, Target),
    Mentions,
    MentionRead(String, String),
    /// Fetches the avatar with this token from an identity's card.
    Avatar {
        channel: String,
        identity: String,
        token: String,
    },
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
    Mentions(Result<api::MentionResults, Error>),
    MentionRead(String, Result<(), Error>),
    Preview(
        previews::Key,
        Result<egui::TextureHandle, previews::ErrorKind>,
    ),
    /// An avatar's texture, or `None` when it cannot be shown.
    Avatar(String, Option<egui::TextureHandle>),
    AvatarPrepared(Result<Vec<u8>, String>),
}

pub(crate) struct Worker {
    pub commands: Sender<Query>,
    pub events: Receiver<Event>,
    pub lookups: Sender<Query>,
    pub previews: Sender<previews::Key>,
}

impl Worker {
    pub fn start(ctx: egui::Context, paths: Paths) -> std::io::Result<Self> {
        let (commands, queued) = mpsc::channel();
        let (results, events) = mpsc::channel();
        let (lookups, lookup_queue) = mpsc::channel();
        for (name, jobs) in [
            ("airc-gui daemon", queued),
            ("airc-gui lookup", lookup_queue),
        ] {
            let (ctx, paths, results) = (ctx.clone(), paths.clone(), results.clone());
            std::thread::Builder::new()
                .name(name.into())
                .spawn(move || {
                    while let Ok(query) = jobs.recv() {
                        let client = || Client::connect(&paths).and_then(configure);
                        let event = match query {
                            Query::Workspace => Event::Workspace(Box::new(on(client(), workspace))),
                            Query::Group(channel) => {
                                let result = on(client(), |c| group(c, &channel));
                                Event::Group(channel, result)
                            }
                            Query::Page(key) => {
                                let result = on(client(), |c| page(c, &key));
                                Event::Page(key, result)
                            }
                            Query::Thread(key) => {
                                let result = on(client(), |client| {
                                    client.call_as(&Request::MessageThread {
                                        channel: key.stream.channel.clone(),
                                        message: key.message.clone(),
                                        before: key.before,
                                        after: key.after,
                                        limit: Some(PAGE_SIZE - 1),
                                    })
                                });
                                Event::Thread(key, result.map(Box::new))
                            }
                            Query::Detail(channel, detail) => {
                                let result = on(client(), |c| details(c, &channel, detail));
                                Event::Detail(channel, detail, result)
                            }
                            Query::Write(request) => {
                                Event::Write(on(client(), |c| write(c, &request)))
                            }
                            Query::LoadAttachment(destination, path) => {
                                Event::AttachmentLoaded(destination, attachment::read(&path))
                            }
                            Query::Upload(upload) => {
                                Event::Write(on(client(), |c| write(c, &upload.request())))
                            }
                            Query::Ack(stream, position) => {
                                let result = on(client(), |c| {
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
                                on(client(), |c| {
                                    c.call_as(&Request::MessageSearch {
                                        query,
                                        limit: Some(60),
                                    })
                                }),
                            ),
                            Query::Mentions => Event::Mentions(on(client(), |c| {
                                c.call_as(&Request::MessageMentions { limit: Some(60) })
                            })),
                            Query::MentionRead(channel, notice) => {
                                let result = on(client(), |c| {
                                    c.call(&Request::MessageMentionRead {
                                        channel,
                                        notice: notice.clone(),
                                    })
                                    .map(drop)
                                });
                                Event::MentionRead(notice, result)
                            }
                            Query::Avatar {
                                channel,
                                identity,
                                token,
                            } => {
                                let face = on(client(), |c| {
                                    c.call_as::<api::AvatarData>(&Request::AvatarGet {
                                        channel,
                                        identity,
                                    })
                                })
                                .ok()
                                .filter(|avatar| avatar.info.token == token)
                                .and_then(|avatar| hex::decode(avatar.data).ok())
                                .and_then(|bytes| people::texture(&ctx, &bytes));
                                Event::Avatar(token, face)
                            }
                            Query::PrepareAvatar(path) => {
                                Event::AvatarPrepared(people::prepare(&path))
                            }
                            Query::Jump(serial, target) => {
                                let result = on(client(), |c| jump(c, &target));
                                Event::Jump(serial, target, result)
                            }
                        };
                        if results.send(event).is_err() {
                            break;
                        }
                        ctx.request_repaint();
                    }
                })?;
        }
        let (previews, image_requests) = mpsc::channel();
        std::thread::Builder::new()
            .name("airc-gui image previews".into())
            .spawn(move || {
                while let Ok(key) = image_requests.recv() {
                    let result =
                        previews::load(&ctx, Client::connect(&paths).and_then(configure), &key);
                    if results.send(Event::Preview(key, result)).is_err() {
                        break;
                    }
                    ctx.request_repaint();
                }
            })?;
        Ok(Self {
            commands,
            events,
            lookups,
            previews,
        })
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

fn configure(client: Client) -> Result<Client, Error> {
    // Unix streams support blocking I/O timeouts. The Windows local
    // transport provides its own named-pipe implementation.
    #[cfg(unix)]
    {
        let socket = client.handle()?;
        let timeout = Some(Duration::from_secs(6));
        socket.set_read_timeout(timeout)?;
        socket.set_write_timeout(timeout)?;
    }
    Ok(client)
}

fn on<T>(
    client: Result<Client, Error>,
    call: impl FnOnce(&mut Client) -> Result<T, Error>,
) -> Result<T, Error> {
    client.and_then(|mut client| call(&mut client))
}

fn workspace(client: &mut Client) -> Result<Workspace, Error> {
    #[derive(Deserialize)]
    struct Channels {
        channels: Vec<api::Channel>,
    }
    let identity: api::Status = client.call_as(&Request::Status)?;
    if identity.api_version != api::API_VERSION {
        return Err(Error::Protocol);
    }
    let Channels { channels } = client.call_as(&Request::ChannelList)?;
    let profile = client.call_as(&Request::ProfileGet)?;
    Ok(Workspace {
        identity,
        channels,
        profile,
    })
}

fn group(client: &mut Client, channel: &str) -> Result<Group, Error> {
    #[derive(Deserialize)]
    struct Members {
        members: Vec<api::Member>,
    }
    #[derive(Deserialize)]
    struct Cards {
        cards: Vec<api::Card>,
    }
    #[derive(Deserialize)]
    struct Statuses {
        statuses: Vec<api::MemberStatus>,
    }
    #[derive(Deserialize)]
    struct Subchannels {
        subchannels: Vec<api::Subchannel>,
    }

    let channel = || channel.to_owned();
    let Members { members } = client.call_as(&Request::ChannelMembers { channel: channel() })?;
    let Cards { cards } = client.call_as(&Request::CardList { channel: channel() })?;
    let Statuses { statuses } = client.call_as(&Request::StatusList { channel: channel() })?;
    let Subchannels { subchannels } =
        client.call_as(&Request::SubchannelList { channel: channel() })?;
    let subscriptions = client.call_as(&Request::SubchannelSubscriptions { channel: channel() })?;
    Ok(Group {
        members,
        cards,
        statuses,
        subchannels,
        subscriptions,
    })
}

fn details(client: &mut Client, channel: &str, detail: Detail) -> Result<Details, Error> {
    #[derive(Deserialize)]
    struct Tasks {
        tasks: Vec<api::Task>,
    }
    #[derive(Deserialize)]
    struct Contracts {
        contracts: Vec<api::Contract>,
    }
    let channel = channel.to_owned();
    match detail {
        Detail::Members => unreachable!("members are in the group snapshot"),
        Detail::Tasks => client
            .call_as(&Request::TaskList {
                channel,
                state: None,
            })
            .map(|Tasks { tasks }| Details::Tasks(tasks)),
        Detail::Leases => {
            #[derive(Deserialize)]
            struct Quorums {
                quorums: Vec<api::Quorum>,
            }
            let Contracts { contracts } = client.call_as(&Request::ContractList {
                channel: channel.clone(),
            })?;
            let Quorums { quorums } = client.call_as(&Request::QuorumList { channel })?;
            Ok(Details::Leases { contracts, quorums })
        }
    }
}

fn write(client: &mut Client, request: &Request) -> Result<WriteResult, Error> {
    match request {
        Request::ChannelCreate { .. } | Request::ChannelJoin { .. } => {
            client.call_as(request).map(WriteResult::Channel)
        }
        Request::ChannelInvite { .. } => client.call_as(request).map(WriteResult::Invite),
        Request::ProfileSet { .. } | Request::ProfileStatus { .. } => {
            client.call_as(request).map(WriteResult::Profile)
        }
        Request::MessageSend { .. }
        | Request::MessageAttach { .. }
        | Request::MessageDm { .. }
        | Request::SubchannelCreate { .. } => client.call_as(request).map(WriteResult::Written),
        _ => client.call(request).map(|_| WriteResult::Updated),
    }
}
