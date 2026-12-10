//! Mailbox registrations and cross-channel membership revocation.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A mailbox registration known to the daemon.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MailboxRegistration {
    /// Group channel token.
    pub channel: String,
    /// Name of the group channel, when known.
    pub channel_name: Option<String>,
    /// Identity of the mailbox sponsor.
    pub sponsor: String,
    /// Sponsor's display name from the group channel card, when known.
    pub sponsor_name: Option<String>,
    /// Mailbox endpoint ID.
    pub endpoint: String,
    /// Mailbox peer address token.
    pub addr: String,
    /// Whether the registration currently authorizes the mailbox.
    pub active: bool,
    /// Whether the daemon has a live connection to the mailbox.
    pub connected: bool,
    /// Whether the acting identity is an admin of this channel.
    pub can_revoke: bool,
    /// Whether the acting identity can manage this sponsorship.
    #[serde(default)]
    pub can_manage: bool,
    /// Expected peer authentication key, when the sponsor can manage it.
    #[serde(default)]
    pub key: Option<String>,
    /// The latest authenticated statistics available to the sponsor.
    #[serde(default)]
    pub statistics: Option<MailboxStatistics>,
}

/// A report of a mailbox's activity in a single sponsored group.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MailboxStatistics {
    /// When the daemon received the report, in Unix milliseconds.
    pub reported_ms: u64,
    /// Whether the report is stale due to its age or loss of the connection.
    pub stale: bool,
    /// When the mailbox last processed a channel sync, on its own clock.
    pub last_sync_ms: u64,
    /// Retained envelopes with their signature and body.
    pub retained_envelopes: u64,
    /// Ciphertext bytes held for the channel.
    pub ciphertext_bytes: u64,
    /// Envelopes accepted in the current and previous minute buckets.
    pub received_envelopes: u64,
    /// Envelopes offered in channel sync in those same two buckets.
    pub offered_envelopes: u64,
    /// Whether the mailbox was refusing new content at the storage ceiling.
    pub stalled: bool,
}

/// The mailbox registrations visible to the daemon.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MailboxRegistrations {
    /// The registrations.
    pub registrations: Vec<MailboxRegistration>,
}

/// One admission in a cross-channel membership revocation preview.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MembershipRevocationTarget {
    /// Group channel token.
    pub channel: String,
    /// Group channel name, when known.
    pub name: Option<String>,
    /// Envelope ID of the admission, as a message token.
    pub admission: String,
    /// Whether the member holds a permanent seat.
    pub permanent: bool,
}

/// Preview of cross-channel membership revocation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MembershipRevocationPlan {
    /// The group admissions in scope.
    pub targets: Vec<MembershipRevocationTarget>,
}

/// Result of attempting one membership revocation from a preview.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MembershipRevocation {
    /// Group channel token.
    pub channel: String,
    /// Revocation envelope, as a message token, if written.
    pub id: Option<String>,
    /// Error or reason the admission was skipped, if no envelope was written.
    pub reason: Option<String>,
}

/// Results of cross-channel membership revocation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MembershipRevocations {
    /// One result per preview target.
    pub results: Vec<MembershipRevocation>,
}
