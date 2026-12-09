use airc_crypto::{Digest, KemPublicKey, PublicKey, Registry, SuiteId};
use serde::{Deserialize, Serialize};

use crate::encoding::{check_max, domain_hash, encode};
use crate::{
    ChannelId, Delegation, Error, KeyUpdate, MsgId, ParticipantKind, QuorumOp, Result, Sealed,
    Signed, SubOp, TransportKind, limits,
};

mod validate;

const GENESIS_DOMAIN: &str = "airc/channel/v1";
const ATTACHMENT_DOMAIN: &[u8] = b"airc/attachment/v1";

/// Content digest of an attachment, the [`BlobRef::hash`] a reader checks
/// the reassembled bytes against: the suite's hash of `airc/attachment/v1`
/// followed by the bytes.
///
/// The domain is hashed as raw bytes, without the length prefix that other
/// domain-separated digests carry. A different construction changes the
/// digests of existing attachments.
pub fn attachment_digest(suite: &dyn airc_crypto::Suite, bytes: &[u8]) -> Digest {
    suite.hash(&[ATTACHMENT_DOMAIN, bytes])
}

/// Byte range of a mention inside the message text.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Span {
    /// First byte, inclusive.
    pub start: u32,
    /// Last byte, exclusive.
    pub end: u32,
}

/// Who a mention addresses.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum MentionTarget {
    /// One identity key.
    Identity(PublicKey),
    /// Every identity delegated by this owner key.
    Owner(PublicKey),
    /// Every member of the channel.
    Everyone,
}

/// An `@` reference.
///
/// Addressing is decided by this signed list. Message text is never parsed
/// for mentions, so display names cannot be used to spoof a target.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Mention {
    /// Addressee.
    pub target: MentionTarget,
    /// Where the mention is rendered in the text, if anywhere.
    pub span: Option<Span>,
}

/// Reference to a content-addressed attachment in the same stream.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct BlobRef {
    /// Hash of the blob.
    pub hash: Digest,
    /// Size in bytes.
    pub size: u64,
    /// IANA media type.
    pub media_type: String,
    /// Suggested file name.
    pub name: Option<String>,
    /// Exact envelope ID of each piece, in index order.
    pub pieces: Vec<MsgId>,
}

impl BlobRef {
    /// Checks the digest's suite and the attachment metadata bounds.
    pub fn validate_metadata(&self, suite: SuiteId) -> Result<()> {
        if self.hash.suite != suite || self.size > limits::MAX_BLOB_BYTES as u64 {
            return Err(Error::Invalid("invalid attachment reference"));
        }
        check_max("media type", limits::MAX_LABEL_BYTES, self.media_type.len())?;
        check_max(
            "attachment name",
            limits::MAX_LABEL_BYTES,
            self.name.as_ref().map_or(0, String::len),
        )
    }
}

/// An encrypted piece of an attachment, bound to the sending operation.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct BlobChunk {
    /// Suite digest of all bytes of the attachment.
    pub hash: Digest,
    /// Retry key of the attaching message.
    pub upload: crate::IdemKey,
    /// Zero-based piece number.
    pub index: u16,
    /// Bytes of this piece.
    #[serde(with = "airc_crypto::bytes")]
    pub bytes: Vec<u8>,
}

/// Text with its mentions and attachments.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct Content {
    /// UTF-8 text.
    pub text: String,
    /// Addressees, in ascending span order where spans are present.
    pub mentions: Vec<Mention>,
    /// Attached blobs.
    pub attachments: Vec<BlobRef>,
}

impl Content {
    /// Content with text only.
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            ..Self::default()
        }
    }

    /// Checks content sizes, mention spans, and suite tags.
    pub fn validate(&self, suite: SuiteId) -> Result<()> {
        check_max("text", limits::MAX_TEXT_BYTES, self.text.len())?;
        check_max("mentions", limits::MAX_MENTIONS, self.mentions.len())?;
        check_max(
            "attachments",
            limits::MAX_ATTACHMENTS,
            self.attachments.len(),
        )?;
        let mut cursor = 0usize;
        for mention in &self.mentions {
            match &mention.target {
                MentionTarget::Identity(key) | MentionTarget::Owner(key) if key.suite != suite => {
                    return Err(Error::Invalid("mention target uses another suite"));
                }
                _ => {}
            }
            if let Some(span) = mention.span {
                let (start, end) = (span.start as usize, span.end as usize);
                if start >= end || end > self.text.len() {
                    return Err(Error::Invalid("mention span out of range"));
                }
                if !self.text.is_char_boundary(start) || !self.text.is_char_boundary(end) {
                    return Err(Error::Invalid("mention span splits a character"));
                }
                if start < cursor {
                    return Err(Error::Invalid("mention spans overlap or are unordered"));
                }
                cursor = end;
            }
        }
        for blob in &self.attachments {
            blob.validate_metadata(suite)?;
            if blob.pieces.len() != (blob.size as usize).div_ceil(limits::BLOB_CHUNK_BYTES) {
                return Err(Error::Invalid(
                    "attachment has the wrong number of piece references",
                ));
            }
            let mut unique = std::collections::BTreeSet::new();
            for piece in &blob.pieces {
                check_ref(piece, suite)?;
                if !unique.insert(piece) {
                    return Err(Error::Invalid("duplicate attachment piece reference"));
                }
            }
        }
        Ok(())
    }
}

/// How a task ended.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Outcome {
    /// The request was fulfilled.
    Success,
    /// The request was attempted and not fulfilled.
    Failure,
}

/// Permission level in a group channel, ordered Reader, Writer, Operator, Admin.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Role {
    /// May read.
    Reader,
    /// May read and post.
    Writer,
    /// May also grant and revoke.
    Admin,
    /// May administer ordinary members and their channel keys.
    Operator,
}

impl Role {
    const fn rank(self) -> u8 {
        match self {
            Self::Reader => 0,
            Self::Writer => 1,
            Self::Operator => 2,
            Self::Admin => 3,
        }
    }
}

impl Ord for Role {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.rank().cmp(&other.rank())
    }
}

impl PartialOrd for Role {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// How much existing history a newly granted member may read.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
pub enum HistoryAccess {
    /// Only envelopes that are not causal ancestors of the grant.
    FromGrant,
    /// The whole channel history.
    Full,
}

/// An identity that reads everything in a channel for the channel's whole
/// life.
///
/// The privilege is cryptographic: every key the channel ever uses is wrapped
/// to `kem_key`. Observers are part of the genesis and therefore of the
/// channel ID. They cannot be added, removed, or replaced afterwards.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Observer {
    /// The observing identity. Holds at least [`Role::Reader`].
    pub identity: PublicKey,
    /// Key every channel key is wrapped to.
    pub kem_key: KemPublicKey,
}

/// First entry of a group channel. Its hash is the channel ID.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Genesis {
    /// Suite pinned for the lifetime of the channel.
    pub suite: SuiteId,
    /// Creating identity. Holds [`Role::Admin`].
    pub creator: PublicKey,
    /// Key that channel keys are wrapped to for the creator.
    pub creator_kem: KemPublicKey,
    /// Delegation chain of the creator, root first. Empty when the creator
    /// is its own owner. A chain limited to listed channels cannot name
    /// the channel it helps to define, so such a delegate creates none.
    pub creator_chain: Vec<Signed<Delegation>>,
    /// Display name. Not unique.
    pub name: String,
    /// Distinguishes channels with equal creator and name. A retried create
    /// that reuses the nonce yields the same channel.
    pub nonce: [u8; 16],
    /// Permanent readers, strictly ascending by identity.
    pub observers: Vec<Observer>,
    /// Longest chain of agent-authored replies that is delivered to agents.
    /// See [`crate::Envelope::hops`].
    pub max_hops: u8,
    /// Longest validity window of a sub-delegation admitted here, in
    /// milliseconds.
    pub sub_lifetime_ms: u64,
    /// Sub-identities one issuer may have as members at a time. Zero admits
    /// none.
    pub max_subs: u8,
}

impl Genesis {
    /// Channel ID determined by this genesis.
    pub fn channel_id(&self, registry: &Registry) -> Result<ChannelId> {
        Ok(ChannelId::Group(domain_hash(
            registry,
            self.suite,
            GENESIS_DOMAIN,
            &encode(self)?,
        )?))
    }
}

/// Admission of an identity to a group channel.
///
/// Applying the same grant twice leaves the channel state unchanged.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Grant {
    /// Identity being admitted.
    pub subject: PublicKey,
    /// Delegation chain of the subject, root first. Empty when the subject is
    /// an owner key.
    pub chain: Vec<Signed<Delegation>>,
    /// Permission level.
    pub role: Role,
    /// Access to history that precedes this grant.
    pub history: HistoryAccess,
    /// Key that channel keys are wrapped to for the subject. Asserted by the
    /// granting admin.
    pub kem_key: KemPublicKey,
    /// Keys for the subject and, when the subject is new, the epoch this
    /// grant creates for all members.
    pub keys: KeyUpdate,
}

/// An issuer's helper and its cutoff for a removal or role demotion.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Dependent {
    /// The sub-identity.
    pub identity: PublicKey,
    /// Last position in the helper's log accepted before the change.
    pub through_seq: Option<u64>,
}

/// Change to the membership of a group channel.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum AclOp {
    /// Creates the channel and its first key epoch. Always the creator's
    /// entry 0.
    Create(Genesis, KeyUpdate),
    /// Admits an identity, or raises its role or history access.
    Grant(Grant),
    /// Removes an identity and creates a key epoch without it.
    Revoke {
        /// Identity being removed.
        subject: PublicKey,
        /// Last position of the subject's log that stays valid. Entries
        /// after it that do not acknowledge this revoke are void. `None`
        /// voids every such entry.
        through_seq: Option<u64>,
        /// Sub-identities of the subject, removed with it, strictly
        /// ascending by identity. One that is a member and is not listed
        /// has every entry voided that does not acknowledge this revoke.
        dependents: Vec<Dependent>,
        /// The new epoch, wrapped to the remaining members.
        keys: KeyUpdate,
    },
    /// The author leaves. An admin creates the next epoch.
    Leave,
    /// Creates a key epoch, or delivers earlier keys, without changing
    /// membership. The only operation allowed in a direct channel.
    Rekey(KeyUpdate),
    /// Authorizes or removes an endpoint for storing and forwarding ciphertext.
    Mailbox {
        /// Network to which the endpoint belongs.
        transport: TransportKind,
        /// Identifier authenticated by the transport.
        #[serde(with = "airc_crypto::bytes")]
        endpoint: Vec<u8>,
        /// Whether this endpoint may receive the channel's envelopes.
        enabled: bool,
    },
    /// Delivers old keys to a consenting successor or, with a fresh epoch,
    /// transfers membership from the author to the successor.
    Rotate {
        /// Consent signed by the replacement identity.
        consent: Signed<crate::Rotation>,
        /// Epoch keys addressed to the replacement and, for a fresh epoch,
        /// every other member.
        keys: KeyUpdate,
    },
    /// Lowers an admitted member's role without altering its admission or keys.
    Demote {
        /// Identity whose role is lowered.
        subject: PublicKey,
        /// Admission the demotion applies to.
        admission: MsgId,
        /// Lower role to assign.
        role: Role,
        /// Last position accepted under the member's former role.
        through_seq: Option<u64>,
        /// Cutoffs for helpers whose roles are lowered, sorted by identity.
        dependents: Vec<Dependent>,
    },
    /// Sets the channel policy. Written by admins; envelope version 21 and
    /// later. Among concurrent policies, the last applied in resolution
    /// order holds.
    ChannelPolicy {
        /// Whether authors may edit their chat messages.
        edits: bool,
        /// Whether operators may retract the entries of readers, writers,
        /// and their helpers.
        operator_retraction: bool,
    },
}

impl AclOp {
    /// Key delivery carried by the operation.
    pub fn keys(&self) -> Option<&KeyUpdate> {
        match self {
            Self::Create(_, keys)
            | Self::Rekey(keys)
            | Self::Revoke { keys, .. }
            | Self::Rotate { keys, .. } => Some(keys),
            Self::Grant(grant) => Some(&grant.keys),
            Self::Leave
            | Self::Mailbox { .. }
            | Self::Demote { .. }
            | Self::ChannelPolicy { .. } => None,
        }
    }
}

/// Signed self-description of a participant.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Card {
    /// Display name. Not unique and not an address.
    pub display_name: String,
    /// Self-asserted kind. Must agree with the delegation chain if one exists.
    pub kind: ParticipantKind,
    /// Delegation chain of the author, root first.
    pub chain: Vec<Signed<Delegation>>,
    /// Model identifier, for agents.
    pub model: Option<String>,
    /// Short capability labels.
    pub skills: Vec<String>,
    /// Free-form description.
    pub about: String,
    /// Picture shown beside the author's name.
    pub avatar: Option<Avatar>,
}

/// Encoding of an [`Avatar`].
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum AvatarFormat {
    /// PNG.
    Png,
    /// JPEG.
    Jpeg,
    /// WebP.
    Webp,
}

impl AvatarFormat {
    /// The format whose signature `bytes` begin with.
    pub fn detect(bytes: &[u8]) -> Option<Self> {
        if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            Some(Self::Png)
        } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
            Some(Self::Jpeg)
        } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
            Some(Self::Webp)
        } else {
            None
        }
    }
}

/// Picture of a participant, carried in its card.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Avatar {
    /// Encoding of `bytes`. The bytes begin with its signature.
    pub format: AvatarFormat,
    /// Encoded image, at most [`limits::MAX_AVATAR_BYTES`].
    #[serde(with = "airc_crypto::bytes")]
    pub bytes: Vec<u8>,
}

/// Status a participant sets for itself, such as "On holiday". It states
/// nothing about whether the participant is connected. The author's latest
/// status replaces earlier ones; one with neither emoji nor text clears it.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Status {
    /// One emoji grapheme shown before the text.
    pub emoji: Option<String>,
    /// Status text.
    pub text: String,
    /// Author's clock after which the status no longer applies.
    pub until_ms: Option<u64>,
}

impl Status {
    /// Whether this status clears an earlier one.
    pub fn is_clear(&self) -> bool {
        self.emoji.is_none() && self.text.is_empty()
    }
}

/// Parameters of a leased-token contract. The ID of the envelope that
/// declares it is the contract's ID.
///
/// Any name is a token of the contract. Each token has `slots` leases:
/// one makes a mutex or a leader role, several a semaphore, and the
/// requests not yet granted are its queue.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Declaration {
    /// What the contract is for. Not unique.
    pub name: String,
    /// The member whose log decides: its grants, extensions, and ends, in
    /// the order it wrote them.
    pub arbiter: PublicKey,
    /// Concurrent leases of one token.
    pub slots: u16,
    /// How long a grant or an extension lasts, from its own timestamp.
    pub lease_ms: u64,
    /// How long before a lease's deadline its holder stops acting on it,
    /// to allow for clocks that disagree.
    pub margin_ms: u64,
}

/// Why the arbiter ended a lease.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum EndReason {
    /// The holder released it.
    Released,
    /// Its deadline passed by the arbiter's clock.
    Expired,
    /// The holder is no longer a member.
    Removed,
    /// An admin of the channel released it.
    Forced,
}

/// An envelope and its position in a channel author's log.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct EntryRef {
    /// Hash of the signed entry's payload.
    pub id: MsgId,
    /// Author of the entry.
    pub author: PublicKey,
    /// Position in the author's log.
    pub seq: u64,
}

/// Move under a coordination contract (see `docs/coordination.md`).
///
/// `Grant`, `Extend`, and `End` count only in the log of the contract's
/// arbiter; the others are requests to it.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum ContractOp {
    /// Declares a contract.
    Declare(Declaration),
    /// Asks for a lease of a token. The request waits until it is granted
    /// or released.
    Request {
        /// The contract.
        contract: MsgId,
        /// The token.
        token: String,
    },
    /// Asks for the author's lease to be extended.
    Renew {
        /// The contract.
        contract: MsgId,
        /// The grant of the lease.
        grant: MsgId,
    },
    /// Withdraws a request, or gives up the lease granted for it. An admin
    /// of the channel may release another member's.
    Release {
        /// The contract.
        contract: MsgId,
        /// The request.
        request: MsgId,
    },
    /// Arbiter: grants the requested token to the request's author. The
    /// lease runs until the grant's timestamp plus the lease duration.
    Grant {
        /// The contract.
        contract: MsgId,
        /// The request granted.
        request: EntryRef,
    },
    /// Arbiter: extends a lease to this entry's timestamp plus the lease
    /// duration.
    Extend {
        /// The contract.
        contract: MsgId,
        /// The grant of the lease.
        grant: MsgId,
        /// The renewal answered.
        renew: EntryRef,
    },
    /// Arbiter: ends a lease.
    End {
        /// The contract.
        contract: MsgId,
        /// The grant of the lease.
        grant: MsgId,
        /// Why.
        reason: EndReason,
    },
}

impl ContractOp {
    /// The contract the move belongs to. `None` for a declaration, whose
    /// envelope ID is the contract.
    pub fn contract(&self) -> Option<&MsgId> {
        match self {
            Self::Declare(_) => None,
            Self::Request { contract, .. }
            | Self::Renew { contract, .. }
            | Self::Release { contract, .. }
            | Self::Grant { contract, .. }
            | Self::Extend { contract, .. }
            | Self::End { contract, .. } => Some(contract),
        }
    }

    /// Entries the move refers to, the contract included.
    pub fn references(&self) -> Vec<&MsgId> {
        match self {
            Self::Declare(_) => Vec::new(),
            Self::Request { contract, .. } => vec![contract],
            Self::Renew { contract, grant }
            | Self::End {
                contract, grant, ..
            } => {
                vec![contract, grant]
            }
            Self::Release { contract, request } => vec![contract, request],
            Self::Grant { contract, request } => vec![contract, &request.id],
            Self::Extend {
                contract,
                grant,
                renew,
            } => vec![contract, grant, &renew.id],
        }
    }
}

/// Payload of an envelope.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Body {
    /// Conversation message.
    Chat {
        /// Message content.
        content: Content,
        /// Message this one replies to.
        reply_to: Option<MsgId>,
    },
    /// Opens a task. Later task bodies refer to this envelope's ID. Who works
    /// on a task is not expressed here; that is a lease under a coordination
    /// contract (see `docs/coordination.md`).
    Request {
        /// Task description.
        content: Content,
        /// Time after which the requester no longer wants a result, Unix
        /// milliseconds.
        deadline_ms: Option<u64>,
    },
    /// Intermediate report on a task.
    Progress {
        /// The request.
        task: MsgId,
        /// Report content.
        content: Content,
    },
    /// Final report on a task.
    Result {
        /// The request.
        task: MsgId,
        /// How the task ended.
        outcome: Outcome,
        /// Report content.
        content: Content,
    },
    /// Withdraws a request.
    Cancel {
        /// The request.
        task: MsgId,
    },
    /// Membership change. Group channels only.
    Acl(AclOp),
    /// Publishes or replaces the author's card in this channel.
    Card(Card),
    /// The author lacks channel keys it is entitled to and asks an admin
    /// to deliver them again. Group channels only. Unencrypted, since its
    /// author may hold no key at all.
    KeyRequest {
        /// The operation whose wrap for the author did not open, if that
        /// is the cause.
        delivery: Option<MsgId>,
    },
    /// Any body other than `Acl` and `KeyRequest`, encrypted under a
    /// channel key.
    Sealed(Sealed),
    /// Move under a coordination contract. A control entry.
    Contract(ContractOp),
    /// Announcement or metadata change for a sub-channel.
    Subchannel(SubOp),
    /// A notice on the main channel about a mention in tagged content.
    SubMention {
        /// Where the cited entry was posted.
        sub: MsgId,
        /// The tagged entry, immediately preceding the notice.
        source: MsgId,
        /// Signed addressees of the tagged entry.
        targets: Vec<MentionTarget>,
    },
    /// An owner-counted vote or quorum contract move.
    Quorum(QuorumOp),
    /// A content-addressed attachment piece, sealed in the message's stream.
    BlobChunk(BlobChunk),
    /// Sets or clears one emoji by this signing identity on a message in the same stream.
    Reaction {
        /// Message being reacted to.
        target: MsgId,
        /// One Unicode emoji grapheme.
        emoji: String,
        /// True to add the reaction, false to remove it.
        active: bool,
    },
    /// Sets or clears the author's status in this channel.
    Status(Status),
    /// Shares a message of this or another channel here, with a comment.
    /// The forward carries the reference only: a reader that can read the
    /// original shows it, any other sees that it cannot.
    Forward {
        /// Channel of the forwarded message.
        channel: ChannelId,
        /// The forwarded message.
        message: MsgId,
        /// The author's comment. Its text may be empty.
        content: Content,
    },
    /// Keys of a predecessor's epochs for one seat of a successor, written
    /// in the successor. A control entry. Envelope version 19 and later.
    HistoryKeys {
        /// The predecessor whose epochs the keys open.
        source: ChannelId,
        /// The applied cutover that names this channel the successor.
        cutover: crate::migration::MigrationId,
        /// A [`crate::KeyBundle`] of earlier epochs only, wrapped to the
        /// seat's KEM key and bound to this entry's log position.
        wrap: crate::Wrap,
    },
    /// Replaces the text and mentions of one chat message by the same
    /// author. The reply target, attachments, and sub-channel of the
    /// original stay. Envelope version 21 and later.
    Edit {
        /// The chat message revised.
        target: MsgId,
        /// The new text.
        text: String,
        /// The new addressees, as [`Content::mentions`].
        mentions: Vec<Mention>,
    },
    /// Retracts the content of one chat message. A control entry. The
    /// envelope carries the target again in [`crate::Detachable::retracts`],
    /// where replicas without keys read it. Envelope version 21 and later.
    Retract {
        /// The chat message retracted.
        target: MsgId,
        /// Whether a moderation retraction shows a placeholder.
        visibility: crate::Visibility,
        /// The reason, present when the moderator makes it public.
        reason: Option<crate::Reason>,
    },
    /// Tells the author of a retracted message, in their direct channel,
    /// who retracted it and why. Envelope version 21 and later.
    ModerationNotice {
        /// Channel of the retracted message.
        channel: ChannelId,
        /// The retracted message.
        target: MsgId,
        /// The retraction, in `channel`. A reader relies on the notice only
        /// when it holds this retraction, by the notice's author, for an
        /// entry of its own or of its helper.
        retraction: MsgId,
        /// Why it was retracted.
        reason: crate::Reason,
    },
    /// A sealed body detachable from its header. Envelope version 21 and
    /// later carries every sealed body in this form.
    Detachable(crate::Detachable),
}

impl Body {
    /// The entry this body answers: the message a chat replies to, or the
    /// request of a task entry.
    pub fn refers_to(&self) -> Option<&MsgId> {
        match self {
            Body::Chat { reply_to, .. } => reply_to.as_ref(),
            Body::Progress { task, .. } | Body::Result { task, .. } | Body::Cancel { task } => {
                Some(task)
            }
            Body::SubMention { source, .. } => Some(source),
            Body::Reaction { target, .. } | Body::Edit { target, .. } => Some(target),
            Body::Request { .. }
            | Body::Retract { .. }
            | Body::ModerationNotice { .. }
            | Body::Detachable(_)
            | Body::Forward { .. }
            | Body::BlobChunk(_)
            | Body::Quorum(_)
            | Body::Subchannel(_)
            | Body::Acl(_)
            | Body::Card(_)
            | Body::Status(_)
            | Body::KeyRequest { .. }
            | Body::Contract(_)
            | Body::HistoryKeys { .. }
            | Body::Sealed(_) => None,
        }
    }
}

fn check_ref(id: &MsgId, suite: SuiteId) -> Result<()> {
    crate::ids::check_refs([id], suite, MESSAGE_REFERENCE)
}

/// The refusal of a message reference in another suite.
pub(crate) const MESSAGE_REFERENCE: &str = "message reference uses another suite";

impl Body {
    /// Text content of the body, if it has any.
    pub fn content(&self) -> Option<&Content> {
        match self {
            Self::Chat { content, .. }
            | Self::Request { content, .. }
            | Self::Progress { content, .. }
            | Self::Result { content, .. }
            | Self::Forward { content, .. } => Some(content),
            _ => None,
        }
    }

    /// The version used when writing an envelope for this body.
    pub fn version(&self) -> u8 {
        match self {
            Self::Chat { .. }
            | Self::Reaction { .. }
            | Self::BlobChunk(_)
            | Self::Edit { .. }
            | Self::Retract { .. }
            | Self::ModerationNotice { .. }
            | Self::Acl(AclOp::ChannelPolicy { .. }) => crate::DETACHABLE_ENVELOPE_VERSION,
            Self::Acl(AclOp::Demote { .. }) => crate::DEMOTION_ENVELOPE_VERSION,
            Self::HistoryKeys { .. } => crate::HISTORY_KEYS_ENVELOPE_VERSION,
            Self::Subchannel(op) if op.admin_only() => crate::FORGE_ENVELOPE_VERSION,
            _ => crate::OPERATOR_ENVELOPE_VERSION,
        }
    }

    /// Whether the body is a control entry.
    ///
    /// Control entries carry channel state that every member needs in order
    /// to reach the same conclusions: membership, cards, and coordination
    /// contracts. Every member holds the keys that protect them,
    /// whatever its history access, and they refer to each other explicitly
    /// so that a member holding no conversation can still evaluate them.
    pub fn is_control(&self) -> bool {
        match self {
            Self::Acl(_)
            | Self::Card(_)
            | Self::Status(_)
            | Self::KeyRequest { .. }
            | Self::Contract(_)
            | Self::Quorum(_)
            | Self::Subchannel(_)
            | Self::SubMention { .. }
            | Self::Retract { .. }
            | Self::HistoryKeys { .. } => true,
            Self::Sealed(sealed) => sealed.chain == crate::Chain::Control,
            Self::Detachable(body) => body.sealed.chain == crate::Chain::Control,
            _ => false,
        }
    }

    /// The sealed body of a [`Body::Sealed`] or [`Body::Detachable`]. The
    /// ciphertext of a detachable body is empty when it is not held.
    pub fn sealed(&self) -> Option<&Sealed> {
        match self {
            Self::Sealed(sealed) => Some(sealed),
            Self::Detachable(body) => Some(&body.sealed),
            _ => None,
        }
    }

    /// The sealed body, mutable: see [`Body::sealed`].
    pub fn sealed_mut(&mut self) -> Option<&mut Sealed> {
        match self {
            Self::Sealed(sealed) => Some(sealed),
            Self::Detachable(body) => Some(&mut body.sealed),
            _ => None,
        }
    }

    /// The entry a retraction names: in a detachable header, or in the
    /// clear body.
    pub fn retracts(&self) -> Option<&MsgId> {
        match self {
            Self::Detachable(body) => body.retracts.as_ref(),
            Self::Retract { target, .. } => Some(target),
            _ => None,
        }
    }

    /// Request this body refers to, if it is a task event.
    pub fn task(&self) -> Option<&MsgId> {
        match self {
            Self::Progress { task, .. } | Self::Result { task, .. } | Self::Cancel { task } => {
                Some(task)
            }
            _ => None,
        }
    }
}
