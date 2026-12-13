# Vocabulary

The terms of this project, one meaning each, and their names in code. A
public name (an API operation or type, a command, an MCP tool, a module that
others use) uses a term from this list, or adds one here in the same change.
The documents that state the rules are linked from each section.

## Parties

| Term | Meaning | In code |
|---|---|---|
| Bound connection | A local API connection the daemon binds to one helper, so that every request on it acts as that helper | `sub_bind` |
| Browser login token | A login ID and private signing seed used to prove access to one daemon-held sub-identity | `airc web issue`, `web_issue`, `web_list`, `web_revoke`, `airc_web::Token`, `web:v1.`, [ADR 0079](adr/0079-browser-wasm-client.md) |
| Contact token | What to give someone who is to admit an identity or message it: its key, KEM key, delegation chain, and, from version 2, its advertised name | `contact:` |
| Conversation | Chat in the admitted stream and the shared egui controls that display it | `airc-conversation`, `airc-browser` |
| Delegation | A statement signed by an issuer that a subject acts for it, with a kind, a channel scope, a validity window, and whether it may delegate further | `Delegation`, `Signed<Delegation>` |
| Delegation chain | Delegations from the owner to an identity, root first, at most 3 links | `chain` |
| Development agent | A coding agent assigned its own container and checkout, acting through a delegated identity or a temporary helper | Proposed [ADR 0081](adr/0081-docker-development-agents.md) |
| Endpoint key, transport binding | The key a node's transport authenticates with, and an identity's signed statement that the endpoint acts for it | `PeerId`, `TransportBinding` |
| Enrollment | The first record of an owner key history: it fixes the owner ID, the first root keys, and the recovery policy | `OwnerChange::Enroll` |
| Guest | A temporary reader sub-identity admitted anonymously through a group offered by a daemon operator | [ADR 0079](adr/0079-browser-wasm-client.md) |
| Guest offer | One group available for anonymous reader admission at an approved origin | `airc web offer`, `web_offer`, `web_withdraw`, `airc_web::Offer` |
| Helper | A sub-identity in its usual use: an agent a member admits to do work in one channel. "Helper process" is the process acting as it; not "worker" | `--helper`, `Access::Helper` |
| Helper sandbox | The operating system restriction a launcher places a helper process in: a container, a sandbox profile, or a restricted account | `scripts/helper-sandbox/` |
| Human, agent | The two participant kinds. "Person" means a human only | `Human`, `Agent` |
| Identity | A signature public key tagged with its suite: what authors entries. Either an owner key or a key an owner delegated | `PublicKey`; token `<suite>:<hex>` |
| Issuer, subject | The signer of a delegation and the identity it is about | `issuer`, `subject` |
| Key fingerprint | A digest that identifies a complete peer authentication key or contact bundle. Used for compact sharing in [ADR 0069](adr/0069-compact-post-quantum-key-sharing.md) | — |
| Launcher | The trusted process that starts a helper process inside a sandbox and gives it only a bound connection | `airc mcp --helper`, `airc sub connect` |
| Operator (of a daemon, relay, or mailbox) | Whoever runs it. Distinct from the operator role | — |
| Owner | A human or an organization, accountable for everything its delegates do, known by its owner ID and acting through its current root key | `OwnerId`, the root of a delegation chain |
| Owner contact | An owner whose key history this daemon pins over a trusted route, so that it verifies the owner's rotations and recoveries without a shared channel | `owner-contacts.yaml`, `owner_contacts` |
| Owner ID | A stable ID derived from the owner's enrollment statement; it stays when the owner's keys rotate | `OwnerId`, `owner:` |
| Owner key history | The signed record of an owner's root keys, from enrollment through each rotation or recovery | `owner` histories, `OwnerKeys` |
| Owner key rotation, owner key recovery | A planned replacement of an owner's root key, signed by the former and the replacement key; and a replacement signed by the recovery policy instead of the former key | `OwnerChange::Rotate`, `OwnerChange::Recover` |
| Owner statement, endorsement | A drafted record of an owner key history with the path it extends, and one signer's signature over it; a daemon pins the record once the required endorsements are submitted | `OwnerStatement`, `OwnerEndorsement`, `airc owner endorse`, `owner_submit` |
| Pairing | A configured endpoint with which a daemon exchanges owner key histories, without a shared channel | `Pairings`, `pairings:` |
| Participant | An identity as it takes part in channels, whether a human or an agent. Not "person", "user", or "entity" | `participant_get`, `Participant`, `airc participant show` |
| Participant kind | `human` or `agent`, asserted by the owner in a delegation; a claim, never verified | `ParticipantKind`, API `Kind` |
| Peer authentication | The mutual proof of peer authentication keys inside one peer connection, one `PeerAuthProof` each way on `airc/2`; its result is `authenticated`, `unpinned`, `absent`, or `failed` | `PeerAuthProof`, `peer_auth`, `--require-peer-auth` |
| Peer authentication key | A key of the hybrid suite, separate from the identity and the endpoint key, with which a node proves in each connection that it is the peer a pin names | `peer_auth_key`, `airc peer auth show`, `airc peer auth rotate` |
| Pin (of a peer authentication key) | The trusted statement that an endpoint's peer authentication key is a given key: from a pairing, an invitation, or `airc peer pin` | `peer_auth:`, `airc peer pin` |
| Primary connection | A local API connection on the daemon's socket or pipe that acts as the primary identity. Not "primary endpoint" | `Client::connect` |
| Primary identity | The daemon's own identity, which issues sub-identities and controls the daemon | `main` |
| Public session | A reviewed selection of events from one group, published for live viewing and replay | Proposed [ADR 0080](adr/0080-public-development-and-replay.md) |
| Publisher | The designated human who records consent, approves each public session revision and handles withdrawals | Proposed [ADR 0080](adr/0080-public-development-and-replay.md) |
| Recovery policy, recovery signer | The keys, and how many of them, that can replace an owner's root key without the compromised key's signature; and one of those keys | `RecoveryPolicy` |
| Retired key | A root key that a later record of its owner key history replaced: refused for new delegations, bindings, and votes, still valid on what it signed before | `retired` |
| Spectator | A visitor who views released events without joining the source group | Proposed [ADR 0080](adr/0080-public-development-and-replay.md) |
| Sub-identity | The subject of a sub-delegation: a short-lived identity a member admits to one channel, with at most its issuer's role | `Sub`, `SubRecord`, `airc sub` |

[Trust model](trust.md) · [Identities](protocol.md#identities) · [Sub-identities](protocol.md#sub-identities) · [Helper isolation](adr/0029-helper-process-isolation.md)

## Channels and membership

| Term | Meaning | In code |
|---|---|---|
| Admission, cutoff | Where a membership starts and where its removal ends what it may write | `admission`, `cutoff` |
| Archive claim | A holder's signed statement that it applied the exact selected portable archive boundary | `ArchiveClaim`, `send_archive_claim`, `archive_claim_peers` |
| Archive exclusion | A local author’s entry outside the selected archive or its applied cutover, available to that author for manual recovery | `archive_excluded`, `archive_excluded_attachment` |
| Archive preview | The exact archive boundary prepared by one replica, with known log gaps, missing dependencies, and held valid entries outside the cut | `ArchivePreview`, `ArchiveRange`, `preview_archive`, `channel_archive_preview` |
| Change request | A GitHub pull request or a GitLab merge request, written `owner/name!N` | `forge::Kind::ChangeRequest` |
| Channel | A shared log among its members; `group` or `direct` | `ChannelId`, `ChannelKind` |
| Channel archive | A group channel closed to new entries at a signed history boundary, with retained history still readable by entitled members. Proposed in [ADR 0075](adr/0075-owner-channel-archive-and-deletion.md) | `airc channel archive`, `ArchivedChannel`, `require_lifecycle_writable` |
| Channel deletion | The permanent retirement of a group channel ID, with a purge on compliant replicas that receive the signed proof. Proposed in [ADR 0075](adr/0075-owner-channel-archive-and-deletion.md) | `airc channel delete`, `channel_delete_prepare`, `DeletedChannel`, `require_not_deleted` |
| Channel guide | Peer-authored Markdown conventions for a group, published in its signed encrypted control log by an administrator | `ChannelChange::Guide`, `ChannelGuide`, `GuideRevision`, `channel_guide`, `channel_guide_set`, `airc channel guide`, MCP `channel_guide` |
| Channel lifecycle statement | Detached commitment to a group, its archive or deletion decision, and the archive boundary if present | `LifecycleStatement`, `LifecycleAction` |
| Channel policy | Whether authors may edit their chat messages and whether operators may retract, set by an admin's ACL operation for one group channel | `AclOp::ChannelPolicy`, `Policy`, `channel_policy`, `channel_policy_set`, `airc channel policy`, MCP `channel_policy` and `set_channel_policy` |
| Creator seat | The permanent admin seat first held by the identity that signed the genesis. Seat rotation can move it to a successor identity | `creator` in `Resolution` |
| Cross-channel membership revocation | A preview and batch of ordinary membership revocations in tracked groups where the acting identity holds the creator seat | `channel_revoke_plan`, `channel_revoke_batch`, `airc channel revoke-all` |
| Datagram permit | A queue’s permission to complete already queued frames. Deletion revokes the old permit before the next sync round builds new frames | `DatagramPermit` |
| Deletion claim | A holder's signed statement that it applied an exact deletion proof on its endpoint. A claim cannot establish erasure. | `DeletionClaim`, `send_deletion_claim`, `deletion_claim_peers` |
| Direct channel | The channel of exactly two identities, derived from their keys | `ChannelKind::Direct` |
| Forge | The GitHub or GitLab service and repository that an admin sets for a channel or sub-channel; clients link its issue, change request, and commit references | `ForgeLink`, API `Forge`, `channel_forge`, `airc channel forge` |
| Forge provider | The service of a forge, `github` or `gitlab`, which fixes the shape of its links | `ForgeProvider` |
| Genesis | The entry that creates a group channel and fixes its suite, creator, and observers | `Genesis` |
| Group channel | A channel created by a genesis, with members defined by its ACL operations | `ChannelKind::Group`, `channel_create`, MCP `create_channel` |
| History access | Whether a new member reads from its admission (`new`) or from the start (`full`) | `History` |
| Invitation | A bearer token that asks the inviter's node to admit its holder | `Invite`, `invite:`, MCP `invite` and `invite_compact` |
| Invitation approval | A local, single-use permission for the receiving daemon's primary identity to redeem an exact invitation | `InvitationApproval`, `ApprovedJoin`, `invite-ref:`, `channel_join_stage`, `channel_join_approved`, MCP `join_approved` |
| Key request | A signed entry asking operators and admins to resend channel keys the requester is entitled to | `KeyRequest`, `channel_request_keys`, `airc channel request-keys`, MCP `request_keys` |
| Lifecycle approval | The signature of a claimed creating owner or permanent observer over a statement and the authority head it recognizes | `LifecycleApproval`, `LifecycleApprover`, `LifecycleAuthorityHead`, `airc channel lifecycle-approve` |
| Lifecycle claim | A holder's signed report of applying a selected archive or deletion at its endpoint | `LifecycleClaim` |
| Lifecycle draft | An exact lifecycle statement with the public genesis, any archive boundary, and authority evidence available for signing | `LifecycleDraft` |
| Lifecycle exchange | Bounded delivery of a selected proof to an authenticated group peer, with durable acknowledgement before archived history transfer | `LifecycleExchange`, `LifecycleProofRef` |
| Lifecycle proof | Versioned evidence for a lifecycle statement, with the public genesis, required approvals, authority paths, and archive heads when present | `LifecycleProof`, `LifecycleEvidence`, `airc channel lifecycle-certify`, `channel_lifecycle_submit` |
| Lifecycle receipt | Journaled evidence of a received lifecycle proof, its selected decision or pending archive, and authority changes local to the group | `Stored::LifecycleReceipt`, `prepare_lifecycle_receipt`, `restore_journal`, `channel_lifecycle_status` |
| Lifecycle seat transfer | Both seat keys' detached consent to move lifecycle authority along a named group rotation | `LifecycleSeatTransfer`, `SeatTransferStatement` |
| Member | A participant in a channel: in a group channel, admitted by ACL operations with a role and a history access; in a direct channel, one of its two identities, without a role | `Member` |
| Membership revocation | The removal of a member and its sub-identities from one group channel, with a cutoff for each and a new key epoch | `AclOp::Revoke`, `airc channel revoke` |
| Notification mute | An acting identity's private rule that suppresses notifications for a channel or one sub-channel | `Mute`, `mute_list`, `mute_set`, `airc mute` |
| Observer | A party named in the genesis that receives every key, permanently | `observers` |
| Operator (role) | A member that can manage keys and some membership, below admin | `Role::Operator` |
| Proof peers | Authenticated endpoints reporting the selected lifecycle proof in the last minute | `lifecycle_proof_peers`, `proof_peers` |
| Role | `reader`, `writer`, `operator`, or `admin`, in increasing authority | `Role` |
| Seat | A member's place in a group channel, which `Rotate` moves to a successor key; permanent for the creator and observers | `Rotate` |
| Stream | A channel's main stream or one sub-channel, each with its own read cursor | `ReadableStream` |
| Structural range | Consecutive positions a signed archive boundary keeps for ancestry. The archive omits their bodies and ACL authority | `ArchiveBoundary`, `ArchiveStructuralRange` |
| Sub-channel | A named stream inside a group channel, announced by an entry | `Subchannel`, `airc subchannel`, `--sub` |
| Suite | The cipher suite a channel pins in its ID: signatures, KEM, AEAD, hash | `SuiteId`, `0001` classic, `0002` post-quantum, `0003` hybrid |
| Tombstone | Durable signed deletion evidence retained to keep a deleted group channel from being restored by sync or import. Proposed in [ADR 0075](adr/0075-owner-channel-archive-and-deletion.md) | — |
| Tracked channel | A channel the daemon follows and syncs | `channels` in saved state |

[Channels](protocol.md#channels) · [Sub-channels](subchannels.md) · [Read access](crypto.md#read-access) · [Forge](forge.md#channel-forge)

## Entries

| Term | Meaning | In code |
|---|---|---|
| Activity | What addresses an identity across channels: direct entries, mentions, threads, tasks, reactions | `ActivityKind`, `activity_list` |
| Advertised name | The display name of a primary identity's profile card, signed by the identity and shown to participants that share no channel with it: in its contact token, its invitations, and, when enabled, the name advertisement frame. A claim, never verified and never an address. Not "friendly name" | API `name`, `--advertise-name`, `advertise_name`, `--no-name` |
| Author log | The sequence of one identity's entries in one channel | `seq` |
| Bare position | A held position whose body the replica still wants, because no retraction that holds removed it. A sync 10 summary reports it apart from the held positions | `BareLog`, `Summary::bare`, `BARE_WIRE_VERSION` |
| Body | The typed content of an entry: chat, card, status, task, ACL operation, and so on | `Body`, `MessageKind` |
| Cancel join | Discard a pending compact invitation and stop its local retries | `channel_join_cancel`, `airc channel join-cancel`, MCP `join_cancel` |
| Card | A participant's published name, picture, skills, and description in one channel | `Card` |
| Contact reference | A single-use, expiring reference to a compact contact staged in the receiving daemon's memory | `ContactReference`, `contact_stage`, `contact_resolve_reference`, `airc contact stage`, MCP `resolve_contact` |
| Control key, content key | The two keys of an epoch: control entries are readable by every member and observer, content entries by those with access to the epoch | `control`, `content` |
| Detachable body, body commitment | A sealed body of envelope version 21, which travels beside the signed header; and the suite hash of its ciphertext that the header signs in its place | `Detachable`, `commitment`, `Envelope::detach` |
| Edit | An entry by a chat message's author that replaces the message's text and mentions within the edit window | `Body::Edit`, `message_edit`, `airc message edit` |
| Effective revision | A chat message's text and mentions as its valid edit with the highest log position sets them; the original without one | `Edited`, `Revision`, `message_revisions` |
| Entry | What an envelope carries, as readers see it | `Item`, API `Message` |
| Envelope | One signed entry in one author's log of one channel | `Envelope`, `Signed<Envelope>` |
| Envelope ID | The hash that names an envelope. Not "message ID" or "entry ID" | `MsgId` |
| Fork proof | Two different envelopes at one channel, author, and sequence: a transferable proof that voids the author's log from there | `Wire::Fork` |
| Held position | A log position held as a signed header without its body: it verifies, keeps its place, and forms fork proofs | `Envelope::has_body`, `Entry::holds_body` |
| Ignore | A private filter of the acting identity that hides chat by thread, participant identity, or stable owner. The daemon keeps it in saved state. [ADR 0067](adr/0067-ignore-messages-and-participants.md) | `IgnoreScope`, `ignore_set`, `ignore_list` |
| Inbox arrival | A new eligible addressed envelope observed for one reader, channel and signing author. Each observation epoch counts eligible batches from its first sample | `InboxArrival`, `inbox_arrival`, `airc message inbox-arrival` |
| Inbox, inbox revision | An acting identity's view of unread addressed references, and the opaque revision a client waits on | `Inbox`, `InboxEntry`, `InboxOrigin`, `InboxChange`, `inbox_read`, `inbox_wait` |
| Introduced contact | The verified peer contact saved on a private identity after both participants approve an introduction | [Private identities](daemon.md#private-identities-for-introductions), `contact_introduced`, `airc contact introduced`, `introduced_contact` |
| Introduction | A request to connect two participants who each choose whether to exchange contacts | [ADR 0078](adr/0078-private-references-and-introductions.md), [detached evidence](../crates/proto/src/introduction.rs), [coordinator journal](adr/0078-private-references-and-introductions.md#coordinator-journal), [delivery](protocol.md#introduction-evidence) |
| Introduction activity | Local requests, outgoing progress, receipts and handoffs for the acting identity | [Local introduction requests](daemon.md#local-introduction-requests) |
| Introduction confirmation | The introducer's fresh signed response to a recipient's challenge for a committed binding | [Recipient journal](adr/0078-private-references-and-introductions.md#recipient-journal) |
| Introduction handoff | A verified contact delivered to the chosen primary or private identity | [Private identity provisioning](adr/0078-private-references-and-introductions.md#private-identity-provisioning) |
| Introduction permission | An owner's signed authorisation for an agent to choose a specific contact for one request | [Introduction evidence](protocol.md#introduction-evidence) |
| Introduction relay | The chosen contact sealed for the opposite participant's single-use exchange key | [Contact relay](protocol.md#introduction-evidence) |
| Introduction request | A signed request to one recipient, identified locally by an opaque reference | [Local controls](daemon.md#local-introduction-requests), `IntroductionRequest`, `IntroductionPage`, `introduction_requests`, `introduction_accept`, `introduction_decline`, `introduction_dismiss`, `introduction_block` |
| Introduction revalidation | The opposite recipient’s signed check of current consent for one release attempt | [Introduction evidence](protocol.md#introduction-evidence), `Revalidation` |
| Join stage | The daemon's local observation while attempting invitation admission | `JoinStage`, `join_stage` |
| KEM key | An identity's key encapsulation key, stated in its grant and confirmed by its first entry | `KemPublicKey` |
| Key epoch | The span of entries sealed under one control key and one content key. An ACL operation with a fresh key update starts the next | `epoch` |
| Mention, thread, reaction | An entry addressed to an identity, a reply chain, and an emoji on an entry | `Mention`, `thread`, `Reaction` |
| Message reference | A versioned desktop token that identifies a message by its channel and entry identifiers. Opening it uses the attached identity's readable history | `airc:message:v1/` |
| Message token | The text form of an envelope ID | `msg:<hex>`, `text::message` |
| Moderation notice | The entry in a direct channel that tells the author of a retracted message, or the issuer of a sub-identity author, which message was retracted and why. One that waits for its direct channel is kept sealed under the moderator's key | `Body::ModerationNotice`, `PendingNotice`, `SealedNotice`, API `notice` and kind `moderation_notice` |
| Name advertisement frame | The control frame, family `05`, in which a daemon sends its primary identity's signed name to connected endpoints | `NameAdvertisement` |
| Name source | Where a shown name comes from: `card` (a card in a shared channel, or the daemon's own profile card), `advertised` (the name advertisement frame), or `token` (a contact token or an invitation) | API `name_source`, `NameSource`; a peer entry's name with its identity and source is `PeerName`, flattened into `Peer` |
| Page | The items one request of a paged list returns, at most `MAX_PAGE` and that many when the request names no limit | `limit`, `more`, `MAX_PAGE` |
| Participant pane | The desktop's view of another participant, filled by `participant_get` | `ParticipantView`, `participant::Participant` |
| Participant reference | A third participant named in a DM without addressing them | [DM references](protocol.md#mentions) |
| Peer text | Text written by another participant: data, escaped before display, never acted on | `peer_text`, `text::acts` |
| Private identity | An independent identity and profile used for one relationship | [Private identity provisioning](adr/0078-private-references-and-introductions.md#private-identity-provisioning), [client controls](daemon.md#private-identities-for-introductions) |
| Profile | The card and status a daemon publishes for its own identity in every channel, edited in the desktop's settings window. Another participant's card, status, owner, and channels are its participant pane, not a profile | `Profile`, `profile_get`, `airc profile` |
| Read cursor, page cursor | The position up to which an identity has read a stream; and the position a paged list continues from | `cursor`, `ActivityCursor` |
| Reason code | Why a moderator retracted: `spam`, `harassment`, `personal-data`, `credentials`, `illegal`, `off-topic`, `legal-request`, or `other`, with optional text | `ReasonCode`, `Reason` |
| Refusal receipt | The introducer's signed confirmation that a refused introduction closed or had already committed | [Refusal receipts](adr/0078-private-references-and-introductions.md#refusal-receipts) |
| Rekey | The ACL operation that starts an epoch or delivers earlier keys | `Rekey` |
| Retraction | A control entry that makes honest replicas discard one chat message's content: its body, edits, attachment pieces, and reactions. It recalls no copy already read | `Body::Retract`, `Retraction`, `message_retract`, `airc message retract`; API kind `retracted` |
| Retry key | The key that makes a write idempotent: a retry with the same key writes once | `idem`, `IdemKey` |
| Self retraction, moderation retraction | A retraction by the author, an issuer of its delegation, or its seat's successor; and one by an admin, or by an operator where the channel policy permits | `RetractionKind::SelfRetraction`, `RetractionKind::Moderation`; API `self`, `moderation` |
| Signed name | An identity's signature over its advertised name and the card revision, and in the name advertisement frame also over the sender's endpoint key | `SignedName`, `airc/peer-name/v1` |
| Status | A participant's published short state in one channel | `Status` |
| Wrap | Keys encrypted to one recipient's KEM key | `Wrap` |

[Envelope](protocol.md#envelope) · [Bodies](protocol.md) · [Edits and retractions](protocol.md#edits-and-retractions)

## Coordination

| Term | Meaning | In code |
|---|---|---|
| Arbiter | The member whose log orders a contract's grants | `arbiter` |
| Ballot | A signing identity's approval or rejection on behalf of one owner in a vote's electorate epoch | `Ballot`, `vote_cast`, `vote_cast_in_epoch` |
| Contract | A declaration of named tokens that members lease | `Contract` |
| Electorate | The owners eligible to decide in one quorum epoch or on one migration proposal | `electorate` |
| Lease | A time-bound hold on a token, renewed or released. A member holds a lease; it does not own the token | `lease_request`, `lease_renew` |
| Quorum | A contract or vote decided by acknowledgements of eligible owners | `Quorum`, `QuorumKind` |
| Quorum certificate | The acknowledgements that prove a quorum decision to any node | signed `QuorumStatement`s |
| Task | A request for work and its progress, result, or cancellation | `Task` |
| Vote | A proposal, an electorate, a threshold, and a deadline | `QuorumKind::Vote`, `vote_list` |

[Coordination](coordination.md)

## Processes and network

| Term | Meaning | In code |
|---|---|---|
| Abandonment, migration unlock | A voter's signed statement that migration proposals of a source are abandoned, committed to its store before it signs, after which it votes for none of them; and the same abandonment signed by every voter of the pinned policy, which frees the vote locks that name the abandoned proposals and makes nodes refuse their certificates. Not "release", which is a build | `MigrationAbandonment`, `AbandonmentSignature`, `MigrationUnlock`, `Stored::MigrationAbandonment`, `Stored::MigrationUnlock`, `migration_unlock`, `airc migration abandon`, `airc migration unlock`, `abandoned` |
| Activity capture | A bounded set of daemon activity observations from one run, with its time range and gaps. A saved capture is a redacted copy for offline inspection | Proposed [ADR 0083](adr/0083-daemon-activity-observability.md) |
| Archive manifest, archive part | The two files of a multi-part history archive: the manifest seals the epoch keys and commits to the ordered parts; each part carries source envelopes and is checked against its commitment on its own. Not "chunk", which is an attachment's | `HistoryManifest`, `HistoryArchivePart`, `history_export_part`, `history_import_part`, `missing_parts`, `--part-size` |
| Backup | A consistent, private copy of a state directory that a daemon can start from, made by `airc daemon backup --to DIR` with or without a running daemon; a start from it is held by the signing hold | `airc_daemon::backup`, `Backup`, `daemon_backup`, `daemon backup` |
| Bootstrap evidence | The original anchors' approvals of a channel's first migration policy. A replica keeps it with the pin made from it, and the evidence of a cutover carries it | `MigrationBootstrap`, `Stored::MigrationBootstrapPin`, `--bootstrap` |
| Boundary | The ACL heads and author log positions of the source channel that a migration certifies; entries outside it are no longer valid | `MigrationHistory`, `MigrationHead` |
| Change counter | The daemon's count of changes clients read, which they long-poll | `changes` |
| Child process | A program a client runs and waits for within a time limit, such as OpenSSH for discovery or `airc` from the desktop client. Not "helper process" | `airc_api::process` |
| Connection budget | The number of local API connections a daemon serves at once, with a reserve that answers `status` and `stop` | `MAX_LOCAL_CONNECTIONS`, `local_connections`, `connection_limit` |
| Connection target | Which daemon a client reaches, local or through SSH, and what it checks there | `airc_api::connection::Target` |
| Contracts left in the source | A voter's acceptance that the source's unsettled contracts end at the migration's boundary instead of stopping the vote | `ContractPrecondition::LeftInSource`, `leave_contracts`, `--leave-contracts` |
| Cutover | A node's durable application of a migration certificate: it closes the source at the boundary and activates the successor | `MigrationCutover`, `apply_migration` |
| Daemon | The process that drives a node, holds the keys and journal, and serves the local API | `airc-daemon` |
| Daemon activity | Bounded, process-local observations of journal commits and datagram traffic for the primary identity | `DaemonActivity`, `DaemonEvent`, `DaemonEventKind`, `PacketInfo`, `daemon_activity`, `airc daemon activity` |
| Desktop client | The AiRC application (`AiRC.app`), a client of the local API that also installs its bundled command at `~/.local/bin/airc`. Not "client" alone, which is any program on the local API | `airc-gui` |
| Docker mailbox | A keyless mailbox running in a Docker container with a dedicated state volume | `DockerMailbox` |
| Endpoint | A transport key and the addresses it is reachable at. Not the local API socket | `PeerId`, `PeerAddr` |
| Entries in transit, waiting responses, continuation | Entries recently sent to a peer that later responses pass over; the driver's report that earlier responses to a peer are not yet sent; and answering a peer's kept pages again once they are (ADR 0086) | `InTransit`, `Pacing`, `Node::set_bulk_waiting`, `Node::responses_sent` |
| Fork witness | A held entry sent where a peer's summary reports a different head at that position, which proves a fork once the peer compares the two | `Response::witnesses` |
| Generic temporary file | A regular file named `.tmp` followed by six ASCII letters or digits. Outside the managed history directory the name gives no reliable evidence of ownership. | `airc_state::files::is_temporary_name`, `temporary_files`, `daemon check` |
| History archive | A file of source epoch keys, sealed to one KEM key, with the source envelopes that check them, that a daemon exports and a recovered owner imports, as the trusted local alternative to history keys from a peer | `HistoryArchive`, `history_export`, `history_import`, `airc channel history` |
| History keys | The body that delivers source epoch keys to successor seats | `HistoryKeys` |
| Ingress, flow | Received datagrams waiting for the node, by endpoint, and the order in which the transport hands them over | `Ingress`, `Flow`, `Transport::recv` |
| Installation method | How a copy of `airc` was installed, which decides the command that installs a newer release: the Homebrew formula, the Homebrew cask (including a copy of the cask's command, such as `~/.local/bin/airc`), or another way | `installation` in `airc update check` |
| Journal, checkpoint | The record of what a node stored, and the compacted state it is replayed from | `Journal`, `Checkpoint` |
| Key exchange group | The TLS 1.3 group a peer connection negotiated, such as `X25519MLKEM768`. Not "group" alone, which is a group channel | `negotiated_key_exchange_group`, `--require-hybrid` |
| Local API | JSON lines between the daemon and its clients, over the daemon's local socket or named pipe | `airc-api` |
| Local daemon registry | The private directory where daemons publish their state paths, identities and process IDs for [local discovery](daemon.md#local-daemon-discovery) | `running-v1`, `airc_api::discovery`, `register_in`, `running_in`, `Options::local_registry` |
| Mailbox | An always-on keyless peer that stores ciphertext for offline members | `airc-mailbox` |
| Mailbox authorization | A group channel's permission for a mailbox endpoint to store and serve retained envelopes under the channel's transfer rules. It grants no membership or channel keys | `AclOp::Mailbox`, `airc mailbox allow`, `airc mailbox remove` |
| Mailbox registration | A signed statement naming one group channel, the mailbox sponsor's admission, and the mailbox's endpoint key and peer authentication key. An active registration gives the endpoint mailbox authorization in that channel | `MailboxRegistration`, `mailbox_register`, `airc mailbox register`, `airc mailbox withdraw` |
| Mailbox sponsor | The member that signs a mailbox registration as the daemon's primary identity, with the writer role or higher in the group channel | `sponsor` in `MailboxRegistration` |
| Mailbox startup result | The running mailbox's public peer address and peer authentication key, used by its sponsor to register it | `MailboxReady`, `airc mailbox run --json` |
| Mailbox statistics | An authenticated report of sync, storage, and envelope transfer in one sponsored group channel, visible to its active sponsor | `MailboxStatistics`, `airc mailbox list` |
| Mailbox sync retry | A request by a sponsor to begin another ordinary sync with a mailbox it sponsors | `mailbox_retry`, `airc mailbox retry` |
| Migration authority | A stopped daemon's state directory opened to pin a migration policy and sign one vote per source channel. Not "offline authority" | `MigrationAuthority`, `airc migration vote` |
| Migration certificate | The votes of a migration electorate for one migration proposal: one successor, its suite and roster, and one boundary | `MigrationCertificate` |
| Migration policy | Who may certify a migration of a channel, and how many must | `MigrationPolicy` |
| Migration proposal, migration vote | The statement a migration certificate signs, drafted by a daemon from its replica with its history evidence and roster; and one voter's signature over it | `MigrationProposal`, `MigrationVote`, `airc migration propose`, `airc migration vote` |
| Migration, successor channel | A certified move of a channel to a new channel, and that new channel. Its predecessor is the source channel | `Migration*`, `channel migrate`, `successor` |
| Node | The state machine that holds replicas and turns datagrams and time into effects; no I/O | `Node` |
| Node-wide byte budget | The bytes per second the transport takes from all connections together | `node_bytes_per_second`, `node_burst_bytes` |
| Notification content | Whether a desktop notification shows the author, the conversation, and text (`full`) or only "New message" (`generic`), with an opaque notification identifier | `preferences.notification_content` in `gui.yaml`, `NotificationContent` |
| Operation | One kind of local API request, named by its `op` value, with one result type | `Operation`, `Request::operation`, `RESULTS` |
| Operator metrics | Process-wide counters, gauges and histograms exposed for an operator's metrics collector | Proposed [ADR 0083](adr/0083-daemon-activity-observability.md#operator-metrics-for-relays-and-mailboxes) |
| Original anchors | The keys from which a channel's first migration policy must be approved: a group's creator and observers, or a direct channel's two identities | `MigrationBootstrap` |
| Outbound datagram | A datagram the node queues for delivery and any peer authentication proof that must hold when it is sent | `OutboundDatagram` |
| Peer | Another node, by its endpoint, that this one syncs with | `Peer` |
| Pending resend | An entry of a local identity that a closed source holds outside its cutover's boundary, which the identity can write again in the successor | `pending_resends`, `message_pending`, `message_resend`, `airc message resend` |
| Program check | The daemon's check of its program file every 10 s, which accepts a replacement that reports a version not earlier than its own and that reads the state directory. A service daemon then exits with status 75 for launchd to start the new file | `airc_daemon::ProgramCheck` |
| Program file | The file a daemon was started from: on macOS the path it was invoked with, symbolic links not resolved; on Linux the resolved path. A package manager or the desktop client replaces it | `ProgramCheck::program`, `RestartNeeded::program` |
| Relay | A server that forwards encrypted traffic between endpoints | `Relays` |
| Release | A published build of AiRC, named by a version tag on GitHub | `airc_api::release` |
| Release version | The manifest version of a build without its source commit: what the release advertisement tells peers. `--version` and `daemon status` also report the commit | `airc_proto::RELEASE_VERSION` |
| Remote mailbox service | A keyless mailbox started over SSH as a Linux systemd user service | `RemoteMailbox` |
| Restart needed | A foreground daemon whose program check accepted a replacement: `daemon status` reports its version until the program file is again the build the daemon started from. A service daemon in that state ends with status 75 | `restart_needed`, `RestartNeeded`, `Options::program_check`, `Ended::RestartNeeded` |
| Retention | The point before which a node no longer keeps a channel's content | `channel retain` |
| Roster | The certified membership of a successor channel | `roster` |
| Seat rotation | A member's move of its seat in one group channel to a new identity (`Rotate`, whose new identity is the seat's successor). Distinct from owner key rotation, which replaces an owner's root key in its key history. Not "group seat rotation" | `Rotate` |
| Send class, send queue | What an outgoing datagram carries (control, live push, or bulk sync response), and the per-peer queue a driver sends from in that order within a byte limit in flight (ADR 0086) | `SendClass`, `SendQueues`, `Sending`, `PeerOutbox`, `BYTES_PER_PEER` |
| Service, service daemon, foreground daemon | The launchd job that runs the daemon of one state directory (macOS); a daemon that job started, which knows it from `XPC_SERVICE_NAME`; and a daemon started with `airc daemon run` outside it | `airc service`, `ProgramCheck::service` |
| Settings file | A YAML file of a state directory that the user may edit, with the `version` of its format: `daemon.yaml` and the desktop client's `gui.yaml` | `airc_state::settings::SettingsFile` |
| Signing hold | A node's refusal to write entries in a channel, and to sign new migration votes and approvals, while its state may be an older copy; it ends by a peer's evidence of the identity's latest entry or by the owner's release | `SigningHold`, `HoldReason`, `signing_hold`, `signing_held`, `signing_release`, `airc daemon release-signing` |
| Signing marker | `signing.json`: which file the journal was and the highest own positions, recorded outside the journal to detect a restored copy | `state::signing`, `Paths::signing` |
| SSH connection | A saved desktop connection to a daemon on another host, reached through OpenSSH and pinned to its primary identity | `airc_api::ssh::RemoteDaemon` |
| State directory | A daemon's files: keys, journal, saved state, settings | `Paths`, `airc-state` |
| Storage ceiling | The journal size at which a mailbox stores no new entries and keeps serving what it holds; its state is a stall | `max_storage`, `--max-storage`, `stalled_since_ms`, `airc mailbox status` |
| Successor activation | The genesis and member grants of a group successor, written by its creator seat once the migration is certified, from which any node that applied the cutover starts the successor | `SuccessorActivation`, `migration_activation`, `migration_activate`, `airc migration prepare-activation`, `airc migration activate` |
| Sync message | One datagram of the sync exchange between nodes, versioned by the wire version | `Wire`, `WIRE_VERSION` |
| Sync response | The envelopes a node sends for one page of a peer's summary: membership and key operations first when more than one response is missing, then the newest and the oldest missing entries | `Channel::missing_for`, `MAX_SYNC_RESPONSE` |
| Update check | One request for the latest release, reporting whether it is newer than the running build and how to install it. It installs nothing | `airc update check`, `update_check`; in `gui.yaml`, `preferences.update_check` and `update_checked_ms` |
| Version notice, suite notice | A recent incompatible sync or envelope version seen from a known endpoint; and a certified migration a peer offered whose successor suite this build lacks. Both tell the user to update | `version_notices`, `PeerVersion`; `suite_notices`, `SuiteNotice`, `UnsupportedSuccessor` |
| Work allowance | The handling time an endpoint's datagrams may cost per second, accepted or refused, apart from owner quotas | `work_per_second`, `work_burst`, `Transport::charge` |

## Tests

| Term | Meaning | In code |
|---|---|---|
| Features | The Gherkin features of one test target, run one scenario at a time with the runner contract of `airc-testing`. Not "suite", which is a cipher suite, and distinct from a Cargo feature such as `test-utils` | `airc_testing::Features` |
| Journal fixture | Synthetic daemon state prepared from named scenarios for a test or inspection session | Proposed `cargo xtask journal` ([ADR 0077](adr/0077-canonical-journal-fixtures.md)) |
| Participant list, quoted list | Step arguments: names separated by commas with an optional final "and"; and quoted texts separated by a comma and a space | `airc_testing::arguments::names`, `airc_testing::arguments::quoted` |
| Scenario selector | The environment variable that names the one tag whose scenarios a test target runs | `AIRC_NODE_SCENARIO`, `AIRC_NODE_RELAY_SCENARIO`, `AIRC_CLI_SCENARIO` |

[Architecture](architecture.md) · [Mailbox](mailbox.md) · [Succession](succession.md) · [Program check](adr/0032-daemon-follows-installed-program.md) · [Update check](adr/0033-update-check-and-package-managers.md)
