//! The local socket boundary and exhaustive dispatch to request handlers.

use std::sync::Arc;

use airc_proto::ChannelId;
use serde_json::{Value, json};

use super::{Answer, Core, Request, Shared, api, kind_out, result, text};

/// The authority a request needs at the local API boundary.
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

/// How the local API boundary treats one request.
struct RequestClass<'a> {
    /// The authority the request needs, with its channel arguments.
    scope: RequestScope<'a>,
    /// Which readers a successful request wakes without storing an entry.
    wake: Wake,
}

enum Wake {
    None,
    Readers,
    Addressed,
}

/// Generates `classify` and `Shared::route` from one row per request: its
/// variant with the channel arguments its scope checks, its scope, the
/// readers a successful request wakes, and its handler.
/// Listing every request requires a new one to choose its authority,
/// whether it changes local state, and its handler.
macro_rules! requests {
    ($($variant:ident $({ $($field:ident),+ })? => [$scope:expr $(, $local:ident)?]
        $handler:ident $(.$wait:tt)?;)+) => {
        /// The one classification of requests.
        fn classify(request: &mut Request) -> RequestClass<'_> {
            use RequestScope::{Channel, Daemon, DaemonChannel, Forward, Identity};
            let (scope, wake) = match request {
                $(Request::$variant { $($($field,)+)? .. } => {
                    ($scope, requests!(@wake $($local)?))
                })+
            };
            RequestClass { scope, wake }
        }

        impl Shared {
            /// Answers an authorized request with its handler.
            async fn route(self: &Arc<Self>, request: Request) -> Result<Answer, api::Error> {
                match request {
                    $(request @ Request::$variant { .. } => {
                        self.$handler(request)$(.$wait)?.map(Answer::from)
                    })+
                }
            }
        }
    };
    (@wake) => { Wake::None };
    (@wake local) => { Wake::Readers };
    (@wake addressed) => { Wake::Addressed };
}

// `Identity` requests use only the acting identity and its channel view.
requests! {
    WebIssue => [Daemon, local] handle_web;
    WebRevoke => [Daemon, local] handle_web;
    WebOffer { channel } => [DaemonChannel(channel), local] handle_web;
    WebWithdraw { channel } => [DaemonChannel(channel), local] handle_web;
    WebList => [Daemon] handle_web;
    SubCreate { channel } => [DaemonChannel(channel)] handle_sub;
    SubRenew { channel } => [DaemonChannel(channel)] handle_sub;
    SubList => [Identity] handle_sub;

    IdentityRotationProof { channel } => [DaemonChannel(channel)] handle_rotation;
    ChannelRotate { channel } => [DaemonChannel(channel)] handle_rotation;

    IdentityReload => [Daemon, local] handle_identity;
    IdentityAdopt => [Daemon, local] handle_identity;

    Status => [Identity] handle_daemon.await;
    DaemonActivity => [Daemon] handle_daemon.await;
    Stop => [Daemon] handle_daemon.await;
    DaemonBackup => [Daemon] handle_daemon.await;
    SigningRelease => [Daemon, local] handle_daemon.await;
    SubBind => [Daemon] handle_daemon.await;
    Changes => [Daemon] handle_daemon.await;

    ActivityList => [Identity] handle_activity;
    ActivityRead => [Identity, local] handle_activity;

    PeerAdd => [Daemon, local] handle_peer.await;
    PeerList => [Daemon] handle_peer.await;
    PeerDiscover => [Daemon] handle_peer.await;
    PeerLookup => [Daemon] handle_peer.await;
    PeerPin => [Daemon, local] handle_peer.await;
    PeerUnpin => [Daemon, local] handle_peer.await;
    PeerAuthShow => [Daemon] handle_peer.await;
    PeerAuthRotate => [Daemon, local] handle_peer.await;

    ChannelCreate => [Daemon] handle_channel;
    ChannelInvite { channel } => [DaemonChannel(channel)] handle_channel;
    ChannelJoin => [Daemon, local] handle_join.await;
    ChannelJoinStage => [Daemon] handle_join_approval;
    ChannelJoinApproved => [Daemon, local] handle_join_approval;
    ChannelInviteCompact { channel } => [DaemonChannel(channel), local] handle_compact.await;
    IntroductionStart => [Daemon, local] handle_introduction;
    IntroductionActivity => [Daemon] handle_introduction;
    IntroductionEvidence => [Daemon] handle_introduction;
    IntroductionPermit => [Daemon] handle_introduction;
    IntroductionPrivate => [Daemon, local] handle_private_introduction.await;
    IntroductionSuppress => [Daemon, local] handle_introduction;
    IntroductionRequests => [Daemon] handle_introduction;
    IntroductionAccept => [Daemon, local] handle_introduction;
    IntroductionDecline => [Daemon, local] handle_introduction;
    IntroductionDismiss => [Daemon, local] handle_introduction;
    IntroductionBlock => [Daemon, local] handle_introduction;
    ContactIntroduced => [Daemon] handle_daemon.await;
    ContactIssue => [Daemon, local] handle_compact.await;
    ContactResolve => [Daemon, local] handle_compact.await;
    ContactStage => [Daemon, local] handle_compact.await;
    ContactResolveReference => [Daemon, local] handle_compact.await;
    ContactWithdraw => [Daemon, local] handle_compact.await;
    ChannelJoinResume => [Daemon, local] handle_compact.await;
    ChannelJoinCancel => [Daemon, local] handle_compact.await;
    ChannelMigrate => [Daemon, local] handle_channel;
    ChannelList => [Identity] handle_channel;
    ChannelDirect => [Daemon, local] handle_channel;
    ChannelMembers { channel } => [Channel(channel)] handle_channel;
    ChannelGrant { channel } => [DaemonChannel(channel)] handle_channel;
    ChannelChangeMemberRole { channel } => [DaemonChannel(channel)] handle_channel;
    ChannelRevoke { channel } => [DaemonChannel(channel)] handle_channel;
    ChannelRequestKeys { channel } => [Channel(channel)] handle_channel;
    ChannelLeave { channel } => [Channel(channel), addressed] handle_channel;
    MailboxSet { channel } => [DaemonChannel(channel)] handle_channel;
    MailboxRegister { channel } => [DaemonChannel(channel)] handle_mailboxes;
    MailboxList => [Daemon] handle_mailboxes;
    MailboxRetry { channel } => [DaemonChannel(channel)] handle_mailboxes;
    ChannelRevokePlan => [Daemon] handle_mailboxes;
    ChannelRevokeBatch => [Daemon] handle_mailboxes;
    ChannelRetention { channel } => [Channel(channel)] handle_channel;
    ChannelRetain { channel } => [DaemonChannel(channel), local] handle_channel;
    HistoryExport { channel } => [DaemonChannel(channel)] handle_channel;
    HistoryExportPart => [Daemon] handle_channel;
    HistoryImport => [Daemon, local] handle_channel;
    HistoryImportPart => [Daemon, local] handle_channel;

    OwnerSubmit => [Daemon, local] handle_owner;
    OwnerShow => [Identity] handle_owner;

    MigrationPolicy { channel } => [DaemonChannel(channel)] handle_migration;
    MigrationApprove => [Daemon, local] handle_migration;
    MigrationPin => [Daemon, local] handle_migration;
    MigrationPropose { channel } => [DaemonChannel(channel)] handle_migration;
    MigrationCheck => [Daemon] handle_migration;
    MigrationUnlock { channel } => [DaemonChannel(channel), local] handle_migration;
    MigrationActivation => [Daemon] handle_migration;
    MigrationActivate => [Daemon, local] handle_migration;
    MigrationCertify => [Daemon] handle_migration;
    MigrationStatus { channel } => [Channel(channel)] handle_migration;

    ChannelArchivePreview { channel } => [DaemonChannel(channel)] handle_lifecycle.await;
    ChannelDeletePrepare { channel } => [DaemonChannel(channel)] handle_lifecycle.await;
    ChannelLifecycleStatus { channel } => [DaemonChannel(channel)] handle_lifecycle.await;
    ChannelLifecycleSubmit { channel } => [DaemonChannel(channel), local] handle_lifecycle.await;

    SubchannelCreate { channel } => [Channel(channel)] handle_subchannel;
    SubchannelList { channel } => [Channel(channel)] handle_subchannel;
    SubchannelRename { channel } => [Channel(channel)] handle_subchannel;
    SubchannelDescribe { channel } => [Channel(channel)] handle_subchannel;
    SubchannelArchive { channel } => [Channel(channel)] handle_subchannel;
    ChannelForge { channel } => [Channel(channel)] handle_subchannel;
    ChannelGuide { channel } => [Channel(channel)] handle_subchannel;
    ChannelGuideSet { channel } => [Channel(channel)] handle_subchannel;
    SubchannelSubscribe { channel } => [Channel(channel), local] handle_subchannel;
    SubchannelSubscriptions { channel } => [Channel(channel)] handle_subchannel;

    MessageAttach { channel } => [Channel(channel)] handle_attachment.await;
    AttachmentGet { channel } => [Channel(channel)] handle_attachment.await;

    MessageSend { channel } => [Channel(channel)] handle_message.await;
    IgnoreSet => [Identity, local] handle_ignore;
    IgnoreList => [Identity] handle_ignore;
    MuteSet { channel } => [Channel(channel)] handle_mute;
    MuteList => [Identity] handle_mute;
    MessageForward { channel, from } => [Forward { channel, from }] handle_message.await;
    MessageDm => [Daemon] handle_message.await;
    MessagePending { channel } => [Channel(channel)] handle_message.await;
    MessageResend { channel } => [Channel(channel)] handle_message.await;
    MessageFetch { channel } => [Channel(channel)] handle_message.await;
    MessageThread { channel } => [Channel(channel)] handle_message.await;
    MessageWatch { channel } => [Channel(channel), local] handle_message.await;
    MessageSave { channel } => [Channel(channel), addressed] handle_message.await;
    MessageLater => [Identity] handle_message.await;
    MessageReact { channel } => [Channel(channel)] handle_message.await;
    MessageEdit { channel } => [Channel(channel)] handle_message.await;
    MessageRetract { channel } => [Channel(channel)] handle_message.await;
    MessageRevisions { channel } => [Channel(channel)] handle_message.await;
    ChannelPolicy { channel } => [Channel(channel)] handle_message.await;
    ChannelPolicySet { channel } => [Channel(channel)] handle_message.await;
    MessageSearch => [Identity] handle_message.await;
    MessageAt { channel } => [Channel(channel)] handle_message.await;
    MessageContext { channel } => [Channel(channel)] handle_message.await;
    MessageMentions => [Identity] handle_message.await;
    MessageMentionRead { channel } => [Channel(channel), local] handle_message.await;
    MessageWait => [Identity] handle_message.await;
    InboxRead => [Identity] handle_inbox.await;
    InboxArrival { channel } => [Channel(channel)] handle_inbox.await;
    InboxWait => [Identity] handle_inbox.await;
    MessageAck { channel } => [Channel(channel), local] handle_message.await;
    MessageUnread { channel } => [Channel(channel), local] handle_message.await;

    MessageRead { channel } => [Channel(channel)] handle_page.await;
    MessageHistory { channel } => [Channel(channel)] handle_page.await;
    MessageTimeline { channel } => [Channel(channel)] handle_page.await;

    TaskRequest { channel } => [Channel(channel)] handle_task;
    TaskProgress { channel } => [Channel(channel)] handle_task;
    TaskResult { channel } => [Channel(channel)] handle_task;
    TaskCancel { channel } => [Channel(channel)] handle_task;
    TaskList { channel } => [Channel(channel)] handle_task;

    VoteDeclare { channel } => [Channel(channel)] handle_quorum;
    VoteCast { channel } => [Channel(channel)] handle_quorum;
    VoteCastInEpoch { channel } => [Channel(channel)] handle_quorum;
    QuorumDeclare { channel } => [Channel(channel)] handle_quorum;
    QuorumList { channel } => [Channel(channel)] handle_quorum;
    VoteList { channel } => [Channel(channel)] handle_quorum;
    QuorumAcquire { channel } => [Channel(channel)] handle_quorum;
    QuorumRenew { channel } => [Channel(channel)] handle_quorum;
    QuorumRelease { channel } => [Channel(channel)] handle_quorum;
    QuorumPropose { channel } => [Channel(channel)] handle_quorum;
    QuorumAck { channel } => [Channel(channel)] handle_quorum;

    ContractDeclare { channel } => [Channel(channel)] handle_lease;
    ContractList { channel } => [Channel(channel)] handle_lease;
    LeaseRequest { channel } => [Channel(channel)] handle_lease;
    LeaseRenew { channel } => [Channel(channel)] handle_lease;
    LeaseRelease { channel } => [Channel(channel)] handle_lease;

    CardSet { channel } => [Channel(channel)] handle_profile;
    CardList { channel } => [Channel(channel)] handle_profile;
    CardGet { channel } => [Channel(channel)] handle_profile;
    AvatarGet { channel } => [Channel(channel)] handle_profile;
    ParticipantGet => [Identity] handle_profile;
    StatusSet { channel } => [Channel(channel)] handle_profile;
    StatusList { channel } => [Channel(channel)] handle_profile;
    ProfileGet => [Daemon] handle_profile;
    ProfileSet => [Daemon, local] handle_profile;
    ProfileStatus => [Daemon, local] handle_profile;
}

impl Shared {
    fn authorize_request(&self, scope: RequestScope<'_>) -> Result<(), api::Error> {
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
            private_dm_references: true,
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

    /// Copies the journal and managed files while holding the same lock used
    /// for lifecycle commitments, imports, and reclamation.
    async fn backup_to(self: &Arc<Self>, to: std::path::PathBuf) -> Result<Value, api::Error> {
        let shared = Arc::clone(self);
        tokio::task::spawn_blocking(move || {
            let mut core = shared.core();
            if core.journal_failed {
                return Err(super::journal_failed());
            }
            let deleted = core.node.deleted_channels().cloned().collect();
            let closed: std::collections::BTreeSet<_> =
                core.node.closed_channels().cloned().collect();
            let pending = core.node.has_retired_history()
                || core.journal.history_purge_pending()
                || !core.reclaimed_history.is_superset(&deleted)
                || core
                    .compact
                    .has_closed_residue(|channel| closed.contains(channel));
            crate::backup::check_purge(&shared.paths, pending, &deleted, &closed).map_err(
                |error| {
                    // A restored file can invalidate a previously successful sweep.
                    if !pending && matches!(error, crate::BackupError::PurgePending) {
                        core.reclaimed_history.clear();
                    }
                    error.api()
                },
            )?;
            // A request can write saved state before its queued journal records
            // are committed by the request loop.
            if !core.node.pending_records().is_empty() {
                return Err(api::Error::retryable(
                    "backup_pending",
                    "another local update is waiting for the journal",
                ));
            }
            let backup =
                crate::backup::copy_snapshot(&shared.paths, &to, &deleted).map_err(|error| {
                    if matches!(error, crate::BackupError::PurgePending) {
                        core.reclaimed_history.clear();
                    }
                    error.api()
                })?;
            result(api::Backup {
                dir: backup.dir.display().to_string(),
                files: backup.files,
                journal_version: backup.journal_version,
            })
        })
        .await
        .map_err(api::Error::internal)?
    }

    /// Answers the requests about the daemon itself.
    async fn handle_daemon(self: &Arc<Self>, request: Request) -> Result<Value, api::Error> {
        match request {
            Request::ContactIntroduced => {
                let core = self.core();
                let key = core
                    .node
                    .private_contact_selector(&self.main)
                    .map_err(super::node_error)?;
                let row = core
                    .journal
                    .private(&key)
                    .map_err(|_| api::Error::internal("cannot read the private contact"))?
                    .ok_or_else(|| {
                        api::Error::new("not_found", "no introduced contact for this identity")
                    })?;
                let peer = core
                    .node
                    .open_private_contact(&self.main, &row)
                    .map_err(|_| api::Error::internal("cannot verify the private contact"))?;
                // This is a saved contact, not a current transport binding.
                result(api::CompactContactResolved {
                    contact: text::contact(&peer.route.identity, &peer.kem_key, &[]),
                    identity: text::identity(&peer.route.identity),
                })
            }
            Request::Status => self.status(),
            Request::DaemonActivity { after } => {
                result(self.inspection.page(after.unwrap_or_default()))
            }
            Request::Stop => Ok(json!({})),
            Request::DaemonBackup { to } => self.backup_to(to.into_absolute_path()?).await,
            Request::SigningRelease { channel } => self.release_signing(channel),
            Request::SubBind { .. } => Err(api::Error::new(
                "invalid_request",
                "a helper can only be bound on a trusted connection",
            )),
            Request::Changes { after, wait_ms } => self.wait_changes(after, wait_ms).await,
            _ => unreachable!("request belongs to the daemon dispatcher"),
        }
    }
}

impl Shared {
    pub(super) async fn dispatch(
        self: &Arc<Self>,
        mut request: Request,
    ) -> Result<Answer, api::Error> {
        // Requests that do not wait for an entry go before the next datagram.
        // The guard ends before change notifications and the socket write.
        let dispatching = (!waits_for_change(&request)).then(|| self.precedence.dispatching());
        let RequestClass { scope, wake } = classify(&mut request);
        let outcome = match self.authorize_request(scope) {
            Ok(()) => self.route(request).await,
            Err(error) => Err(error),
        };
        drop(dispatching);
        if outcome.is_ok() {
            match wake {
                Wake::None => {}
                Wake::Readers => self.touch(),
                Wake::Addressed => {
                    self.touch();
                    self.publish_addresses([self.me.clone()]);
                }
            }
        }
        outcome
    }
}

/// Whether the daemon may hold this request until its state changes.
pub(super) fn waits_for_change(request: &Request) -> bool {
    request.waits() || matches!(request, Request::Changes { wait_ms, .. } if *wait_ms > 0)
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
