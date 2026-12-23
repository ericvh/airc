//! The local API.
//!
//! A client connects to the local socket or named pipe and writes one JSON request per
//! line. The daemon answers each with one line:
//! `{"ok":true,"result":…}` or
//! `{"ok":false,"error":{"code":…,"message":…,"retryable":…}}`.
//!
//! Keys, channels, messages, and addresses are strings in the forms of
//! [`crate::text`]. Times are Unix milliseconds. Fields may be added to
//! results; a client ignores fields it does not know.
//!
//! A daemon holds one identity and the sub-identities it admitted. A request
//! line may carry `"as": "<identity>"` beside `op` to act as one of them;
//! without it the request acts as the daemon's own identity. See [`Call`].

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Implements `From` in both directions between an API enum and the
/// protocol or node enum whose unit variants it mirrors, one pair per
/// variant.
macro_rules! mirror {
    ($api:ident <=> $other:ty { $($a:ident <=> $b:ident),+ $(,)? }) => {
        impl From<$other> for $api {
            fn from(value: $other) -> Self {
                match value {
                    $(<$other>::$b => Self::$a,)+
                }
            }
        }

        impl From<$api> for $other {
            fn from(value: $api) -> Self {
                match value {
                    $($api::$a => Self::$b,)+
                }
            }
        }
    };
}

mod activity;
mod channels;
mod coordination;
mod inspection;
mod lifecycle;
mod mailboxes;
mod messages;
mod migration;
mod owners;
mod profiles;
mod request;
mod runtime;
mod schema;

pub use activity::{
    ActivityCursor, ActivityItem, ActivityKind, ActivityMutes, ActivityPage, ActivityReaction,
    ActivityRead,
};
pub use channels::{
    ApprovedJoin, Channel, ChannelGuide, ChannelGuideStatus, ChannelKind, ChannelPolicy,
    CompactContactIssued, CompactContactResolved, ContactReference, Forge, ForgeProvider, History,
    HistoryArchivePart, HistoryExport, HistoryImport, IntroductionActivity, IntroductionHandoff,
    IntroductionPage, IntroductionRequest, IntroductionStarted, IntroductionStatus,
    IntroductionValue, InvitationApproval, Invite, JoinStage, Member, OutgoingIntroduction,
    PrivateIntroduction, Retention, Role, Subchannel, Subscriptions, UNSET_CHANNEL_GUIDE_REVISION,
};
pub use coordination::{
    Contract, Lease, LeaseRequest, LeaseToken, Quorum, QuorumCandidate, QuorumKind, QuorumLease,
    QuorumOptions, QuorumProof, ReleaseReason, Threshold,
};
pub use inspection::{
    DaemonActivity, DaemonEvent, DaemonEventKind, PacketInfo, ParticipantActivity,
    ParticipantActivityScope, ParticipantObservation,
};
pub use lifecycle::{
    ArchiveHead, ArchiveRange, ChannelArchivePreview, ChannelLifecycle, ChannelLifecycleState,
    LifecycleDisposition, LifecyclePurge, LifecycleStatement, LifecycleSubmission,
};
pub use mailboxes::{
    MailboxRegistration, MailboxRegistrations, MailboxStatistics, MembershipRevocation,
    MembershipRevocationPlan, MembershipRevocationTarget, MembershipRevocations,
};
pub use messages::{
    Addressed, AttachmentData, AttachmentRef, ContractAction, Edited, EmojiReaction, Forwarded,
    HistoryPage, IgnoreScope, Ignores, Inbox, InboxArrival, InboxChange, InboxEntry, InboxOrigin,
    LaterItem, LaterList, LaterState, MentionHit, MentionResults, Message, MessageActivity,
    MessageAnchor, MessageAt, MessageChange, MessageContext, MessageKind, Messages,
    ModerationNotice, Mute, Mutes, NoticeState, Reason, Retracted, Retraction, RetractionKind,
    Revision, Revisions, SearchHit, SearchResults, Task, TaskState, ThreadPage, ThreadWatch,
    TimelinePage, Visibility, Written,
};
pub use migration::{
    MigrationActivation, MigrationApprovals, MigrationCertificate, MigrationPolicy,
    MigrationProposal, MigrationSeat, MigrationStanding, MigrationStatus, MigrationVoter,
};
pub use owners::{
    OwnerChangeKind, OwnerConflict, OwnerHistory, OwnerRecord, OwnerState, RecoveryPolicy,
};
pub use profiles::{
    AssertedKind, AvatarData, AvatarFormat, AvatarInfo, Card, Kind, MemberStatus, Participant,
    ParticipantChannel, ParticipantLink, ParticipantMembership, ParticipantSub, ProfileCard,
    ProfileState, StatusText,
};
pub use request::{Call, DEFAULT_FETCH_WAIT_MS, MAX_PAGE, MAX_WAIT_MS, Request, op};
pub use runtime::{
    API_VERSION, Backup, BackupPath, Changes, HeldStream, LocalConnections, NameSource, Peer,
    PeerAuth, PeerAuthKey, PeerHint, PeerName, PeerPin, PeerRelease, PeerState, PeerVersion,
    RestartNeeded, RotationOffer, SigningHold, SigningRelease, Status, Sub, SuiteNotice,
    VersionLayer,
};
pub use schema::{Operation, RESULTS, schema};

fn is_zero(value: &usize) -> bool {
    *value == 0
}

/// The name a unit enum variant of the API has in JSON, such as `"writer"`
/// for [`Role::Writer`]. Text output uses it so that it names a value as
/// JSON does.
///
/// # Panics
///
/// When `value` does not serialize to a JSON string, which no unit variant
/// of the API does.
pub fn name<T: Serialize>(value: &T) -> String {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::String(name)) => name,
        other => panic!("not a unit enum variant: {other:?}"),
    }
}

/// Error codes that clients match. `docs/daemon.md` lists every code.
pub mod code {
    /// The named item does not exist or the acting identity cannot read it.
    pub const NOT_FOUND: &str = "not_found";
    /// The channel was deleted.
    pub const DELETED_CHANNEL: &str = "deleted_channel";
    /// The channel is archived and refuses writes.
    pub const ARCHIVED_CHANNEL: &str = "archived_channel";
    /// The request line is not a valid request.
    pub const INVALID_REQUEST: &str = "invalid_request";
    /// The daemon holds no such identity.
    pub const UNKNOWN_IDENTITY: &str = "unknown_identity";
    /// The invitation expired.
    pub const INVITATION_EXPIRED: &str = "invitation_expired";
    /// The inviter did not complete a compact invitation exchange.
    pub const COMPACT_EXCHANGE: &str = "compact_exchange";
    /// No route to the issuer of a compact invitation is configured.
    pub const COMPACT_ROUTE: &str = "compact_route";
    /// The daemon is still working on a compact invitation.
    pub const COMPACT_PENDING: &str = "compact_pending";
    /// The issuer refused a compact invitation.
    pub const COMPACT_REFUSED: &str = "compact_refused";
    /// A peer could not prove the expected key.
    pub const PEER_AUTH_FAILED: &str = "peer_auth_failed";
    /// The message cannot be edited by the acting identity.
    pub const NOT_EDITABLE: &str = "not_editable";
    /// The message cannot be retracted by the acting identity.
    pub const NOT_RETRACTABLE: &str = "not_retractable";
}

/// Why a request failed.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema, thiserror::Error)]
#[error("{message}")]
pub struct Error {
    /// Stable identifier, listed with its meaning in the error code table
    /// of `docs/daemon.md`.
    pub code: String,
    /// Description for a person.
    pub message: String,
    /// Whether the same request can succeed later without other action.
    pub retryable: bool,
}

impl Error {
    /// An error that retrying does not fix.
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        let message = message.into();
        let message = match crate::text::compact::redact_bearers(&message) {
            std::borrow::Cow::Borrowed(_) => message,
            std::borrow::Cow::Owned(redacted) => redacted,
        };
        Self {
            code: code.to_owned(),
            message,
            retryable: false,
        }
    }

    /// An error that the same request can overcome later without other
    /// action, such as a peer that did not answer yet.
    pub fn retryable(code: &str, message: impl Into<String>) -> Self {
        Self {
            retryable: true,
            ..Self::new(code, message)
        }
    }

    /// A failure of the daemon itself rather than of the request.
    pub fn internal(error: impl std::fmt::Display) -> Self {
        Self::new("internal", error.to_string())
    }

    /// A malformed argument, named by `what`: "invalid {what}".
    pub fn argument(what: &str) -> Self {
        Self::new("invalid_argument", format!("invalid {what}"))
    }

    /// An argument refused for the reason `message` states in full.
    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new("invalid_argument", message)
    }
}

/// One line of the daemon's answer.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub struct Response {
    /// Whether the request succeeded.
    pub ok: bool,
    /// The result, when `ok`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<serde_json::Value>,
    /// The failure, when not `ok`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<Error>,
    /// Long identities that `result` names once each (ADR 0089). When
    /// present, a string of the result that is `~` and a number is the
    /// identity at that index, and a string that starts with `~~` stands
    /// for the same string with one `~` less. The client restores both
    /// before it reads the result.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identities: Option<Vec<String>>,
}

impl std::fmt::Debug for Response {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Explicit issuance results contain the token handed to the caller.
        f.debug_struct("Response")
            .field("ok", &self.ok)
            .field(
                "error",
                &self.error.as_ref().map(|error| error.code.as_str()),
            )
            .finish_non_exhaustive()
    }
}

impl From<Result<serde_json::Value, Error>> for Response {
    fn from(outcome: Result<serde_json::Value, Error>) -> Self {
        match outcome {
            Ok(value) => Self {
                ok: true,
                result: Some(value),
                error: None,
                identities: None,
            },
            Err(error) => Self {
                ok: false,
                result: None,
                error: Some(error),
                identities: None,
            },
        }
    }
}

impl Response {
    /// The outcome the line reports; `None` when `ok` does not match the
    /// field that is present.
    /// The strings that [`Response::identities`] names are restored; a
    /// name without an identity also gives `None`.
    pub fn into_result(self) -> Option<Result<serde_json::Value, Error>> {
        match (self.ok, self.result, self.error) {
            (true, Some(mut result), _) => {
                if let Some(identities) = &self.identities {
                    restore_identities(&mut result, identities)?;
                }
                Some(Ok(result))
            }
            (false, _, Some(error)) => Some(Err(error)),
            _ => None,
        }
    }
}

/// Puts back the strings that `value` names by their index in
/// `identities`, and removes the extra `~` of escaped ones.
fn restore_identities(value: &mut serde_json::Value, identities: &[String]) -> Option<()> {
    match value {
        serde_json::Value::String(text) => {
            if let Some(escaped) = text.strip_prefix("~~") {
                *text = format!("~{escaped}");
            } else if let Some(index) = text.strip_prefix('~') {
                text.clone_from(identities.get(index.parse::<usize>().ok()?)?);
            }
            Some(())
        }
        serde_json::Value::Array(items) => items
            .iter_mut()
            .try_for_each(|item| restore_identities(item, identities)),
        serde_json::Value::Object(members) => members
            .values_mut()
            .try_for_each(|member| restore_identities(member, identities)),
        _ => Some(()),
    }
}

/// A state-directory failure as reported by the daemon: `delegation` for an
/// invalid delegation chain, `internal` otherwise.
impl From<airc_state::Error> for Error {
    fn from(error: airc_state::Error) -> Self {
        let code = match error {
            airc_state::Error::Delegation(_) => "delegation",
            _ => "internal",
        };
        Self::new(code, error.to_string())
    }
}

#[cfg(test)]
mod name_tests {
    use super::*;

    #[test]
    fn a_value_is_named_as_json_names_it() {
        assert_eq!(name(&Role::Writer), "writer");
        assert_eq!(name(&History::Full), "full");
        assert_eq!(name(&PeerState::Unreachable), "unreachable");
        assert_eq!(name(&Kind::Agent), "agent");
    }

    #[test]
    fn kinds_keep_their_strings_and_read_a_newer_kind_as_unknown() {
        fn read<T: serde::de::DeserializeOwned>(text: &str) -> T {
            serde_json::from_value(serde_json::json!(text)).unwrap()
        }
        for (kind, text) in [
            (MessageKind::Chat, "chat"),
            (MessageKind::Forward, "forward"),
            (MessageKind::Request, "request"),
            (MessageKind::Progress, "progress"),
            (MessageKind::Result, "result"),
            (MessageKind::Cancel, "cancel"),
            (MessageKind::Card, "card"),
            (MessageKind::Status, "status"),
            (MessageKind::Membership, "membership"),
            (MessageKind::Contract, "contract"),
            (MessageKind::Quorum, "quorum"),
            (MessageKind::Subchannel, "subchannel"),
            (MessageKind::SubMention, "sub_mention"),
            (MessageKind::AttachmentPiece, "attachment_piece"),
            (MessageKind::Reaction, "reaction"),
            (MessageKind::Sealed, "sealed"),
            (MessageKind::Retracted, "retracted"),
            (MessageKind::ModerationNotice, "moderation_notice"),
        ] {
            assert_eq!(name(&kind), text);
            assert_eq!(read::<MessageKind>(text), kind);
        }
        assert_eq!(read::<MessageKind>("edit"), MessageKind::Unknown);
        for (kind, text) in [
            (ChannelKind::Group, "group"),
            (ChannelKind::Direct, "direct"),
        ] {
            assert_eq!(name(&kind), text);
            assert_eq!(read::<ChannelKind>(text), kind);
        }
        assert_eq!(read::<ChannelKind>("broadcast"), ChannelKind::Unknown);
        for (kind, text) in [(QuorumKind::Vote, "vote"), (QuorumKind::Leases, "leases")] {
            assert_eq!(name(&kind), text);
            assert_eq!(read::<QuorumKind>(text), kind);
        }
        assert_eq!(read::<QuorumKind>("poll"), QuorumKind::Unknown);
        for kind in [AssertedKind::Human, AssertedKind::Agent] {
            assert_eq!(name(&kind), kind.as_str());
            assert_eq!(read::<AssertedKind>(kind.as_str()), kind);
        }
        assert_eq!(read::<AssertedKind>("robot"), AssertedKind::Unknown);
        for (action, text) in [
            (ContractAction::Declare, "declare"),
            (ContractAction::Request, "request"),
            (ContractAction::Renew, "renew"),
            (ContractAction::Release, "release"),
            (ContractAction::Grant, "grant"),
            (ContractAction::Extend, "extend"),
            (ContractAction::EndReleased, "end_released"),
            (ContractAction::EndExpired, "end_expired"),
            (ContractAction::EndRemoved, "end_removed"),
            (ContractAction::EndForced, "end_forced"),
        ] {
            assert_eq!(name(&action), text);
            assert_eq!(read::<ContractAction>(text), action);
        }
        assert_eq!(read::<ContractAction>("transfer"), ContractAction::Unknown);
    }

    /// The statuses keep the strings daemons wrote before the status had a
    /// type, `Closure`'s `Debug` names included.
    #[test]
    fn introduction_statuses_keep_their_earlier_strings() {
        for (status, text) in [
            (
                IntroductionStatus::WaitingForFirst,
                "Waiting for first participant",
            ),
            (
                IntroductionStatus::WaitingForSecond,
                "Waiting for second participant",
            ),
            (IntroductionStatus::Exchanging, "Exchanging"),
            (IntroductionStatus::Delivered, "Delivered"),
            (IntroductionStatus::Declined, "Declined"),
            (IntroductionStatus::Withdrawn, "Withdrawn"),
            (IntroductionStatus::Expired, "Expired"),
            (IntroductionStatus::DeliveryExpired, "DeliveryExpired"),
        ] {
            assert_eq!(name(&status), text);
            assert_eq!(status.as_str(), text);
            let read: IntroductionStatus = serde_json::from_value(serde_json::json!(text)).unwrap();
            assert_eq!(read, status);
        }
        let later: IntroductionStatus =
            serde_json::from_value(serde_json::json!("Paused")).unwrap();
        assert_eq!(later, IntroductionStatus::Unknown);
    }
}
