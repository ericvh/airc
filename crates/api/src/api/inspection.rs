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
}
