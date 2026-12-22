//! Local API schema and the result declarations for each operation.

use schemars::{JsonSchema, schema_for};
use serde_json::{Map, Value, json};

use super::*;

fn register<T: JsonSchema>(schemas: &mut Map<String, Value>, name: &str) {
    schemas
        .entry(name.to_owned())
        .or_insert_with(|| serde_json::to_value(schema_for!(T)).expect("schema serializes"));
}

// One row per operation: its `Request` variant, its `op` value, and its
// result. Named results register their schema. Inline result shapes
// explicitly name the types their fields refer to. `Request::operation`
// matches every variant, so a request without a row does not compile.
macro_rules! operation_results {
    ($($variant:ident = $op:literal => $result:tt $([$($nested:ident),+])?),+ $(,)?) => {
        /// An operation of the local API: one kind of [`Request`], named by
        /// its `op` value.
        #[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
        pub enum Operation {
            $(#[doc = concat!("`", $op, "`")] $variant,)+
        }

        impl Operation {
            /// Every operation, in the order of [`RESULTS`].
            pub const ALL: &[Self] = &[$(Self::$variant),+];

            /// The `op` value of a request line.
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $op,)+
                }
            }
        }

        impl Request {
            /// The operation this request performs.
            pub const fn operation(&self) -> Operation {
                match self {
                    $(Self::$variant { .. } => Operation::$variant,)+
                }
            }
        }

        /// Result type of each operation, by the operation's `op` value.
        pub const RESULTS: &[(&str, &str)] = &[
            $(($op, operation_results!(@label $result)),)+
        ];

        fn result_schemas() -> Map<String, Value> {
            let mut schemas = Map::new();
            $(operation_results!(@register schemas $result $([$($nested),+])?);)+
            schemas
        }
    };
    (@label $name:ident) => { stringify!($name) };
    (@label $shape:literal) => { $shape };
    (@register $schemas:ident $name:ident) => {
        register::<$name>(&mut $schemas, stringify!($name))
    };
    (@register $schemas:ident $shape:literal $([$($nested:ident),+])?) => {
        $($(register::<$nested>(&mut $schemas, stringify!($nested));)+)?
    };
}

operation_results! {
    Status = "status" => Status,
    DaemonActivity = "daemon_activity" => DaemonActivity,
    Changes = "changes" => Changes,
    Stop = "stop" => "{}",
    DaemonBackup = "daemon_backup" => Backup,
    SigningRelease = "signing_release" => SigningRelease,
    IdentityReload = "identity_reload" => Status,
    IdentityAdopt = "identity_adopt" => Status,
    IdentityRotationProof = "identity_rotation_proof" => RotationOffer,
    PeerAdd = "peer_add" => Peer,
    PeerList = "peer_list" => "{peers: [Peer]}" [Peer],
    PeerDiscover = "peer_discover" => "{peers: [PeerHint]}" [PeerHint],
    PeerLookup = "peer_lookup" => PeerHint,
    PeerPin = "peer_pin" => PeerPin,
    PeerUnpin = "peer_unpin" => "{peer: string, removed: boolean}",
    PeerAuthShow = "peer_auth_show" => PeerAuthKey,
    PeerAuthRotate = "peer_auth_rotate" => PeerAuthKey,
    ChannelCreate = "channel_create" => Channel,
    ChannelJoin = "channel_join" => Channel,
    ChannelJoinStage = "channel_join_stage" => InvitationApproval,
    ChannelJoinApproved = "channel_join_approved" => ApprovedJoin,
    ChannelMigrate = "channel_migrate" => Channel,
    ChannelInvite = "channel_invite" => Invite,
    ChannelInviteCompact = "channel_invite_compact" => Invite,
    IntroductionStart = "introduction_start" => "{}",
    IntroductionActivity = "introduction_activity" => IntroductionActivity,
    IntroductionEvidence = "introduction_evidence" => IntroductionValue,
    IntroductionPermit = "introduction_permit" => IntroductionValue,
    IntroductionPrivate = "introduction_private" => IntroductionValue,
    IntroductionSuppress = "introduction_suppress" => "{}",
    IntroductionRequests = "introduction_requests" => IntroductionPage,
    IntroductionAccept = "introduction_accept" => "{}",
    IntroductionDecline = "introduction_decline" => "{}",
    IntroductionDismiss = "introduction_dismiss" => "{}",
    IntroductionBlock = "introduction_block" => "{}",
    ContactIntroduced = "contact_introduced" => CompactContactResolved,
    ContactIssue = "contact_issue" => CompactContactIssued,
    ContactResolve = "contact_resolve" => CompactContactResolved,
    ContactStage = "contact_stage" => ContactReference,
    ContactResolveReference = "contact_resolve_reference" => CompactContactResolved,
    ContactWithdraw = "contact_withdraw" => "{}",
    ChannelJoinResume = "channel_join_resume" => Channel,
    ChannelJoinCancel = "channel_join_cancel" => "{cancelled: boolean}",
    ChannelList = "channel_list" => "{channels: [Channel]}" [Channel],
    ChannelMembers = "channel_members" => "{members: [Member]}" [Member],
    ChannelDirect = "channel_direct" => Channel,
    ChannelGrant = "channel_grant" => Written,
    ChannelChangeMemberRole = "channel_change_member_role" => Written,
    ChannelRotate = "channel_rotate" => Written,
    ChannelRequestKeys = "channel_request_keys" => Written,
    ChannelRevoke = "channel_revoke" => Written,
    ChannelLeave = "channel_leave" => Written,
    MailboxSet = "mailbox_set" => Written,
    MailboxRegister = "mailbox_register" => "{}",
    MailboxList = "mailbox_list" => MailboxRegistrations,
    MailboxRetry = "mailbox_retry" => "{}",
    PushRegister = "push_register" => "{}",
    ChannelRevokePlan = "channel_revoke_plan" => MembershipRevocationPlan,
    ChannelRevokeBatch = "channel_revoke_batch" => MembershipRevocations,
    ChannelRetain = "channel_retain" => Retention,
    ChannelRetention = "channel_retention" => Retention,
    HistoryExport = "history_export" => HistoryExport,
    HistoryExportPart = "history_export_part" => HistoryArchivePart,
    HistoryImport = "history_import" => HistoryImport,
    HistoryImportPart = "history_import_part" => HistoryImport,
    OwnerSubmit = "owner_submit" => OwnerHistory,
    OwnerShow = "owner_show" => "{owners: [OwnerHistory]}" [OwnerHistory],
    MigrationPolicy = "migration_policy" => MigrationPolicy,
    MigrationApprove = "migration_approve" => MigrationApprovals,
    MigrationPin = "migration_pin" => MigrationStatus,
    MigrationPropose = "migration_propose" => MigrationProposal,
    MigrationCheck = "migration_check" => MigrationProposal,
    MigrationCertify = "migration_certify" => MigrationCertificate,
    MigrationUnlock = "migration_unlock" => MigrationStatus,
    MigrationActivation = "migration_activation" => MigrationActivation,
    MigrationActivate = "migration_activate" => Channel,
    MigrationStatus = "migration_status" => MigrationStatus,
    ChannelArchivePreview = "channel_archive_preview" => ChannelArchivePreview,
    ChannelDeletePrepare = "channel_delete_prepare" => LifecycleStatement,
    ChannelLifecycleStatus = "channel_lifecycle_status" => ChannelLifecycle,
    ChannelLifecycleSubmit = "channel_lifecycle_submit" => LifecycleSubmission,
    SubchannelCreate = "subchannel_create" => Written,
    SubchannelList = "subchannel_list" => "{subchannels: [Subchannel]}" [Subchannel],
    SubchannelRename = "subchannel_rename" => Written,
    SubchannelDescribe = "subchannel_describe" => Written,
    SubchannelArchive = "subchannel_archive" => Written,
    ChannelForge = "channel_forge" => Written,
    ChannelGuide = "channel_guide" => ChannelGuide,
    ChannelGuideSet = "channel_guide_set" => Written,
    SubchannelSubscribe = "subchannel_subscribe" => Subscriptions,
    SubchannelSubscriptions = "subchannel_subscriptions" => Subscriptions,
    MessageSend = "message_send" => Written,
    MessageSendBatch = "message_send_batch" => "{written: [Written]}" [Written],
    MessageAttach = "message_attach" => Written,
    MessageForward = "message_forward" => Written,
    AttachmentGet = "attachment_get" => AttachmentData,
    MessageDm = "message_dm" => Written,
    MessagePending = "message_pending" => "{items: [Message]}" [Message],
    MessageResend = "message_resend" => Written,
    MessageFetch = "message_fetch" => Message,
    MessageRead = "message_read" => Messages,
    IgnoreSet = "ignore_set" => Ignores,
    IgnoreList = "ignore_list" => Ignores,
    MuteSet = "mute_set" => Mutes,
    MuteList = "mute_list" => Mutes,
    MessageHistory = "message_history" => HistoryPage,
    MessageTimeline = "message_timeline" => TimelinePage,
    MessageThread = "message_thread" => ThreadPage,
    MessageWatch = "message_watch" => ThreadWatch,
    MessageReact = "message_react" => Written,
    MessageEdit = "message_edit" => Written,
    MessageRetract = "message_retract" => Retracted,
    MessageRevisions = "message_revisions" => Revisions,
    ChannelPolicy = "channel_policy" => ChannelPolicy,
    ChannelPolicySet = "channel_policy_set" => Written,
    MessageSearch = "message_search" => SearchResults,
    MessageContext = "message_context" => MessageContext,
    MessageAt = "message_at" => MessageAt,
    MessageWait = "message_wait" => "{items: [Addressed], reminders?: [LaterItem]}" [Addressed, LaterItem],
    InboxRead = "inbox_read" => Inbox,
    InboxArrival = "inbox_arrival" => InboxArrival,
    InboxWait = "inbox_wait" => InboxChange,
    MessageMentions = "message_mentions" => MentionResults,
    ActivityList = "activity_list" => ActivityPage,
    ActivityRead = "activity_read" => ActivityRead,
    MessageMentionRead = "message_mention_read" => "{}",
    MessageAck = "message_ack" => "{cursor: integer}",
    MessageUnread = "message_unread" => "{cursor: integer, sub?: string}",
    MessageSave = "message_save" => LaterState,
    MessageLater = "message_later" => LaterList,
    TaskRequest = "task_request" => Written,
    TaskProgress = "task_progress" => Written,
    TaskResult = "task_result" => Written,
    TaskCancel = "task_cancel" => Written,
    TaskList = "task_list" => "{tasks: [Task]}" [Task],
    ContractDeclare = "contract_declare" => Written,
    ContractList = "contract_list" => "{contracts: [Contract]}" [Contract],
    LeaseRequest = "lease_request" => Written,
    LeaseRenew = "lease_renew" => Written,
    LeaseRelease = "lease_release" => Written,
    VoteDeclare = "vote_declare" => Written,
    VoteCast = "vote_cast" => Written,
    VoteCastInEpoch = "vote_cast_in_epoch" => Written,
    QuorumDeclare = "quorum_declare" => Written,
    QuorumList = "quorum_list" => "{quorums: [Quorum]}" [Quorum],
    VoteList = "vote_list" => "{quorums: [Quorum]}" [Quorum],
    QuorumAcquire = "quorum_acquire" => Written,
    QuorumRenew = "quorum_renew" => Written,
    QuorumRelease = "quorum_release" => Written,
    QuorumPropose = "quorum_propose" => Written,
    QuorumAck = "quorum_ack" => Written,
    CardSet = "card_set" => Written,
    CardList = "card_list" => "{cards: [Card]}" [Card],
    CardGet = "card_get" => Card,
    ParticipantGet = "participant_get" => Participant,
    WebIssue = "web_issue" => "{id: string, expires_ms: u64, writer: bool, channel: string}",
    WebRevoke = "web_revoke" => "{}",
    WebOffer = "web_offer" => "{id: string, channel: string, ttl_ms: u64}",
    WebWithdraw = "web_withdraw" => "{}",
    WebList = "web_list" => "{entries: [{kind: string, id: string, channel: string, origin: string}]}",
    SubCreate = "sub_create" => Sub,
    SubRenew = "sub_renew" => Sub,
    SubBind = "sub_bind" => Sub,
    SubList = "sub_list" => "{subs: [Sub]}" [Sub],
    AvatarGet = "avatar_get" => AvatarData,
    StatusSet = "status_set" => Written,
    StatusList = "status_list" => "{statuses: [MemberStatus]}" [MemberStatus],
    ProfileGet = "profile_get" => ProfileState,
    ProfileSet = "profile_set" => ProfileState,
    ProfileStatus = "profile_status" => ProfileState,
}

/// JSON Schema of the requests, the response line, and every result type,
/// with the result type of each operation.
pub fn schema() -> Value {
    json!({
        "api_version": API_VERSION,
        "request": schema_for!(Request),
        "as": "Optional field of a trusted request line, beside op: the identity token of the \
               daemon's own identity or of a sub-identity it holds. Connections bound with \
               sub_bind reject identity overrides.",
        "response": schema_for!(Response),
        "operations": RESULTS.iter().map(|&(op, result)| (op.to_owned(), Value::from(result)))
            .collect::<Map<_, _>>(),
        "results": result_schemas(),
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn every_operation_is_the_op_value_of_one_request_variant() {
        let schema = serde_json::to_value(schema_for!(Request)).expect("schema serializes");
        let tags: BTreeSet<&str> = schema["oneOf"]
            .as_array()
            .expect("requests are variants")
            .iter()
            .map(|variant| {
                variant["properties"]["op"]["const"]
                    .as_str()
                    .expect("op tag")
            })
            .collect();
        let operations: BTreeSet<&str> = Operation::ALL.iter().map(|op| op.as_str()).collect();
        assert_eq!(operations.len(), Operation::ALL.len());
        assert_eq!(tags, operations);
    }
}
