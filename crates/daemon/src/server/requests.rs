//! The local socket boundary and exhaustive dispatch to request handlers.

use std::sync::Arc;

use airc_proto::ChannelId;
use serde_json::{Value, json};

use super::{Core, Request, Shared, api, identity, kind_out, now, result, text};

/// The authority a request needs at the local API boundary. Listing every
/// operation here requires new requests to choose a scope before dispatch.
enum RequestScope<'a> {
    Daemon,
    DaemonChannel(&'a mut String),
    Identity,
    Channel(&'a mut String),
    Forward {
        channel: &'a mut String,
        from: &'a mut String,
    },
}

fn request_scope(request: &mut Request) -> RequestScope<'_> {
    match request {
        Request::IdentityRotationProof { channel, .. }
        | Request::ChannelInvite { channel, .. }
        | Request::ChannelGrant { channel, .. }
        | Request::ChannelChangeMemberRole { channel, .. }
        | Request::ChannelRotate { channel, .. }
        | Request::ChannelRevoke { channel, .. }
        | Request::MailboxSet { channel, .. }
        | Request::ChannelRetain { channel, .. }
        | Request::SubCreate { channel, .. }
        | Request::SubRenew { channel, .. } => RequestScope::DaemonChannel(channel),
        Request::Changes { .. }
        | Request::Stop
        | Request::SubBind { .. }
        | Request::IdentityReload
        | Request::IdentityAdopt { .. }
        | Request::PeerAdd { .. }
        | Request::PeerList
        | Request::PeerDiscover { .. }
        | Request::PeerLookup { .. }
        | Request::ChannelCreate { .. }
        | Request::ChannelJoin { .. }
        | Request::ChannelDirect { .. }
        | Request::MessageDm { .. }
        | Request::ProfileGet
        | Request::ProfileSet { .. }
        | Request::ProfileStatus { .. } => RequestScope::Daemon,

        // These handlers use only the acting identity and its channel view.
        Request::Status
        | Request::ChannelList
        | Request::MessageSearch { .. }
        | Request::MessageWait { .. }
        | Request::MessageMentions { .. }
        | Request::ActivityList { .. }
        | Request::ActivityRead { .. }
        | Request::MessageLater { .. }
        | Request::SubList => RequestScope::Identity,

        Request::MessageForward { channel, from, .. } => RequestScope::Forward { channel, from },
        Request::ChannelMembers { channel }
        | Request::ChannelRequestKeys { channel }
        | Request::ChannelLeave { channel, .. }
        | Request::ChannelRetention { channel }
        | Request::SubchannelCreate { channel, .. }
        | Request::SubchannelList { channel }
        | Request::SubchannelRename { channel, .. }
        | Request::SubchannelDescribe { channel, .. }
        | Request::SubchannelArchive { channel, .. }
        | Request::SubchannelSubscribe { channel, .. }
        | Request::SubchannelSubscriptions { channel }
        | Request::MessageSend { channel, .. }
        | Request::MessageAttach { channel, .. }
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
        | Request::MessageSave { channel, .. } => RequestScope::Channel(channel),
    }
}

impl Shared {
    fn authorize_request(&self, request: &mut Request) -> Result<(), api::Error> {
        let scope = request_scope(request);
        if self.me == self.main {
            return match scope {
                RequestScope::Daemon | RequestScope::Identity => Ok(()),
                RequestScope::DaemonChannel(channel)
                | RequestScope::Channel(channel)
                | RequestScope::Forward { channel, .. } => self.resolve_channel(channel),
            };
        }

        let mut core = self.core();
        let allowed = self.held_sub(&core)?.channel.clone();
        match scope {
            RequestScope::Daemon | RequestScope::DaemonChannel(_) => Err(api::Error::new(
                "sub_identity",
                "a sub-identity cannot make this request",
            )),
            RequestScope::Identity => Ok(()),
            RequestScope::Channel(channel) => self.require_channel(&mut core, &allowed, channel),
            RequestScope::Forward { channel, from } => {
                self.require_channel(&mut core, &allowed, channel)?;
                self.require_channel(&mut core, &allowed, from)
            }
        }
    }

    /// Resolves a helper's arguments within its own channel. Refusing an
    /// argument without searching other channels keeps their names private.
    fn require_channel(
        &self,
        core: &mut Core,
        allowed: &ChannelId,
        given: &mut String,
    ) -> Result<(), api::Error> {
        let matches = if given.starts_with("ch:") {
            super::channel(given)? == *allowed
        } else {
            self.channel_name(core, allowed).as_deref() == Some(given.as_str())
        };
        if !matches {
            return Err(api::Error::new(
                "unknown_channel",
                "no channel in this identity's scope matches the argument",
            ));
        }
        *given = text::channel(allowed);
        Ok(())
    }

    /// Replaces a tracked name with a token. Main-identity callers can
    /// track several channels with a name another participant chose.
    fn resolve_channel(&self, given: &mut String) -> Result<(), api::Error> {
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
        self.status_with(&mut self.core())
    }

    fn status_with(&self, core: &mut Core) -> Result<Value, api::Error> {
        let me = &self.me;
        let addr = self.transport.addr();
        let sub = self.sub_out(core, me);
        let identity = self.acting(core)?;
        let (connected, channels, version_notices) = if let Some(sub) = &sub {
            (0, usize::from(sub.member), Vec::new())
        } else {
            let notices = core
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
            (
                self.transport.connected().len(),
                core.node.channels().count(),
                notices,
            )
        };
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
            connected,
            channels,
            version_notices,
            sub,
        })
    }

    pub(super) async fn handle(
        self: &Arc<Self>,
        mut request: Request,
    ) -> Result<Value, api::Error> {
        self.authorize_request(&mut request)?;
        let me = &self.me;
        match request {
            request @ (Request::SubCreate { .. } | Request::SubRenew { .. } | Request::SubList) => {
                self.handle_sub(request)
            }
            request @ (Request::IdentityRotationProof { .. } | Request::ChannelRotate { .. }) => {
                self.handle_rotation(request)
            }
            Request::IdentityReload | Request::IdentityAdopt { .. } => {
                let status = {
                    let mut core = self.core();
                    let at = now();
                    match request {
                        Request::IdentityReload => {
                            let identity = identity::load(&self.paths, at)?;
                            core.node.set_delegation(me, &identity.chain, at)?;
                            core.identity = identity;
                        }
                        Request::IdentityAdopt { delegation } => {
                            let chain = text::parse_delegation(&delegation)
                                .ok_or_else(|| api::Error::argument("delegation"))?;
                            let principal = core
                                .node
                                .verify_current_delegation(&chain, me, None, at)
                                .map_err(|error| {
                                    api::Error::new("delegation", error.to_string())
                                })?;
                            crate::state::replace(
                                &self.paths.delegation(),
                                text::delegation(&chain).as_bytes(),
                            )?;
                            // This identity and its current histories still apply under the lock.
                            core.node.set_delegation(me, &chain, at)?;
                            core.identity.chain = chain;
                            core.identity.owner = principal.owner;
                            core.identity.kind = principal.kind;
                        }
                        _ => unreachable!("identity update request"),
                    }
                    self.status_with(&mut core)?
                };
                self.invalidate_streams(|stream| stream.reader == *me);
                Ok(status)
            }
            Request::Status => self.status(),
            Request::Stop => Ok(json!({})),
            Request::SubBind { .. } => Err(api::Error::new(
                "invalid_request",
                "a helper can only be bound on a trusted connection",
            )),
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
            | Request::ChannelChangeMemberRole { .. }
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
}
