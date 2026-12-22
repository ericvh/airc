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
/// variant with the channel arguments its scope checks (`_` for none), its
/// scope, the readers a successful request wakes, and its handler. A
/// handler receives the operation's arguments, if it has any.
/// Listing every request requires a new one to choose its authority,
/// whether it changes local state, and its handler.
macro_rules! requests {
    ($($variant:ident $(($($field:tt),+))? => [$scope:expr $(, $local:ident)?]
        $handler:ident $(.$wait:tt)?;)+) => {
        /// The one classification of requests.
        fn classify(request: &mut Request) -> RequestClass<'_> {
            use RequestScope::{Channel, Daemon, DaemonChannel, Forward, Identity};
            let (scope, wake) = match request {
                $(Request::$variant $((requests!(@fields $variant $($field),+)))? => {
                    ($scope, requests!(@wake $($local)?))
                })+
            };
            RequestClass { scope, wake }
        }

        impl Shared {
            /// Answers an authorized request with its handler.
            async fn route(self: &Arc<Self>, request: Request) -> Result<Answer, api::Error> {
                match request {
                    $(Request::$variant $((requests!(@bind op $($field),+)))? => {
                        self.$handler($(requests!(@bind op $($field),+))?)$(.$wait)?
                            .map(Answer::from)
                    })+
                }
            }
        }
    };
    (@fields $variant:ident _) => { api::op::$variant { .. } };
    (@fields $variant:ident $($field:ident),+) => { api::op::$variant { $($field,)+ .. } };
    (@bind $op:ident $($field:tt),+) => { $op };
    (@wake) => { Wake::None };
    (@wake local) => { Wake::Readers };
    (@wake addressed) => { Wake::Addressed };
}

// `Identity` requests use only the acting identity and its channel view.
requests! {
    WebIssue(_) => [Daemon, local] handle_web_issue;
    WebRevoke(_) => [Daemon, local] handle_web_revoke;
    WebOffer(channel) => [DaemonChannel(channel), local] handle_web_offer;
    WebWithdraw(channel) => [DaemonChannel(channel), local] handle_web_withdraw;
    WebList => [Daemon] handle_web_list;
    SubCreate(channel) => [DaemonChannel(channel)] handle_sub_create;
    SubRenew(channel) => [DaemonChannel(channel)] handle_sub_renew;
    SubList => [Identity] handle_sub_list;

    IdentityRotationProof(channel) => [DaemonChannel(channel)] handle_identity_rotation_proof;
    ChannelRotate(channel) => [DaemonChannel(channel)] handle_channel_rotate;

    IdentityReload => [Daemon, local] handle_identity_reload;
    IdentityAdopt(_) => [Daemon, local] handle_identity_adopt;

    Status => [Identity] handle_status.await;
    DaemonActivity(_) => [Daemon] handle_daemon_activity.await;
    Stop => [Daemon] handle_stop.await;
    DaemonBackup(_) => [Daemon] handle_daemon_backup.await;
    SigningRelease(_) => [Daemon, local] handle_signing_release.await;
    SubBind(_) => [Daemon] handle_sub_bind.await;
    Changes(_) => [Daemon] handle_changes.await;

    ActivityList(_) => [Identity] handle_activity_list;
    ActivityRead(_) => [Identity, local] handle_activity_read;

    PeerAdd(_) => [Daemon, local] handle_peer_add.await;
    PeerList => [Daemon] handle_peer_list.await;
    PeerDiscover(_) => [Daemon] handle_peer_discover.await;
    PeerLookup(_) => [Daemon] handle_peer_lookup.await;
    PeerPin(_) => [Daemon, local] handle_peer_pin.await;
    PeerUnpin(_) => [Daemon, local] handle_peer_unpin.await;
    PeerAuthShow => [Daemon] handle_peer_auth_show.await;
    PeerAuthRotate => [Daemon, local] handle_peer_auth_rotate.await;

    ChannelCreate(_) => [Daemon] handle_channel_create;
    ChannelInvite(channel) => [DaemonChannel(channel)] handle_channel_invite;
    ChannelJoin(_) => [Daemon, local] handle_channel_join.await;
    ChannelJoinStage(_) => [Daemon] handle_channel_join_stage;
    ChannelJoinApproved(_) => [Daemon, local] handle_channel_join_approved;
    ChannelInviteCompact(channel) => [DaemonChannel(channel), local] handle_channel_invite_compact.await;
    IntroductionStart(_) => [Daemon, local] handle_introduction_start;
    IntroductionActivity(_) => [Daemon] handle_introduction_activity;
    IntroductionEvidence(_) => [Daemon] handle_introduction_evidence;
    IntroductionPermit(_) => [Daemon] handle_introduction_permit;
    IntroductionPrivate(_) => [Daemon, local] handle_introduction_private.await;
    IntroductionSuppress(_) => [Daemon, local] handle_introduction_suppress;
    IntroductionRequests(_) => [Daemon] handle_introduction_requests;
    IntroductionAccept(_) => [Daemon, local] handle_introduction_accept;
    IntroductionDecline(_) => [Daemon, local] handle_introduction_decline;
    IntroductionDismiss(_) => [Daemon, local] handle_introduction_dismiss;
    IntroductionBlock(_) => [Daemon, local] handle_introduction_block;
    ContactIntroduced => [Daemon] handle_contact_introduced.await;
    ContactIssue(_) => [Daemon, local] handle_contact_issue.await;
    ContactResolve(_) => [Daemon, local] handle_contact_resolve.await;
    ContactStage(_) => [Daemon, local] handle_contact_stage.await;
    ContactResolveReference(_) => [Daemon, local] handle_contact_resolve_reference.await;
    ContactWithdraw(_) => [Daemon, local] handle_contact_withdraw.await;
    ChannelJoinResume(_) => [Daemon, local] handle_channel_join_resume.await;
    ChannelJoinCancel(_) => [Daemon, local] handle_channel_join_cancel.await;
    ChannelMigrate(_) => [Daemon, local] handle_channel_migrate;
    ChannelList => [Identity] handle_channel_list;
    ChannelDirect(_) => [Daemon, local] handle_channel_direct;
    ChannelMembers(channel) => [Channel(channel)] handle_channel_members;
    ChannelGrant(channel) => [DaemonChannel(channel)] handle_channel_grant;
    ChannelChangeMemberRole(channel) => [DaemonChannel(channel)] handle_channel_change_member_role;
    ChannelRevoke(channel) => [DaemonChannel(channel)] handle_channel_revoke;
    ChannelRequestKeys(channel) => [Channel(channel)] handle_channel_request_keys;
    ChannelLeave(channel) => [Channel(channel), addressed] handle_channel_leave;
    MailboxSet(channel) => [DaemonChannel(channel)] handle_mailbox_set;
    MailboxRegister(channel) => [DaemonChannel(channel)] handle_mailbox_register;
    MailboxList => [Daemon] handle_mailbox_list;
    MailboxRetry(channel) => [DaemonChannel(channel)] handle_mailbox_retry;
    PushRegister(_) => [Daemon, local] handle_push_register;
    ChannelRevokePlan(_) => [Daemon] handle_channel_revoke_plan;
    ChannelRevokeBatch(_) => [Daemon] handle_channel_revoke_batch;
    ChannelRetention(channel) => [Channel(channel)] handle_channel_retention;
    ChannelRetain(channel) => [DaemonChannel(channel), local] handle_channel_retain;
    HistoryExport(channel) => [DaemonChannel(channel)] handle_history_export;
    HistoryExportPart(_) => [Daemon] handle_history_export_part;
    HistoryImport(_) => [Daemon, local] handle_history_import;
    HistoryImportPart(_) => [Daemon, local] handle_history_import_part;

    OwnerSubmit(_) => [Daemon, local] handle_owner_submit;
    OwnerShow(_) => [Identity] handle_owner_show;

    MigrationPolicy(channel) => [DaemonChannel(channel)] handle_migration_policy;
    MigrationApprove(_) => [Daemon, local] handle_migration_approve;
    MigrationPin(_) => [Daemon, local] handle_migration_pin;
    MigrationPropose(channel) => [DaemonChannel(channel)] handle_migration_propose;
    MigrationCheck(_) => [Daemon] handle_migration_check;
    MigrationUnlock(channel) => [DaemonChannel(channel), local] handle_migration_unlock;
    MigrationActivation(_) => [Daemon] handle_migration_activation;
    MigrationActivate(_) => [Daemon, local] handle_migration_activate;
    MigrationCertify(_) => [Daemon] handle_migration_certify;
    MigrationStatus(channel) => [Channel(channel)] handle_migration_status;

    ChannelArchivePreview(channel) => [DaemonChannel(channel)] handle_channel_archive_preview.await;
    ChannelDeletePrepare(channel) => [DaemonChannel(channel)] handle_channel_delete_prepare.await;
    ChannelLifecycleStatus(channel) => [DaemonChannel(channel)] handle_channel_lifecycle_status.await;
    ChannelLifecycleSubmit(channel) => [DaemonChannel(channel), local] handle_channel_lifecycle_submit.await;

    SubchannelCreate(channel) => [Channel(channel)] handle_subchannel_create;
    SubchannelList(channel) => [Channel(channel)] handle_subchannel_list;
    SubchannelRename(channel) => [Channel(channel)] handle_subchannel_rename;
    SubchannelDescribe(channel) => [Channel(channel)] handle_subchannel_describe;
    SubchannelArchive(channel) => [Channel(channel)] handle_subchannel_archive;
    ChannelForge(channel) => [Channel(channel)] handle_channel_forge;
    ChannelGuide(channel) => [Channel(channel)] handle_channel_guide;
    ChannelGuideSet(channel) => [Channel(channel)] handle_channel_guide_set;
    SubchannelSubscribe(channel) => [Channel(channel), local] handle_subchannel_subscribe;
    SubchannelSubscriptions(channel) => [Channel(channel)] handle_subchannel_subscriptions;

    MessageAttach(channel) => [Channel(channel)] handle_message_attach.await;
    AttachmentGet(channel) => [Channel(channel)] handle_attachment_get.await;

    MessageSend(channel) => [Channel(channel)] handle_message_send.await;
    MessageSendBatch(channel) => [Channel(channel)] handle_message_send_batch.await;
    IgnoreSet(_) => [Identity, local] handle_ignore_set;
    IgnoreList => [Identity] handle_ignore_list;
    MuteSet(channel) => [Channel(channel)] handle_mute_set;
    MuteList => [Identity] handle_mute_list;
    MessageForward(channel, from) => [Forward { channel, from }] handle_message_forward;
    MessageDm(_) => [Daemon] handle_message_dm.await;
    MessagePending(channel) => [Channel(channel)] handle_message_pending.await;
    MessageResend(channel) => [Channel(channel)] handle_message_resend.await;
    MessageFetch(channel) => [Channel(channel)] handle_message_fetch.await;
    MessageThread(channel) => [Channel(channel)] handle_message_thread.await;
    MessageWatch(channel) => [Channel(channel), local] handle_message_watch.await;
    MessageSave(channel) => [Channel(channel), addressed] handle_message_save.await;
    MessageLater(_) => [Identity] handle_message_later.await;
    MessageReact(channel) => [Channel(channel)] handle_message_react.await;
    MessageEdit(channel) => [Channel(channel)] handle_message_edit.await;
    MessageRetract(channel) => [Channel(channel)] handle_message_retract;
    MessageRevisions(channel) => [Channel(channel)] handle_message_revisions.await;
    ChannelPolicy(channel) => [Channel(channel)] handle_channel_policy.await;
    ChannelPolicySet(channel) => [Channel(channel)] handle_channel_policy_set.await;
    MessageSearch(_) => [Identity] handle_message_search.await;
    MessageAt(channel) => [Channel(channel)] handle_message_at.await;
    MessageContext(channel) => [Channel(channel)] handle_message_context.await;
    MessageMentions(_) => [Identity] handle_message_mentions.await;
    MessageMentionRead(channel) => [Channel(channel), local] handle_message_mention_read.await;
    MessageWait(_) => [Identity] handle_message_wait.await;
    InboxRead(_) => [Identity] handle_inbox_read.await;
    InboxArrival(channel) => [Channel(channel)] handle_inbox_arrival.await;
    InboxWait(_) => [Identity] handle_inbox_wait.await;
    MessageAck(channel) => [Channel(channel), local] handle_message_ack.await;
    MessageUnread(channel) => [Channel(channel), local] handle_message_unread.await;

    MessageRead(channel) => [Channel(channel)] handle_message_read.await;
    MessageHistory(channel) => [Channel(channel)] handle_message_history.await;
    MessageTimeline(channel) => [Channel(channel)] handle_message_timeline.await;

    TaskRequest(channel) => [Channel(channel)] handle_task_request;
    TaskProgress(channel) => [Channel(channel)] handle_task_progress;
    TaskResult(channel) => [Channel(channel)] handle_task_result;
    TaskCancel(channel) => [Channel(channel)] handle_task_cancel;
    TaskList(channel) => [Channel(channel)] handle_task_list;

    VoteDeclare(channel) => [Channel(channel)] handle_vote_declare;
    VoteCast(channel) => [Channel(channel)] handle_vote_cast;
    VoteCastInEpoch(channel) => [Channel(channel)] handle_vote_cast_in_epoch;
    QuorumDeclare(channel) => [Channel(channel)] handle_quorum_declare;
    QuorumList(channel) => [Channel(channel)] handle_quorum_list;
    VoteList(channel) => [Channel(channel)] handle_vote_list;
    QuorumAcquire(channel) => [Channel(channel)] handle_quorum_acquire;
    QuorumRenew(channel) => [Channel(channel)] handle_quorum_renew;
    QuorumRelease(channel) => [Channel(channel)] handle_quorum_release;
    QuorumPropose(channel) => [Channel(channel)] handle_quorum_propose;
    QuorumAck(channel) => [Channel(channel)] handle_quorum_ack;

    ContractDeclare(channel) => [Channel(channel)] handle_contract_declare;
    ContractList(channel) => [Channel(channel)] handle_contract_list;
    LeaseRequest(channel) => [Channel(channel)] handle_lease_request;
    LeaseRenew(channel) => [Channel(channel)] handle_lease_renew;
    LeaseRelease(channel) => [Channel(channel)] handle_lease_release;

    CardSet(channel) => [Channel(channel)] handle_card_set;
    CardList(channel) => [Channel(channel)] handle_card_list;
    CardGet(channel) => [Channel(channel)] handle_card_get;
    AvatarGet(channel) => [Channel(channel)] handle_avatar_get;
    ParticipantGet(_) => [Identity] handle_participant_get;
    StatusSet(channel) => [Channel(channel)] handle_status_set;
    StatusList(channel) => [Channel(channel)] handle_status_list;
    ProfileGet => [Daemon] handle_profile_get;
    ProfileSet(_) => [Daemon, local] handle_profile_set;
    ProfileStatus(_) => [Daemon, local] handle_profile_status;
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

    async fn handle_contact_introduced(self: &Arc<Self>) -> Result<Value, api::Error> {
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
                api::Error::new(
                    api::code::NOT_FOUND,
                    "no introduced contact for this identity",
                )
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

    async fn handle_status(self: &Arc<Self>) -> Result<Value, api::Error> {
        self.status()
    }

    async fn handle_daemon_activity(
        self: &Arc<Self>,
        api::op::DaemonActivity {
            after,
            participants,
        }: api::op::DaemonActivity,
    ) -> Result<Value, api::Error> {
        let mut page = self.inspection.page(after.unwrap_or_default());
        if let Some(scope) = participants {
            page.participants = Some(self.participant_activity(scope));
        }
        result(page)
    }

    async fn handle_stop(self: &Arc<Self>) -> Result<Value, api::Error> {
        Ok(json!({}))
    }

    async fn handle_daemon_backup(
        self: &Arc<Self>,
        api::op::DaemonBackup { to }: api::op::DaemonBackup,
    ) -> Result<Value, api::Error> {
        self.backup_to(to.into_absolute_path()?).await
    }

    async fn handle_signing_release(
        self: &Arc<Self>,
        api::op::SigningRelease { channel }: api::op::SigningRelease,
    ) -> Result<Value, api::Error> {
        self.release_signing(channel)
    }

    async fn handle_sub_bind(self: &Arc<Self>, _: api::op::SubBind) -> Result<Value, api::Error> {
        Err(api::Error::new(
            api::code::INVALID_REQUEST,
            "a helper can only be bound on a trusted connection",
        ))
    }

    async fn handle_changes(
        self: &Arc<Self>,
        api::op::Changes { after, wait_ms }: api::op::Changes,
    ) -> Result<Value, api::Error> {
        self.wait_changes(after, wait_ms).await
    }
}

impl Shared {
    pub(super) async fn dispatch(
        self: &Arc<Self>,
        mut request: Request,
    ) -> Result<Answer, api::Error> {
        // Requests that do not wait for an entry go before the next datagram.
        // The guard ends before change notifications and the socket write.
        let dispatching = (!request.waits()).then(|| self.precedence.dispatching());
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
