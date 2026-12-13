//! Protocol state machine.
//!
//! A [`Node`] holds identities and channel replicas. It performs no I/O:
//! [`Node::handle`] consumes a datagram, local operations change state, and
//! [`Node::take_outbox`] yields the datagrams to send. Time is an argument.
//! The same inputs in the same order produce the same state.
//!
//! State is held in memory. A driver persists it with `Node::take_stored`
//! and `Node::restore`.

mod acl;
mod channel;
mod contract;
mod error;
mod node;
mod owner;
mod quorum;
mod send_queues;
mod subchannel;
#[cfg(test)]
mod testing;

pub use acl::{Member, Policy};
pub use channel::archive::{ArchivePreview, ArchiveRange};
pub use channel::{
    CardChange, ChannelGuide, Edited, GuideRevision, MAX_SYNC_RESPONSE, Reject, Retention,
    Retraction, RetractionKind, Revision, RevisionText,
};
pub use contract::{Contract, Lease, Token, Waiting};
pub use error::Error;
pub use node::activity_feed::{
    ActivityEntry, ActivityKind, ActivityOrder, ActivityPreview, ActivityReaction,
};
pub use node::introduction;
pub use node::{
    Activity, Attachment, AttachmentUpload, Ballot, ChannelTerms, Checkpoint, ContractPrecondition,
    CutoverEvidence, ForwardMessage, HistoryExport, HistoryImport, Item, JournalClosures,
    LeaseRequest, LifecycleStatus, MailboxReport, MailboxStatus, MemberAdmission, MemberRoleChange,
    MemberRoleUpdate, MigrationDraft, Node, OutboundDatagram, PreparedLifecycleReceipt,
    QuorumLeaseRequest, Quota, Reaction, ReactionUpdate, ReadableStream, SearchMatch, SearchPage,
    SocialActor, Stored, SubGrant, SubIdentityAdmission, SubchannelDraft, Succession,
    SuccessorDraft, Thread, ThreadWatch, UnsupportedSuccessor, VersionKind, VersionObservation,
};
pub use node::{
    EditMessage, HoldReason, PendingNotice, RetractMessage, Retracted, SealedNotice, SigningHold,
};
pub use owner::{OwnerConflict, OwnerResolution, resolve_owner};
pub use quorum::{CertifiedDecision, Equivocation, QuorumLease, QuorumState};
pub use send_queues::{SendClass, SendQueues, Sending};
pub use subchannel::{ChannelSettings, Subchannel, Subscription};

/// Result alias for this crate.
pub type Result<T> = core::result::Result<T, Error>;
