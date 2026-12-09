//! Local API schema and the result declarations for each operation.

use schemars::{JsonSchema, schema_for};
use serde_json::{Map, Value, json};

use super::*;

fn register<T: JsonSchema>(schemas: &mut Map<String, Value>, name: &str) {
    schemas
        .entry(name.to_owned())
        .or_insert_with(|| serde_json::to_value(schema_for!(T)).expect("schema serializes"));
}

// Named results register their schema. Inline result shapes explicitly name
// the types their fields refer to.
macro_rules! operation_results {
    ($($op:literal => $result:tt $([$($nested:ident),+])?),+ $(,)?) => {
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
    "status" => Status,
    "changes" => Changes,
    "stop" => "{}",
    "signing_release" => SigningRelease,
    "identity_reload" => Status,
    "identity_adopt" => Status,
    "identity_rotation_proof" => RotationOffer,
    "peer_add" => Peer,
    "peer_list" => "{peers: [Peer]}" [Peer],
    "peer_discover" => "{peers: [PeerHint]}" [PeerHint],
    "peer_lookup" => PeerHint,
    "peer_pin" => PeerPin,
    "peer_unpin" => "{peer: string, removed: boolean}",
    "peer_auth_show" => PeerAuthKey,
    "peer_auth_rotate" => PeerAuthKey,
    "channel_create" => Channel,
    "channel_join" => Channel,
    "channel_migrate" => Channel,
    "channel_invite" => Invite,
    "channel_list" => "{channels: [Channel]}" [Channel],
    "channel_members" => "{members: [Member]}" [Member],
    "channel_direct" => Channel,
    "channel_grant" => Written,
    "channel_change_member_role" => Written,
    "channel_rotate" => Written,
    "channel_request_keys" => Written,
    "channel_revoke" => Written,
    "channel_leave" => Written,
    "mailbox_set" => Written,
    "channel_retain" => Retention,
    "channel_retention" => Retention,
    "history_export" => HistoryExport,
    "history_export_part" => HistoryArchivePart,
    "history_import" => HistoryImport,
    "history_import_part" => HistoryImport,
    "owner_submit" => OwnerHistory,
    "owner_show" => "{owners: [OwnerHistory]}" [OwnerHistory],
    "migration_policy" => MigrationPolicy,
    "migration_approve" => MigrationApprovals,
    "migration_pin" => MigrationStatus,
    "migration_propose" => MigrationProposal,
    "migration_check" => MigrationProposal,
    "migration_certify" => MigrationCertificate,
    "migration_unlock" => MigrationStatus,
    "migration_activation" => MigrationActivation,
    "migration_activate" => Channel,
    "migration_status" => MigrationStatus,
    "subchannel_create" => Written,
    "subchannel_list" => "{subchannels: [Subchannel]}" [Subchannel],
    "subchannel_rename" => Written,
    "subchannel_describe" => Written,
    "subchannel_archive" => Written,
    "channel_forge" => Written,
    "subchannel_subscribe" => Subscriptions,
    "subchannel_subscriptions" => Subscriptions,
    "message_send" => Written,
    "message_attach" => Written,
    "message_forward" => Written,
    "attachment_get" => AttachmentData,
    "message_dm" => Written,
    "message_pending" => "{items: [Message]}" [Message],
    "message_resend" => Written,
    "message_fetch" => Message,
    "message_read" => Messages,
    "message_history" => HistoryPage,
    "message_timeline" => TimelinePage,
    "message_thread" => ThreadPage,
    "message_watch" => ThreadWatch,
    "message_react" => Written,
    "message_edit" => Written,
    "message_retract" => Retracted,
    "message_revisions" => Revisions,
    "channel_policy" => ChannelPolicy,
    "channel_policy_set" => Written,
    "message_search" => SearchResults,
    "message_context" => MessageContext,
    "message_at" => MessageAt,
    "message_wait" => "{items: [Addressed], reminders?: [LaterItem]}" [Addressed, LaterItem],
    "message_mentions" => MentionResults,
    "activity_list" => ActivityPage,
    "activity_read" => ActivityRead,
    "message_mention_read" => "{}",
    "message_ack" => "{cursor: integer}",
    "message_unread" => "{cursor: integer, sub?: string}",
    "message_save" => LaterState,
    "message_later" => LaterList,
    "task_request" => Written,
    "task_progress" => Written,
    "task_result" => Written,
    "task_cancel" => Written,
    "task_list" => "{tasks: [Task]}" [Task],
    "contract_declare" => Written,
    "contract_list" => "{contracts: [Contract]}" [Contract],
    "lease_request" => Written,
    "lease_renew" => Written,
    "lease_release" => Written,
    "vote_declare" => Written,
    "vote_cast" => Written,
    "quorum_declare" => Written,
    "quorum_list" => "{quorums: [Quorum]}" [Quorum],
    "vote_list" => "{quorums: [Quorum]}" [Quorum],
    "quorum_acquire" => Written,
    "quorum_renew" => Written,
    "quorum_release" => Written,
    "quorum_propose" => Written,
    "quorum_ack" => Written,
    "card_set" => Written,
    "card_list" => "{cards: [Card]}" [Card],
    "card_get" => Card,
    "participant_get" => Participant,
    "sub_create" => Sub,
    "sub_renew" => Sub,
    "sub_bind" => Sub,
    "sub_list" => "{subs: [Sub]}" [Sub],
    "avatar_get" => AvatarData,
    "status_set" => Written,
    "status_list" => "{statuses: [MemberStatus]}" [MemberStatus],
    "profile_get" => ProfileState,
    "profile_set" => ProfileState,
    "profile_status" => ProfileState,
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
