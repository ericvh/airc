//! The local socket boundary and exhaustive dispatch to request handlers.

use std::sync::Arc;
use std::time::Duration;

use airc_proto::ChannelId;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use super::{Request, Shared, api, identity, kind_out, local, now, result, text};
use crate::api::Response;

/// How long to try replying before shutting down for a local stop request.
const STOP_REPLY_WAIT: Duration = Duration::from_secs(1);

/// The argument of a request that names a channel the daemon tracks. It
/// holds a channel token or, before [`Shared::resolve_channel`], a channel
/// name. `channel_join` is absent: its argument can be a channel the daemon
/// does not track yet.
fn channel_argument(request: &mut Request) -> Option<&mut String> {
    match request {
        Request::IdentityRotationProof { channel, .. }
        | Request::ChannelInvite { channel, .. }
        | Request::ChannelMembers { channel }
        | Request::ChannelGrant { channel, .. }
        | Request::ChannelRotate { channel, .. }
        | Request::ChannelRequestKeys { channel }
        | Request::ChannelRevoke { channel, .. }
        | Request::ChannelLeave { channel, .. }
        | Request::MailboxSet { channel, .. }
        | Request::ChannelRetention { channel }
        | Request::ChannelRetain { channel, .. }
        | Request::SubchannelCreate { channel, .. }
        | Request::SubchannelList { channel }
        | Request::SubchannelRename { channel, .. }
        | Request::SubchannelDescribe { channel, .. }
        | Request::SubchannelArchive { channel, .. }
        | Request::SubchannelSubscribe { channel, .. }
        | Request::SubchannelSubscriptions { channel }
        | Request::MessageSend { channel, .. }
        | Request::MessageAttach { channel, .. }
        | Request::MessageForward { channel, .. }
        | Request::AttachmentGet { channel, .. }
        | Request::MessageFetch { channel, .. }
        | Request::MessageRead { channel, .. }
        | Request::MessageHistory { channel, .. }
        | Request::MessageTimeline { channel, .. }
        | Request::MessageThread { channel, .. }
        | Request::MessageWatch { channel, .. }
        | Request::MessageReact { channel, .. }
        | Request::MessageAt { channel, .. }
        | Request::MessageContext { channel, .. }
        | Request::MessageMentionRead { channel, .. }
        | Request::TaskRequest { channel, .. }
        | Request::TaskProgress { channel, .. }
        | Request::TaskResult { channel, .. }
        | Request::TaskCancel { channel, .. }
        | Request::TaskList { channel, .. }
        | Request::ContractDeclare { channel, .. }
        | Request::ContractList { channel }
        | Request::LeaseRequest { channel, .. }
        | Request::LeaseRenew { channel, .. }
        | Request::LeaseRelease { channel, .. }
        | Request::CardSet { channel, .. }
        | Request::CardList { channel }
        | Request::AvatarGet { channel, .. }
        | Request::StatusSet { channel, .. }
        | Request::StatusList { channel }
        | Request::VoteDeclare { channel, .. }
        | Request::VoteCast { channel, .. }
        | Request::QuorumDeclare { channel, .. }
        | Request::QuorumList { channel, .. }
        | Request::QuorumAcquire { channel, .. }
        | Request::QuorumRenew { channel, .. }
        | Request::QuorumRelease { channel, .. }
        | Request::QuorumPropose { channel, .. }
        | Request::QuorumAck { channel, .. }
        | Request::MessageAck { channel, .. }
        | Request::MessageUnread { channel, .. }
        | Request::MessageSave { channel, .. }
        | Request::SubCreate { channel, .. }
        | Request::SubRenew { channel, .. } => Some(channel),
        Request::Status
        | Request::Changes { .. }
        | Request::Stop
        | Request::IdentityReload
        | Request::PeerAdd { .. }
        | Request::PeerList
        | Request::PeerDiscover { .. }
        | Request::PeerLookup { .. }
        | Request::ChannelCreate { .. }
        | Request::ChannelJoin { .. }
        | Request::ChannelList
        | Request::ChannelDirect { .. }
        | Request::MessageDm { .. }
        | Request::MessageSearch { .. }
        | Request::MessageWait { .. }
        | Request::MessageMentions { .. }
        | Request::ActivityList { .. }
        | Request::ActivityRead { .. }
        | Request::MessageLater { .. }
        | Request::ProfileGet
        | Request::ProfileSet { .. }
        | Request::ProfileStatus { .. }
        | Request::SubList => None,
    }
}

/// Whether a successful request changes what clients read without storing
/// an entry, so that `changes` reports it.
fn changes_local_state(request: &Request) -> bool {
    matches!(
        request,
        Request::MessageAck { .. }
            | Request::MessageUnread { .. }
            | Request::MessageSave { .. }
            | Request::MessageMentionRead { .. }
            | Request::ActivityRead { .. }
            | Request::MessageWatch { .. }
            | Request::ChannelJoin { .. }
            | Request::ChannelDirect { .. }
            | Request::PeerAdd { .. }
            | Request::SubchannelSubscribe { .. }
            | Request::ChannelRetain { .. }
            | Request::IdentityReload
            | Request::ProfileSet { .. }
            | Request::ProfileStatus { .. }
    )
}

/// Whether a sub-identity may make the request. It acts in the channel it
/// was admitted to: it changes neither the daemon, its peers, and its
/// keys, nor the set of channels and identities.
fn open_to_subs(request: &Request) -> bool {
    !matches!(
        request,
        Request::Stop
            | Request::IdentityReload
            | Request::IdentityRotationProof { .. }
            | Request::PeerAdd { .. }
            | Request::PeerDiscover { .. }
            | Request::ChannelCreate { .. }
            | Request::ChannelJoin { .. }
            | Request::ChannelInvite { .. }
            | Request::ChannelRotate { .. }
            | Request::MailboxSet { .. }
            | Request::ChannelDirect { .. }
            | Request::MessageDm { .. }
            | Request::SubCreate { .. }
            | Request::SubRenew { .. }
            | Request::ProfileGet
            | Request::ProfileSet { .. }
            | Request::ProfileStatus { .. }
    )
}

impl Shared {
    /// Replaces a channel name in the request with the token of the one
    /// tracked channel that has it. Text that starts with `ch:` is a token
    /// and is left for the handler to parse. A name is text another
    /// participant chose: several channels can have it, and then none is
    /// picked.
    fn resolve_channel(&self, request: &mut Request) -> Result<(), api::Error> {
        let Some(given) = channel_argument(request) else {
            return Ok(());
        };
        if given.starts_with("ch:") {
            return Ok(());
        }
        let mut core = self.core();
        let ids: Vec<ChannelId> = core.node.channels().cloned().collect();
        let mut named = ids
            .iter()
            .filter(|id| self.channel_name(&mut core, id).as_deref() == Some(given.as_str()))
            .map(text::channel);
        let Some(token) = named.next() else {
            return Err(api::Error::new(
                "unknown_channel",
                "no tracked channel has this name",
            ));
        };
        let others: Vec<String> = named.collect();
        if !others.is_empty() {
            return Err(api::Error::new(
                "ambiguous_channel",
                format!(
                    "{} tracked channels have this name; use a token: {token}, {}",
                    others.len() + 1,
                    others.join(", ")
                ),
            ));
        }
        *given = token;
        Ok(())
    }

    fn status(&self) -> Result<Value, api::Error> {
        let me = &self.me;
        let addr = self.transport.addr();
        let mut core = self.core();
        let sub = self.sub_out(&mut core, me);
        let identity = self.acting(&core)?;
        let version_notices = core
            .node
            .version_observations()
            .map(|(peer, kind, notice)| {
                let (layer, supported) = match kind {
                    airc_node::VersionKind::Sync => {
                        (api::VersionLayer::Sync, airc_proto::WIRE_VERSION)
                    }
                    airc_node::VersionKind::Envelope => (
                        api::VersionLayer::Envelope,
                        airc_proto::MAX_ENVELOPE_VERSION,
                    ),
                };
                api::PeerVersion {
                    peer: text::peer(peer),
                    layer,
                    version: notice.version,
                    supported,
                    count: notice.count,
                }
            })
            .collect();
        result(api::Status {
            api_version: api::API_VERSION,
            pid: std::process::id(),
            endpoint: text::peer(&addr.peer),
            identity: text::identity(me),
            owner: text::identity(&identity.owner),
            kind: kind_out(identity.kind),
            contact: identity.contact(),
            addr: text::peer_addr(&addr),
            relays: addr.relays,
            connected: self.transport.connected().len(),
            channels: core.node.channels().count(),
            version_notices,
            sub,
        })
    }

    async fn handle(self: &Arc<Self>, mut request: Request) -> Result<Value, api::Error> {
        if self.me != self.main && !open_to_subs(&request) {
            return Err(api::Error::new(
                "sub_identity",
                "a sub-identity cannot make this request",
            ));
        }
        self.resolve_channel(&mut request)?;
        let me = &self.me;
        match request {
            request @ (Request::SubCreate { .. } | Request::SubRenew { .. } | Request::SubList) => {
                self.handle_sub(request)
            }
            request @ (Request::IdentityRotationProof { .. } | Request::ChannelRotate { .. }) => {
                self.handle_rotation(request)
            }
            Request::IdentityReload => {
                let identity = identity::load(&self.paths, now())?;
                {
                    let mut core = self.core();
                    core.node.set_delegation(me, &identity.chain, now())?;
                    core.identity = identity;
                }
                self.invalidate_streams(|stream| stream.reader == *me);
                self.status()
            }
            Request::Status => self.status(),
            Request::Stop => Ok(json!({})),
            Request::Changes { after, wait_ms } => self.wait_changes(after, wait_ms).await,
            request @ (Request::ActivityList { .. } | Request::ActivityRead { .. }) => {
                self.handle_activity(request)
            }
            request @ (Request::PeerAdd { .. }
            | Request::PeerList
            | Request::PeerDiscover { .. }
            | Request::PeerLookup { .. }) => self.handle_peer(request).await,
            request @ (Request::ChannelCreate { .. }
            | Request::ChannelInvite { .. }
            | Request::ChannelJoin { .. }
            | Request::ChannelList
            | Request::ChannelDirect { .. }
            | Request::ChannelMembers { .. }
            | Request::ChannelGrant { .. }
            | Request::ChannelRevoke { .. }
            | Request::ChannelRequestKeys { .. }
            | Request::ChannelLeave { .. }
            | Request::MailboxSet { .. }
            | Request::ChannelRetention { .. }
            | Request::ChannelRetain { .. }) => self.handle_channel(request),
            request @ (Request::SubchannelCreate { .. }
            | Request::SubchannelList { .. }
            | Request::SubchannelRename { .. }
            | Request::SubchannelDescribe { .. }
            | Request::SubchannelArchive { .. }
            | Request::SubchannelSubscribe { .. }
            | Request::SubchannelSubscriptions { .. }) => self.handle_subchannel(request),
            request @ (Request::MessageAttach { .. } | Request::AttachmentGet { .. }) => {
                self.handle_attachment(request).await
            }
            request @ (Request::MessageSend { .. }
            | Request::MessageForward { .. }
            | Request::MessageDm { .. }
            | Request::MessageFetch { .. }
            | Request::MessageRead { .. }
            | Request::MessageHistory { .. }
            | Request::MessageTimeline { .. }
            | Request::MessageThread { .. }
            | Request::MessageWatch { .. }
            | Request::MessageSave { .. }
            | Request::MessageLater { .. }
            | Request::MessageReact { .. }
            | Request::MessageSearch { .. }
            | Request::MessageAt { .. }
            | Request::MessageContext { .. }
            | Request::MessageMentions { .. }
            | Request::MessageMentionRead { .. }
            | Request::MessageWait { .. }
            | Request::MessageAck { .. }
            | Request::MessageUnread { .. }) => self.handle_message(request).await,
            request @ (Request::TaskRequest { .. }
            | Request::TaskProgress { .. }
            | Request::TaskResult { .. }
            | Request::TaskCancel { .. }
            | Request::TaskList { .. }) => self.handle_task(request),
            request @ (Request::VoteDeclare { .. }
            | Request::VoteCast { .. }
            | Request::QuorumDeclare { .. }
            | Request::QuorumList { .. }
            | Request::QuorumAcquire { .. }
            | Request::QuorumRenew { .. }
            | Request::QuorumRelease { .. }
            | Request::QuorumPropose { .. }
            | Request::QuorumAck { .. }) => self.handle_quorum(request),
            request @ (Request::ContractDeclare { .. }
            | Request::ContractList { .. }
            | Request::LeaseRequest { .. }
            | Request::LeaseRenew { .. }
            | Request::LeaseRelease { .. }) => self.handle_lease(request),
            request @ (Request::CardSet { .. }
            | Request::CardList { .. }
            | Request::AvatarGet { .. }
            | Request::StatusSet { .. }
            | Request::StatusList { .. }
            | Request::ProfileGet
            | Request::ProfileSet { .. }
            | Request::ProfileStatus { .. }) => self.handle_profile(request),
        }
    }

    pub(super) async fn serve(self: Arc<Self>, stream: local::Stream) {
        let (reader, mut writer) = tokio::io::split(stream);
        let mut lines = BufReader::new(reader).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let mut stop = false;
            let outcome = match serde_json::from_str::<api::Call>(&line) {
                Ok(call) => match self.as_identity(call.acting.as_deref()) {
                    Ok(acting) => {
                        let local = changes_local_state(&call.request);
                        let reminder_changed = matches!(call.request, Request::MessageSave { .. });
                        let stopping = matches!(call.request, Request::Stop);
                        let outcome = acting.handle(call.request).await;
                        stop = stopping && outcome.is_ok();
                        if local && outcome.is_ok() {
                            self.touch();
                            if reminder_changed {
                                self.publish_addresses([acting.me.clone()]);
                            }
                        }
                        outcome
                    }
                    Err(error) => Err(error),
                },
                Err(error) => Err(api::Error::new("invalid_request", error.to_string())),
            };
            let outcome = if self.flush() {
                outcome
            } else {
                Err(api::Error::new(
                    "internal",
                    "the journal cannot be written; the daemon is stopping",
                ))
            };
            let response = match outcome {
                Ok(value) => Response {
                    ok: true,
                    result: Some(value),
                    error: None,
                },
                Err(error) => Response {
                    ok: false,
                    result: None,
                    error: Some(error),
                },
            };
            let mut bytes = serde_json::to_vec(&response).expect("response serializes");
            bytes.push(b'\n');
            if stop {
                // Shutdown cancels connection tasks after the stop response.
                let _ = tokio::time::timeout(STOP_REPLY_WAIT, writer.write_all(&bytes)).await;
                self.stop.notify_one();
                break;
            }
            if writer.write_all(&bytes).await.is_err() {
                break;
            }
        }
    }
}
