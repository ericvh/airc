use std::sync::mpsc::{self, Receiver, Sender};
#[cfg(unix)]
use std::time::Duration;

use airc_daemon::{
    api::{self, Request},
    client::{Client, Error},
    state::Paths,
};
use serde::Deserialize;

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
    pub before: Option<u64>,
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
}

#[derive(PartialEq, Eq)]
pub(crate) struct Group {
    pub members: Vec<api::Member>,
    pub cards: Vec<api::Card>,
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

pub(crate) enum Query {
    Workspace,
    Group(String),
    Page(PageKey),
    Detail(String, Detail),
    Write(Request),
    Ack(Stream, u64),
    Fetch(Stream, String),
}

pub(crate) enum WriteResult {
    Channel(api::Channel),
    Invite(api::Invite),
    Written(api::Written),
    Updated,
}

pub(crate) enum Event {
    Workspace(Result<Workspace, Error>),
    Group(String, Result<Group, Error>),
    Page(PageKey, Result<api::HistoryPage, Error>),
    Detail(String, Detail, Result<Details, Error>),
    Write(Result<WriteResult, Error>),
    Ack(Stream, u64, Result<(), Error>),
    Fetch(Stream, String, Result<api::Message, Error>),
}

pub(crate) struct Worker {
    pub commands: Sender<Query>,
    pub events: Receiver<Event>,
}

impl Worker {
    pub fn start(ctx: egui::Context, paths: Paths) -> std::io::Result<Self> {
        let (commands, queued) = mpsc::channel();
        let (results, events) = mpsc::channel();
        std::thread::Builder::new()
            .name("airc-gui daemon".into())
            .spawn(move || {
                while let Ok(query) = queued.recv() {
                    let client = Client::connect(&paths).and_then(configure);
                    let event = match query {
                        Query::Workspace => Event::Workspace(on(client, workspace)),
                        Query::Group(channel) => {
                            let result = on(client, |c| group(c, &channel));
                            Event::Group(channel, result)
                        }
                        Query::Page(key) => {
                            let result = on(client, |c| {
                                c.call_as(&Request::MessageHistory {
                                    channel: key.stream.channel.clone(),
                                    sub: key.stream.sub.clone(),
                                    before: key.before,
                                    limit: Some(PAGE_SIZE),
                                })
                            });
                            Event::Page(key, result)
                        }
                        Query::Detail(channel, detail) => {
                            let result = on(client, |c| details(c, &channel, detail));
                            Event::Detail(channel, detail, result)
                        }
                        Query::Write(request) => Event::Write(on(client, |c| write(c, &request))),
                        Query::Ack(stream, position) => {
                            let result = on(client, |c| {
                                c.call(&Request::MessageAck {
                                    channel: stream.channel.clone(),
                                    sub: stream.sub.clone(),
                                    position,
                                })
                                .map(drop)
                            });
                            Event::Ack(stream, position, result)
                        }
                        Query::Fetch(stream, id) => {
                            let result = on(client, |c| {
                                c.call_as(&Request::MessageFetch {
                                    channel: stream.channel.clone(),
                                    message: id.clone(),
                                    wait_ms: Some(2500),
                                })
                            });
                            Event::Fetch(stream, id, result)
                        }
                    };
                    if results.send(event).is_err() {
                        break;
                    }
                    ctx.request_repaint();
                }
            })?;
        Ok(Self { commands, events })
    }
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
    Ok(Workspace { identity, channels })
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
    struct Subchannels {
        subchannels: Vec<api::Subchannel>,
    }

    let channel = || channel.to_owned();
    let Members { members } = client.call_as(&Request::ChannelMembers { channel: channel() })?;
    let Cards { cards } = client.call_as(&Request::CardList { channel: channel() })?;
    let Subchannels { subchannels } =
        client.call_as(&Request::SubchannelList { channel: channel() })?;
    let subscriptions = client.call_as(&Request::SubchannelSubscriptions { channel: channel() })?;
    Ok(Group {
        members,
        cards,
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
        Request::MessageSend { .. }
        | Request::MessageDm { .. }
        | Request::SubchannelCreate { .. } => client.call_as(request).map(WriteResult::Written),
        _ => client.call(request).map(|_| WriteResult::Updated),
    }
}
