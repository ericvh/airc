//! Errors of local node operations.

use airc_proto::ChannelId;

use crate::channel::Reject;

/// Errors from local operations.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
pub enum Error {
    /// The identity is not held by this node.
    #[error("identity is not local")]
    UnknownIdentity,
    /// A pinned owner history disallows a signing key for a new authorization.
    #[error("signing key is retired or disputed")]
    UnavailableSigner,
    /// The node has no replica of the channel.
    #[error("unknown channel")]
    UnknownChannel,
    /// The selected member no longer matches the requested role transition.
    #[error("the member’s role or admission changed. Refresh the member list and try again.")]
    MemberRoleChanged,
    /// The resolved guide differs from the local editor's expected revision.
    #[error("the channel guide changed. Read the current revision and try again.")]
    GuideRevisionChanged,
    /// The channel replica refused the entry.
    #[error("rejected: {0}")]
    Rejected(#[from] Reject),
    /// A durable archive closed the group to new entries.
    #[error("the group channel is archived")]
    ArchivedChannel,
    /// A durable tombstone retired the group channel.
    #[error("the group channel is deleted")]
    DeletedChannel,
    /// A certified cutover closed the channel; new entries go to the
    /// successor it names.
    #[error("the channel was succeeded by another channel")]
    Succeeded(ChannelId),
    /// A certified cutover closed the channel and another certified cutover
    /// of it is known, so no successor is in effect.
    #[error("the channel was closed by disputed cutovers")]
    SuccessionDisputed,
    /// The channel has not synced far enough to accept the entry.
    #[error("channel is not synced")]
    NotSynced,
    /// The identity holds no key of an epoch that matches the current
    /// membership, or the KEM key of a recipient is unknown.
    #[error("no usable key")]
    NoKey,
    /// A group channel records a KEM key for the identity that is not its
    /// own. The identity writes nothing there: an entry would confirm the
    /// key to the other members.
    #[error("the channel records an encryption key for this identity that is not its own")]
    WrongKey,
    /// No group channel held here has an entry by the identity that
    /// confirms the KEM key recorded for it, or two channels confirm
    /// different keys.
    #[error("the member has not confirmed its encryption key in a shared channel")]
    UnconfirmedKey,
    /// The entry would exceed the channel's hop limit: it answers a chain
    /// of agent-authored entries that is already as long as allowed.
    #[error("hop limit reached")]
    HopLimit,
    /// The target is unavailable in this reader’s streams.
    #[error("message is not readable in this channel")]
    UnknownMessage,
    /// No such sub-channel can be resolved.
    #[error("unknown sub-channel")]
    UnknownSubchannel,
    /// The sub-channel is archived.
    #[error("sub-channel is archived")]
    ArchivedSubchannel,
    /// The channel has no such contract, or its arbiter was no member when
    /// it was declared.
    #[error("unknown contract")]
    UnknownContract,
    /// The identity has no such request or lease under the contract.
    #[error("no such request or lease")]
    NoLease,
    /// The message has no matching attachment available to this identity.
    #[error("no such attachment")]
    UnknownAttachment,

    /// The message cannot be edited, for the reason given.
    #[error("{0}")]
    NotEditable(&'static str),

    /// The message cannot be retracted by this identity, for the reason
    /// given.
    #[error("{0}")]
    NotRetractable(&'static str),
    /// A signing hold covers the identity in the channel, or a migration
    /// vote would need a new lock while a hold is in effect: the state may
    /// have been restored from an older copy.
    #[error(
        "signing is held: this state may be an older copy; the hold ends once a peer shows this identity's latest entry in the channel, or when the owner releases it"
    )]
    SigningHeld,
    /// An attachment of a pending message is not held here in full, so a
    /// resend cannot carry it to the successor.
    #[error("an attachment of the message is not held here in full: {0}")]
    MissingAttachment(String),
    /// A sub-identity would exceed what its issuer or the channel permits.
    #[error("sub-identity: {0}")]
    SubLimit(&'static str),
    /// Encoding, signing, or stateless validation failed.
    #[error(transparent)]
    Proto(#[from] airc_proto::Error),
    /// A suite operation failed.
    #[error(transparent)]
    Crypto(#[from] airc_crypto::Error),
}
