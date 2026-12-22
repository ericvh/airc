//! Wire types of the protocol.
//!
//! Everything here is pure: encoding, signing, and validation that needs no
//! state beyond the object itself and a suite [`Registry`](airc_crypto::Registry).
//! Checks that depend on channel history (membership, log continuity, hop
//! budgets, quotas) belong to the node.

mod binding;
mod body;
pub mod compact;
mod delegation;
mod emoji;
mod encoding;
mod envelope;
mod error;
mod ids;
pub mod introduction;
mod keys;
pub mod lifecycle;
pub mod limits;
mod mailbox;
pub mod migration;
mod name;
pub mod owner;
mod peer_auth;
mod push;
mod quorum;
mod revision;
mod rotation;
mod run;
mod signed;
mod subchannel;
mod sync;
pub mod text;

pub use binding::{TransportBinding, TransportKind};
pub use body::{
    AclOp, Avatar, AvatarFormat, BlobChunk, BlobRef, Body, Card, Content, ContractOp, Declaration,
    Dependent, EndReason, EntryRef, Genesis, Grant, HistoryAccess, Mention, MentionTarget,
    Observer, Outcome, Role, Span, Status, attachment_digest, validate_text,
};
pub use delegation::{
    ChannelScope, Delegation, ParticipantKind, Principal, SubTerms, verify_chain, verify_chain_with,
};
pub use emoji::{is_reaction_emoji, normalize_reaction_emoji};
pub use encoding::{decode_strict, encode};
pub use envelope::{
    DEMOTION_ENVELOPE_VERSION, DETACHABLE_ENVELOPE_VERSION, Envelope, FORGE_ENVELOPE_VERSION,
    FORWARD_VERSION, HISTORY_KEYS_ENVELOPE_VERSION, KEM_CONFIRMATION_VERSION,
    LEGACY_ENVELOPE_VERSION, MAX_ENVELOPE_VERSION, NAMED_RECIPIENTS_ENVELOPE_VERSION,
    OPERATOR_ENVELOPE_VERSION, PROTOCOL_VERSION, RUN_ENVELOPE_VERSION, Verified,
};
pub use error::Error;
pub use ids::{ChannelId, IdemKey, MsgId};
pub use keys::{
    Chain, Detachable, EpochKeys, KeyBundle, KeyUpdate, Recipient, Sealed, Slot, Wrap,
    recipient_name,
};
pub use limits::MAX_PEER_AUTH_PROOF_BYTES;
pub use mailbox::{
    MailboxAddress, MailboxRegistration, MailboxRegistrationFrame, MailboxStatistics,
    MailboxStatisticsFrame,
};
pub use name::{NameAdvertisement, SignedName};
pub use peer_auth::{
    PEER_AUTH_EXPORTER_BYTES, PEER_AUTH_EXPORTER_LABEL, PeerAuthProof, PeerAuthStatement, PeerRole,
};
pub use push::PushRegistration;
pub use quorum::{
    Consistency, Decision, EVIDENCE_BATCH, Electorate, QuorumClaim, QuorumDeclaration, QuorumKind,
    QuorumOp, QuorumPosition, QuorumProposal, QuorumRequest, QuorumStatement, Threshold, roster_id,
};
pub use revision::{Reason, ReasonCode, Visibility, check_edit};
pub use rotation::Rotation;
pub use run::{ProofView as RunProofView, RunProof, begin_batch, run_pays};
pub use signed::{Opened, Peeked, Signable, Signed, signing_input};
pub use subchannel::{
    ChannelChange, ForgeLink, ForgeProvider, SubChange, SubOp, valid_repository, validate_sub_name,
};
pub use sync::{
    AuthorLog, BARE_WIRE_VERSION, BareLog, JoinRequest, KEYLESS_WIRE_VERSION, LogWindow,
    MIN_WIRE_VERSION, NamedBare, NamedLog, NamedSummary, PeerRelease, Summary, SyncParts,
    VersionNotice, WIRE_VERSION, Wire, author_name, cut_author, cut_author_key, join_author,
    payload_channel, supports_wire_version,
};

/// Workspace release version with commit metadata when built from a Git checkout.
pub const BUILD_VERSION: &str = env!("AIRC_BUILD_VERSION");

/// Workspace release version from the manifest, without the source commit:
/// what the release advertisement tells peers.
pub const RELEASE_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Result alias for this crate.
pub type Result<T> = core::result::Result<T, Error>;
