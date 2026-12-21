//! Volatile daemon activity. No payloads or message text cross this boundary.
use super::MessageKind;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A bounded page from one running daemon, in observation order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DaemonActivity {
    /// Changes on restart. Sequence numbers belong to this run only.
    pub run: String,
    /// Daemon clock at the snapshot.
    pub now_ms: u64,
    /// Last sequence lost to rollover, or zero.
    pub dropped_through: u64,
    /// Latest sequence at the snapshot, or zero.
    pub latest: u64,
    /// Observations strictly after the requested cursor.
    pub events: Vec<DaemonEvent>,
    /// Visible participant observations when explicitly requested.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub participants: Option<ParticipantActivity>,
}

/// One observation. Sequence numbers start at one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DaemonEvent {
    /// The cursor for the next page.
    pub sequence: u64,
    /// Local observation time in Unix milliseconds.
    pub at_ms: u64,
    /// Metadata only.
    pub event: DaemonEventKind,
}

/// A journal commit or transport event.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DaemonEventKind {
    /// A node record after a successful journal write.
    Recorded {
        /// Stable record category.
        record: String,
        /// Channel token when applicable.
        channel: Option<String>,
        /// Envelope token when applicable.
        message: Option<String>,
        /// Message category, when visible to the primary identity.
        kind: Option<MessageKind>,
        /// Receive sequence whose processing generated this record, if any.
        received: Option<u64>,
    },
    /// A received datagram, before the result of validation is known.
    Received(PacketInfo),
    /// A datagram submitted to the outbound transport.
    Sending(PacketInfo),
    /// End of a transport attempt, without implying remote receipt.
    Finished {
        /// Sequence of the corresponding sending event.
        sending: u64,
        /// Whether the local transport completed successfully with a valid permit.
        success: bool,
    },
}

/// Observable metadata of a datagram.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PacketInfo {
    /// Remote endpoint in hexadecimal.
    pub peer: String,
    /// Frame tag inferred from the header, or other.
    pub frame: String,
    /// Sync version when recognized.
    pub version: Option<u8>,
    /// Datagram size in bytes.
    pub bytes: usize,
    /// Up to eight envelope IDs observed when assembling this live send.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub carried: Vec<String>,
    /// This observation names only the first part of the batch.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub carried_truncated: bool,
}

/// A selected interval and optional last event within that interval.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Default)]
pub struct ParticipantActivityScope {
    /// Earliest included daemon clock time in Unix milliseconds.
    pub since_ms: Option<u64>,
    /// Latest included daemon clock time in Unix milliseconds.
    pub until_ms: Option<u64>,
    /// Stop after this event, including within an equal timestamp.
    pub through: Option<u64>,
}

/// A bounded sample from the primary identity's current readable history.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ParticipantActivity {
    /// Recorded observations, in sequence order.
    pub observations: Vec<ParticipantObservation>,
    /// Earlier eligible observations were outside the sample or capture.
    pub partial: bool,
    /// Sampled entries whose attribution is no longer readable.
    pub unavailable: usize,
}

/// Attribution and task or status metadata for a currently readable observation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ParticipantObservation {
    /// Event sequence in this daemon run.
    pub sequence: u64,
    /// Local observation time, in Unix milliseconds.
    pub at_ms: u64,
    /// Channel that held this entry.
    pub channel: String,
    /// Participant who wrote it.
    pub author: String,
    /// Owner accountable for the participant.
    pub owner: String,
    /// Participant kind as asserted by the owner.
    pub kind: Option<super::AssertedKind>,
    /// Message category classified from the readable entry.
    pub category: MessageKind,
    /// Task request token for requests, progress, results or cancellations.
    pub task: Option<String>,
    /// Whether this status clears an earlier publication.
    pub cleared: bool,
    /// Whether this repeats the previous visible status in the sample.
    pub repeated: bool,
    /// Author's stated expiry time for a status.
    pub expires_ms: Option<u64>,
}
