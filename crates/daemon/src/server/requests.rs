//! The local socket boundary and exhaustive dispatch to request handlers.

use std::sync::Arc;

use airc_proto::ChannelId;
use serde_json::{Value, json};

use super::{Answer, Core, Request, Shared, api, kind_out, result, text};

/// The authority a request needs at the local API boundary.
pub(super) enum RequestScope<'a> {
    Daemon,
    DaemonChannel(&'a mut String),
    Identity,
    Channel(&'a mut String),
    Forward {
        channel: &'a mut String,
        from: &'a mut String,
    },
}

/// How the local API boundary treats one request.
pub(super) struct RequestClass<'a> {
    /// The authority the request needs, with its channel arguments.
    pub scope: RequestScope<'a>,
    /// Whether a successful request changes what clients read without
    /// storing an entry, so that the change counter advances.
    pub changes_local_state: bool,
}

/// The one classification of requests. Listing every operation here
/// requires a new request to choose its scope and whether it changes local
/// state before dispatch.
pub(super) fn classify(request: &mut Request) -> RequestClass<'_> {
    use RequestScope::{Channel, Daemon, DaemonChannel, Identity};
    let (scope, changes_local_state) = match request {
        Request::IdentityRotationProof { channel, .. }
        | Request::ChannelInvite { channel, .. }
        | Request::ChannelGrant { channel, .. }
        | Request::ChannelChangeMemberRole { channel, .. }
        | Request::ChannelRotate { channel, .. }
        | Request::ChannelRevoke { channel, .. }
        | Request::MailboxSet { channel, .. }
        | Request::SubCreate { channel, .. }
        | Request::SubRenew { channel, .. } => (DaemonChannel(channel), false),
        Request::ChannelRetain { channel, .. } => (DaemonChannel(channel), true),
        Request::HistoryExport { channel, .. }
        | Request::MigrationPolicy { channel, .. }
        | Request::MigrationPropose { channel, .. } => (DaemonChannel(channel), false),
        Request::MigrationCheck { .. }
        | Request::MigrationCertify { .. }
        | Request::HistoryExportPart { .. } => (Daemon, false),
        Request::MigrationUnlock { channel, .. } => (DaemonChannel(channel), true),
        Request::MigrationActivation { .. } => (Daemon, false),
        Request::MigrationActivate { .. } => (Daemon, true),
        Request::Changes { .. }
        | Request::Stop
        | Request::SubBind { .. }
        | Request::PeerList
        | Request::PeerDiscover { .. }
        | Request::PeerLookup { .. }
        | Request::PeerAuthShow
        | Request::ChannelCreate { .. }
        | Request::MessageDm { .. }
        | Request::ProfileGet => (Daemon, false),
        Request::IdentityReload
        | Request::IdentityAdopt { .. }
        | Request::PeerAdd { .. }
        | Request::PeerPin { .. }
        | Request::PeerUnpin { .. }
        | Request::PeerAuthRotate
        | Request::ChannelJoin { .. }
        | Request::ChannelMigrate { .. }
        | Request::HistoryImport { .. }
        | Request::HistoryImportPart { .. }
        | Request::OwnerSubmit { .. }
        | Request::MigrationApprove { .. }
        | Request::MigrationPin { .. }
        | Request::ChannelDirect { .. }
        | Request::ProfileSet { .. }
        | Request::ProfileStatus { .. }
        | Request::SigningRelease { .. } => (Daemon, true),

        // These handlers use only the acting identity and its channel view.
        Request::Status
        | Request::ChannelList
        | Request::MessageSearch { .. }
        | Request::MessageWait { .. }
        | Request::MessageMentions { .. }
        | Request::ActivityList { .. }
        | Request::MessageLater { .. }
        | Request::ParticipantGet { .. }
        | Request::OwnerShow { .. }
        | Request::SubList => (Identity, false),
        Request::ActivityRead { .. } => (Identity, true),

        Request::MessageForward { channel, from, .. } => {
            (RequestScope::Forward { channel, from }, false)
        }
        Request::ChannelMembers { channel }
        | Request::ChannelRequestKeys { channel }
        | Request::ChannelLeave { channel, .. }
        | Request::ChannelRetention { channel }
        | Request::SubchannelCreate { channel, .. }
        | Request::SubchannelList { channel }
        | Request::SubchannelRename { channel, .. }
        | Request::SubchannelDescribe { channel, .. }
        | Request::SubchannelArchive { channel, .. }
        | Request::ChannelForge { channel, .. }
        | Request::SubchannelSubscriptions { channel }
        | Request::MessageSend { channel, .. }
        | Request::MessagePending { channel }
        | Request::MessageResend { channel, .. }
        | Request::MigrationStatus { channel }
        | Request::MessageAttach { channel, .. }
        | Request::AttachmentGet { channel, .. }
        | Request::MessageFetch { channel, .. }
        | Request::MessageRead { channel, .. }
        | Request::MessageHistory { channel, .. }
        | Request::MessageTimeline { channel, .. }
        | Request::MessageThread { channel, .. }
        | Request::MessageReact { channel, .. }
        | Request::MessageEdit { channel, .. }
        | Request::MessageRetract { channel, .. }
        | Request::MessageRevisions { channel, .. }
        | Request::ChannelPolicy { channel }
        | Request::ChannelPolicySet { channel, .. }
        | Request::MessageAt { channel, .. }
        | Request::MessageContext { channel, .. }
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
        | Request::CardGet { channel, .. }
        | Request::AvatarGet { channel, .. }
        | Request::StatusSet { channel, .. }
        | Request::StatusList { channel }
        | Request::VoteDeclare { channel, .. }
        | Request::VoteCast { channel, .. }
        | Request::QuorumDeclare { channel, .. }
        | Request::QuorumList { channel }
        | Request::VoteList { channel }
        | Request::QuorumAcquire { channel, .. }
        | Request::QuorumRenew { channel, .. }
        | Request::QuorumRelease { channel, .. }
        | Request::QuorumPropose { channel, .. }
        | Request::QuorumAck { channel, .. } => (Channel(channel), false),
        Request::SubchannelSubscribe { channel, .. }
        | Request::MessageWatch { channel, .. }
        | Request::MessageMentionRead { channel, .. }
        | Request::MessageAck { channel, .. }
        | Request::MessageUnread { channel, .. }
        | Request::MessageSave { channel, .. } => (Channel(channel), true),
    };
    RequestClass {
        scope,
        changes_local_state,
    }
}

impl Shared {
    fn authorize_request(&self, request: &mut Request) -> Result<(), api::Error> {
        let scope = classify(request).scope;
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

    pub(super) fn status_with(&self, core: &mut Core) -> Result<Value, api::Error> {
        let me = &self.me;
        let addr = self.transport.addr();
        let sub = self.sub_out(core, me);
        let name = core.token_name(me, &self.main);
        let identity = self.acting(core)?;
        let contact = text::named_contact(
            &identity.public,
            &identity.kem,
            &identity.chain,
            name.as_ref(),
        );
        let (connected, channels, version_notices, suite_notices) = if let Some(sub) = &sub {
            (0, usize::from(sub.member), Vec::new(), Vec::new())
        } else {
            let notices = super::peers::version_notices(core)
                .map(|(_, notice)| notice)
                .collect();
            (
                self.transport.connected().len(),
                core.node.channels().count(),
                notices,
                super::peers::suite_notices(core).collect(),
            )
        };
        result(api::Status {
            api_version: api::API_VERSION,
            pid: std::process::id(),
            endpoint: text::peer(&addr.peer),
            identity: text::identity(me),
            owner: text::identity(&identity.owner),
            kind: kind_out(identity.kind),
            contact,
            unnamed_contact: name
                .as_ref()
                .map(|_| text::contact(&identity.public, &identity.kem, &identity.chain)),
            name: name.as_ref().map(|name| name.name.clone()),
            name_source: name.as_ref().map(|_| api::NameSource::Card),
            addr: text::peer_addr(&addr),
            relays: addr.relays,
            connected,
            channels,
            release: Some(api::PeerRelease::local()),
            version_notices,
            suite_notices,
            restart_needed: self.restart_needed.borrow().clone(),
            signing_hold: sub
                .is_none()
                .then(|| signing_hold_out(&core.node))
                .flatten(),
            local_connections: sub.is_none().then(|| {
                let limit = super::connection::MAX_LOCAL_CONNECTIONS;
                api::LocalConnections {
                    open: limit - self.local_connections.available_permits(),
                    limit,
                }
            }),
            sub,
        })
    }

    /// Releases the signing hold for one channel or as a whole.
    fn release_signing(&self, given: Option<String>) -> Result<Value, api::Error> {
        let channel = match given {
            Some(mut given) => {
                self.resolve_channel(&mut given)?;
                Some(super::channel(&given)?)
            }
            None => None,
        };
        let mut core = self.core();
        let released = core.node.release_signing(channel.as_ref());
        core.signing_released.extend(released.iter().cloned());
        result(api::SigningRelease {
            released: released.iter().map(held_out).collect(),
            ended: core.node.signing_hold().is_none(),
        })
    }

    pub(super) async fn handle(
        self: &Arc<Self>,
        mut request: Request,
    ) -> Result<Answer, api::Error> {
        self.authorize_request(&mut request)?;
        match request {
            request @ (Request::MessageRead { .. }
            | Request::MessageHistory { .. }
            | Request::MessageTimeline { .. }) => self.handle_page(request).await,
            request => self.handle_value(request).await.map(Answer::Value),
        }
    }

    async fn handle_value(self: &Arc<Self>, request: Request) -> Result<Value, api::Error> {
        match request {
            request @ (Request::SubCreate { .. } | Request::SubRenew { .. } | Request::SubList) => {
                self.handle_sub(request)
            }
            request @ (Request::IdentityRotationProof { .. } | Request::ChannelRotate { .. }) => {
                self.handle_rotation(request)
            }
            request @ (Request::IdentityReload | Request::IdentityAdopt { .. }) => {
                self.handle_identity(request)
            }
            Request::Status => self.status(),
            Request::Stop => Ok(json!({})),
            Request::SigningRelease { channel } => self.release_signing(channel),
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
            | Request::PeerLookup { .. }
            | Request::PeerPin { .. }
            | Request::PeerUnpin { .. }
            | Request::PeerAuthShow
            | Request::PeerAuthRotate) => self.handle_peer(request).await,
            request @ (Request::ChannelCreate { .. }
            | Request::ChannelInvite { .. }
            | Request::ChannelJoin { .. }
            | Request::ChannelMigrate { .. }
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
            | Request::ChannelRetain { .. }
            | Request::HistoryExport { .. }
            | Request::HistoryExportPart { .. }
            | Request::HistoryImport { .. }
            | Request::HistoryImportPart { .. }) => self.handle_channel(request),
            request @ (Request::OwnerSubmit { .. } | Request::OwnerShow { .. }) => {
                self.handle_owner(request)
            }
            request @ (Request::MigrationPolicy { .. }
            | Request::MigrationApprove { .. }
            | Request::MigrationPin { .. }
            | Request::MigrationPropose { .. }
            | Request::MigrationCheck { .. }
            | Request::MigrationUnlock { .. }
            | Request::MigrationActivation { .. }
            | Request::MigrationActivate { .. }
            | Request::MigrationCertify { .. }
            | Request::MigrationStatus { .. }) => self.handle_migration(request),
            request @ (Request::SubchannelCreate { .. }
            | Request::SubchannelList { .. }
            | Request::SubchannelRename { .. }
            | Request::SubchannelDescribe { .. }
            | Request::SubchannelArchive { .. }
            | Request::ChannelForge { .. }
            | Request::SubchannelSubscribe { .. }
            | Request::SubchannelSubscriptions { .. }) => self.handle_subchannel(request),
            request @ (Request::MessageAttach { .. } | Request::AttachmentGet { .. }) => {
                self.handle_attachment(request).await
            }
            request @ (Request::MessageSend { .. }
            | Request::MessageForward { .. }
            | Request::MessageDm { .. }
            | Request::MessagePending { .. }
            | Request::MessageResend { .. }
            | Request::MessageFetch { .. }
            | Request::MessageThread { .. }
            | Request::MessageWatch { .. }
            | Request::MessageSave { .. }
            | Request::MessageLater { .. }
            | Request::MessageReact { .. }
            | Request::MessageEdit { .. }
            | Request::MessageRetract { .. }
            | Request::MessageRevisions { .. }
            | Request::ChannelPolicy { .. }
            | Request::ChannelPolicySet { .. }
            | Request::MessageSearch { .. }
            | Request::MessageAt { .. }
            | Request::MessageContext { .. }
            | Request::MessageMentions { .. }
            | Request::MessageMentionRead { .. }
            | Request::MessageWait { .. }
            | Request::MessageAck { .. }
            | Request::MessageUnread { .. }) => self.handle_message(request).await,
            Request::MessageRead { .. }
            | Request::MessageHistory { .. }
            | Request::MessageTimeline { .. } => unreachable!("answered by handle_page"),
            request @ (Request::TaskRequest { .. }
            | Request::TaskProgress { .. }
            | Request::TaskResult { .. }
            | Request::TaskCancel { .. }
            | Request::TaskList { .. }) => self.handle_task(request),
            request @ (Request::VoteDeclare { .. }
            | Request::VoteCast { .. }
            | Request::QuorumDeclare { .. }
            | Request::QuorumList { .. }
            | Request::VoteList { .. }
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
            | Request::CardGet { .. }
            | Request::AvatarGet { .. }
            | Request::ParticipantGet { .. }
            | Request::StatusSet { .. }
            | Request::StatusList { .. }
            | Request::ProfileGet
            | Request::ProfileSet { .. }
            | Request::ProfileStatus { .. }) => self.handle_profile(request),
        }
    }
}

/// An identity and a channel as the local API reports them.
fn held_out((identity, channel): &(airc_crypto::PublicKey, ChannelId)) -> api::HeldStream {
    api::HeldStream {
        identity: text::identity(identity),
        channel: text::channel(channel),
    }
}

/// The signing hold in effect, if any, as the local API reports it.
fn signing_hold_out(node: &airc_node::Node) -> Option<api::SigningHold> {
    let hold = node.signing_hold()?;
    Some(api::SigningHold {
        reason: hold.reason.as_str().to_owned(),
        since_ms: hold.since_ms,
        held: node.held_streams().iter().map(held_out).collect(),
    })
}
