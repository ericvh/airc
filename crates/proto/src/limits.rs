//! Size limits enforced by stateless validation.

/// Hop limit of direct channels, and the one a new group channel gets when
/// its creator sets none.
pub const DEFAULT_MAX_HOPS: u8 = 8;

/// Maximum encoded size of any signed payload, in bytes.
pub const MAX_PAYLOAD_BYTES: usize = 64 * 1024;
/// Maximum sealed body, including post-quantum owner lists and proofs.
pub const MAX_SEALED_BODY_BYTES: usize = 768 * 1024;
/// Maximum signed envelope, including large post-quantum key updates.
pub const MAX_ENVELOPE_BYTES: usize = 960 * 1024;
/// Maximum message text, in bytes of UTF-8.
pub const MAX_TEXT_BYTES: usize = 16 * 1024;
/// Maximum UTF-8 size of a single reaction emoji.
pub const MAX_REACTION_EMOJI_BYTES: usize = 64;
/// Maximum mentions in one message.
pub const MAX_MENTIONS: usize = 32;
/// Maximum attachments in one message.
pub const MAX_ATTACHMENTS: usize = 16;
/// Maximum byte length of one attachment.
pub const MAX_BLOB_BYTES: usize = 4 * 1024 * 1024;
/// Maximum byte length of one encrypted attachment piece.
pub const BLOB_CHUNK_BYTES: usize = 32 * 1024;
/// Maximum causal parents of one envelope.
pub const MAX_PARENTS: usize = 16;

/// Most entries one signature covers as a run (ADR 0090).
pub const MAX_RUN_ENTRIES: usize = 64;
/// Maximum ACL references of one envelope.
pub const MAX_AUTH: usize = 8;
/// Maximum envelopes in one sync message, and since sync 11 maximum
/// signatures one batch holds to verify, a run's signature counted once:
/// it bounds the work of one datagram (ADR 0038, ADR 0090).
pub const MAX_BATCH: usize = 8;
/// Maximum envelopes in one sync 11 batch: a run's entries travel
/// together (ADR 0090).
pub const MAX_BATCH_ENTRIES: usize = MAX_RUN_ENTRIES;
/// Maximum recipients of one key update.
pub const MAX_WRAPS: usize = 256;
/// Maximum observers of a channel.
pub const MAX_OBSERVERS: usize = 8;
/// Maximum links in a delegation chain.
pub const MAX_CHAIN_LINKS: usize = 3;
/// Maximum channels listed in one delegation scope.
pub const MAX_SCOPE_CHANNELS: usize = 64;
/// Maximum encoded size of a detached channel lifecycle statement.
pub const MAX_LIFECYCLE_STATEMENT_BYTES: usize = 1024;
/// Maximum signed payload size of one lifecycle approval.
pub const MAX_LIFECYCLE_APPROVAL_BYTES: usize = 8 * 1024;
/// Signed lifecycle application claim including signer and signature.
pub const MAX_LIFECYCLE_CLAIM_BYTES: usize = 16 * 1024;
/// Deletion claims use the same bound as archive claims.
pub const MAX_DELETION_CLAIM_BYTES: usize = MAX_LIFECYCLE_CLAIM_BYTES;
/// Largest detached lifecycle approval file including its signature.
pub const MAX_LIFECYCLE_APPROVAL_FILE_BYTES: usize = 2 * MAX_LIFECYCLE_APPROVAL_BYTES;
/// Maximum encoded size of a detached lifecycle transfer with both signatures.
pub const MAX_LIFECYCLE_TRANSFER_BYTES: usize = 32 * 1024;
/// Most detached seat transfers in a group lifecycle proof.
pub const MAX_LIFECYCLE_SEAT_TRANSFERS: usize = MAX_OWNER_TRANSFER_RECORDS;
/// Maximum number of structural position ranges in one archive boundary.
pub const MAX_ARCHIVE_STRUCTURAL_RANGES: usize = 64 * 1024;
/// Maximum size of exact heads and structural ranges in an archive proof.
pub const MAX_ARCHIVE_BOUNDARY_BYTES: usize = MAX_MIGRATION_HISTORY_BYTES + 2 * 1024 * 1024;
/// Total encoding budget for a lifecycle proof, including history and authorities.
pub const MAX_LIFECYCLE_PROOF_BYTES: usize =
    MAX_MIGRATION_HISTORY_BYTES + MAX_OWNER_TRANSFER_BYTES + 2 * 1024 * 1024;
/// Most encoded lifecycle-proof bytes in one exchange page.
pub const LIFECYCLE_PAGE_BYTES: usize = 1024 * 1024;
/// Maximum byte length of a migration policy file.
pub const MAX_MIGRATION_POLICY_BYTES: usize = 2 * 1024 * 1024;
/// Maximum byte length of a migration approvals file.
pub const MAX_MIGRATION_APPROVALS_BYTES: usize = 2 * 1024 * 1024;
/// Maximum byte length of a migration proposal file.
pub const MAX_MIGRATION_PROPOSAL_BYTES: usize = 64 * 1024;
/// Maximum byte length of a migration vote file.
pub const MAX_MIGRATION_VOTE_BYTES: usize = 16 * 1024;
/// Maximum byte length of an owner endorsement file.
pub const MAX_OWNER_ENDORSEMENT_BYTES: usize = 32 * 1024;
/// Maximum byte length of an owner statement file: the statement and the
/// path it extends.
pub const MAX_OWNER_STATEMENT_FILE_BYTES: usize = MAX_OWNER_TRANSFER_BYTES + MAX_OWNER_RECORD_BYTES;
/// Maximum number of distinct migration voters pinned for one channel.
pub const MAX_MIGRATION_VOTERS: usize = 256;
/// Maximum number of heads in a complete cutover ACL frontier.
pub const MAX_MIGRATION_ACL_HEADS: usize = 256;
/// Maximum length of a digest that names a record or channel in another
/// suite: a cutover, an owner record, or a successor link.
pub const MAX_DIGEST_BYTES: usize = 64;
/// Maximum byte length of a detached migration certificate.
pub const MAX_MIGRATION_CERTIFICATE_BYTES: usize = 2 * 1024 * 1024;
/// Maximum byte length of detached evidence for a first migration policy.
pub const MAX_MIGRATION_BOOTSTRAP_BYTES: usize = 2 * 1024 * 1024;
/// Maximum number of author logs committed to by one group cutover.
pub const MAX_MIGRATION_HISTORY_HEADS: usize = 4096;
/// Maximum byte length of detached cutover history evidence.
pub const MAX_MIGRATION_HISTORY_BYTES: usize = 16 * 1024 * 1024;
/// Maximum number of owners seated by one group successor roster.
pub const MAX_MIGRATION_ROSTER_SEATS: usize = 4096;
/// Maximum byte length of detached successor roster evidence.
pub const MAX_MIGRATION_ROSTER_BYTES: usize = 16 * 1024 * 1024;
/// Maximum byte length of one cutover's evidence sent between endpoints:
/// its certificate, history, roster, and bootstrap evidence together.
pub const MAX_MIGRATION_TRANSFER_BYTES: usize = 40 * 1024 * 1024;
/// Most evidence bytes in one migration exchange page.
pub const MIGRATION_PAGE_BYTES: usize = 1024 * 1024;
/// Maximum byte length of a successor activation: a group successor's
/// genesis and first grants. It travels in one local API request.
pub const MAX_SUCCESSOR_ACTIVATION_BYTES: usize = MAX_BLOB_BYTES;
/// Most cutovers of one source offered in one frame.
pub const MAX_OFFERED_CUTOVERS: usize = 8;
/// Maximum byte length of a history archive. It travels in one local API
/// request, as an attachment does.
pub const MAX_HISTORY_ARCHIVE_BYTES: usize = MAX_BLOB_BYTES;
/// Most source epochs whose keys one history archive carries.
pub const MAX_HISTORY_ARCHIVE_EPOCHS: usize = 16 * 1024;
/// Most source envelopes one history archive carries, and one part of a
/// multi-part archive.
pub const MAX_HISTORY_ARCHIVE_ENVELOPES: usize = 64 * 1024;
/// Maximum byte length of one part of a multi-part history archive, and of
/// its manifest. Each travels in one local API request.
pub const MAX_HISTORY_ARCHIVE_PART_BYTES: usize = MAX_BLOB_BYTES;
/// Smallest part size an exporter may ask for.
pub const MIN_HISTORY_ARCHIVE_PART_BYTES: usize = 1024;
/// Most parts of one multi-part history archive.
pub const MAX_HISTORY_ARCHIVE_PARTS: usize = 256;
/// Maximum byte length of all parts of one multi-part history archive.
pub const MAX_HISTORY_ARCHIVE_TOTAL_BYTES: u64 = 256 * 1024 * 1024;
/// Maximum number of independent signers in an owner recovery policy.
pub const MAX_RECOVERY_SIGNERS: usize = 8;
/// Maximum size of a detached owner record, including its proofs.
pub const MAX_OWNER_RECORD_BYTES: usize = 128 * 1024;
/// Most endorsements on one owner record: every signer of the two recovery
/// policies a [`crate::OwnerChange::SetRecovery`] involves, and the two
/// operational signing keys.
pub const MAX_OWNER_ENDORSEMENTS: usize = 2 * MAX_RECOVERY_SIGNERS + 2;
/// Maximum number of records in one owner history page.
pub const MAX_OWNER_PAGE_RECORDS: usize = 4;
/// Maximum number of prior verified record IDs offered as transfer prefixes.
pub const MAX_OWNER_PREFIXES: usize = 32;
/// Maximum size of an owner history transfer, across all its pages.
pub const MAX_OWNER_TRANSFER_BYTES: usize = 16 * 1024 * 1024;
/// Maximum number of records in one owner history transfer.
pub const MAX_OWNER_TRANSFER_RECORDS: usize = 1024;
/// Longest life of a sub-delegation in a channel whose creator sets none,
/// in milliseconds.
pub const DEFAULT_SUB_LIFETIME_MS: u64 = 60 * 60 * 1000;
/// Shortest sub-delegation lifetime a channel may set, in milliseconds.
pub const MIN_SUB_LIFETIME_MS: u64 = 60 * 1000;
/// Longest sub-delegation lifetime a channel may set, in milliseconds.
pub const MAX_SUB_LIFETIME_MS: u64 = 30 * 24 * 60 * 60 * 1000;
/// Sub-identities one issuer may have in a channel whose creator sets no
/// other number.
pub const DEFAULT_MAX_SUBS: u8 = 8;
/// Most sub-identities per issuer a channel may allow.
pub const MAX_SUBS: u8 = 32;
/// Maximum channel or display name, in bytes.
pub const MAX_NAME_BYTES: usize = 64;
/// Largest name advertisement frame, prefix included.
pub const MAX_NAME_FRAME_BYTES: usize = 8 * 1024;
/// Largest encoded peer authentication proof.
pub const MAX_PEER_AUTH_PROOF_BYTES: usize = 8 * 1024;

/// Largest request or reply on a compact exchange stream.
pub const MAX_COMPACT_EXCHANGE_BYTES: usize = 64 * 1024;
/// Maximum concurrent holders of one token of a contract.
pub const MAX_SLOTS: u16 = 256;

/// Whether `slots`, `lease_ms`, and `margin_ms` are a valid lease: at
/// least one slot and at most [`MAX_SLOTS`], a lease of
/// [`MIN_LEASE_MS`] to [`MAX_LEASE_MS`], and a margin shorter than it.
pub fn lease_in_range(slots: u16, lease_ms: u64, margin_ms: u64) -> bool {
    (1..=MAX_SLOTS).contains(&slots)
        && (MIN_LEASE_MS..=MAX_LEASE_MS).contains(&lease_ms)
        && margin_ms < lease_ms
}
/// Shortest lease a contract may declare, in milliseconds.
pub const MIN_LEASE_MS: u64 = 1_000;
/// Longest lease a contract may declare, in milliseconds.
pub const MAX_LEASE_MS: u64 = 30 * 24 * 60 * 60 * 1000;
/// Maximum skills on a card.
pub const MAX_SKILLS: usize = 32;
/// Maximum forge address or repository path, in bytes.
pub const MAX_FORGE_URL_BYTES: usize = 256;
/// Maximum Markdown text of a channel guide, in bytes.
pub const MAX_CHANNEL_GUIDE_BYTES: usize = 8 * 1024;
/// Maximum card description, in bytes.
pub const MAX_ABOUT_BYTES: usize = 1024;
/// Maximum encoded avatar on a card, in bytes.
pub const MAX_AVATAR_BYTES: usize = 16 * 1024;
/// Maximum status text on a card, in bytes.
pub const MAX_STATUS_BYTES: usize = 128;
/// Maximum media type or attachment name, in bytes.
pub const MAX_LABEL_BYTES: usize = 255;
/// Maximum transport node ID, in bytes.
pub const MAX_NODE_ID_BYTES: usize = 64;
/// Maximum number of mailbox registration slots per group member.
pub const MAX_MAILBOX_REGISTRATIONS: u8 = 4;
/// Maximum direct addresses or relay addresses in one mailbox registration.
pub const MAX_MAILBOX_ADDRESSES: usize = 4;
/// Maximum bytes in a mailbox relay URL.
pub const MAX_MAILBOX_RELAY_BYTES: usize = 512;
/// Maximum size of a mailbox registration frame.
pub const MAX_MAILBOX_FRAME_BYTES: usize = 16 * 1024;
/// Maximum size of a push registration frame.
pub const MAX_PUSH_FRAME_BYTES: usize = 32 * 1024;
/// Maximum bytes of a push handle.
pub const MAX_PUSH_HANDLE_BYTES: usize = 512;
/// Maximum number of channels in one push registration.
pub const MAX_PUSH_CHANNELS: usize = 256;
/// Most path components of a sub-channel. Resolution places no child
/// below a sub-channel at this depth, and a subscription pattern names at
/// most this many components.
pub const MAX_SUBCHANNEL_DEPTH: usize = 8;
/// Most subscription patterns one identity holds in one channel.
pub const MAX_SUBCHANNEL_PATTERNS: usize = 64;
/// Longest time from a chat message to an edit of it, by the author's clock,
/// in milliseconds.
pub const EDIT_WINDOW_MS: u64 = 300_000;
/// Text of a retraction or moderation notice reason, in bytes of UTF-8.
pub const MAX_REASON_BYTES: usize = 512;

/// Upper bound on each detached introduction payload or committed contact.
pub const MAX_INTRODUCTION_BYTES: usize = 16 * 1024;

/// One encrypted control including a relay, nested signatures and encapsulation.
pub const MAX_INTRODUCTION_FRAME_BYTES: usize = 4 * MAX_INTRODUCTION_BYTES;
