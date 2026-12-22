# Vocabulary

The terms of this project, one meaning each, and their names in code. A
public name (an API operation or type, a command, an MCP tool, a module that
others use) uses a term from this list, or adds one here in the same change.
The documents that state the rules are linked from each section.

## Parties

| Term | Meaning | In code |
|---|---|---|
| Acting identity | The identity that a request to a daemon acts as: the primary identity or a sub-identity | `as`, `--as`, `--helper` |
| Bound connection | A local API connection that the daemon has tied to one helper. Every request on it acts as that helper | `sub_bind` |
| Browser login token | A login ID and private signing seed that give a browser access to one sub-identity held by a daemon | `airc web issue`, `web_issue`, `web_list`, `web_revoke`, `airc_web::Token`, `web:v1.`, [ADR 0079](adr/0079-browser-wasm-client.md) |
| Contact token | A string that an identity gives to someone who is to admit or message it. The full form holds its key, KEM key, delegation chain and advertised name. The compact form holds an expiring secret and digests, which the recipient uses to fetch the keys and delegation chain from the sender's daemon and check them | `contact:` |
| Conversation | The chat of a channel or sub-channel as a client shows it | `airc-conversation` (row layout and composer shared by the desktop and browser), `airc-browser` |
| Delegation | A signed statement in which one identity authorizes another to act for it. It states a participant kind, a channel scope, a validity window, and whether the authorized identity may authorize others | `Delegation`, `Signed<Delegation>` |
| Delegation chain | The delegations that link an owner to an identity, root first, at most 3 | `chain` |
| Development agent | A coding agent with its own checkout in Docker containers, acting through a delegated identity or a temporary helper | `scripts/development-agents/`, [ADR 0081](adr/0081-docker-development-agents.md) |
| Endpoint key, transport binding | The key a node's transport authenticates with, and an identity's signed statement that the endpoint acts for it | `PeerId`, `TransportBinding` |
| Enrollment | The first record of an owner key history: it sets the owner's first signing key, encapsulation key and recovery policy | `OwnerChange::Enroll` |
| Guest | A read-only sub-identity, declared `human`, that a daemon creates for an anonymous browser visitor under a guest offer. It lasts at most one hour and reads chat sent after its admission | [ADR 0079](adr/0079-browser-wasm-client.md) |
| Guest offer | A group channel that a daemon operator has opened to anonymous readers from one approved web origin | `airc web offer`, `web_offer`, `web_withdraw`, `airc_web::Offer` |
| Helper | A sub-identity that a daemon holds so that another process, usually an agent, can act as it. "Helper process" is that process; not "worker" | `--helper`, `Access::Helper` |
| Helper sandbox | The operating system restriction on a helper process: a container, a sandbox profile, or a restricted account | `scripts/helper-sandbox/` |
| Human, agent | A person; and an automated program, such as an AI assistant. "Person" means a human only | `Human`, `Agent` |
| Identity | A signature public key tagged with its suite. Whoever holds the private key signs as that identity | `PublicKey`; token `<suite>:<hex>` |
| Issuer, subject | The identity that signs a delegation, and the identity the delegation authorizes | `issuer`, `subject` |
| Key fingerprint | A SHA-384 digest of a peer authentication key, or of an identity's signing key, KEM key and delegation chain, used in compact sharing ([ADR 0069](adr/0069-compact-post-quantum-key-sharing.md)) | `KeyFingerprint`, `sha384:`, `airc peer auth fingerprint` |
| Launcher | The trusted process that starts a helper process inside a helper sandbox and gives it only a bound connection | connects through `airc mcp --helper` or `airc sub connect` |
| Operator (of a daemon, relay, or mailbox) | Whoever runs it. Distinct from the operator role | — |
| Owner | The human or organization accountable for an identity and for every identity authorized from it. In the protocol it is a root identity, one that no other identity authorizes; who holds it is not verified | the root of a delegation chain; `OwnerId` once enrolled |
| Owner contact | An owner whose owner ID the operator obtained over a trusted route and gave to the daemon, so that the daemon can verify that owner's rotations and recoveries without a shared channel | `owner-contacts.yaml`, `owner_contacts` |
| Owner ID | A stable identifier of an owner, derived from its enrollment. It does not change when the owner's keys do | `OwnerId`, `owner:` |
| Owner key history | The signed, append-only sequence of records that set an owner's keys and recovery policy | `OwnerRecord`, `VerifiedOwnerHistory`, `OwnerChange`, `airc owner` |
| Owner key rotation, owner key recovery | Replacement of an owner's root key, signed by the old and new keys; and replacement without the old key, signed by enough recovery signers and by the new key | `OwnerChange::Rotate`, `OwnerChange::Recover` |
| Owner statement, endorsement | A drafted record for an owner key history, with the records it extends; and one signature over it. A daemon accepts the record once the record has the required endorsements | `OwnerStatement`, `OwnerEndorsement`, `airc owner endorse`, `owner_submit` |
| Pairing | An endpoint listed under `watch` or `share` in `owner-contacts.yaml`, with which a daemon exchanges owner key histories without a shared channel | `Pairings`, `watch:`, `share:` |
| Participant | An identity that takes part in channels, used by a human or an agent. Not "person", "user", or "entity" | `participant_get`, `Participant`, `airc participant show` |
| Participant activity | A bounded sample of visible chat, status and task observations in one daemon run | `airc daemon activity --participants` |
| Participant kind | `human` or `agent`, stated about an identity by the identity that authorizes it, or by itself if no identity authorizes it. A claim, never verified | `ParticipantKind`, API `Kind` |
| Peer authentication | The exchange inside a peer connection in which each side proves that it holds its peer authentication key. The result is `authenticated`, `unpinned`, `absent`, or `failed` | `PeerAuthProof`, `peer_auth`, `--require-peer-auth` |
| Peer authentication key | A signing key of the hybrid suite, separate from the identity and the endpoint key, with which a node proves in each connection that it is the same peer as before | `peer_auth_key`, `airc peer auth show`, `airc peer auth rotate` |
| Pin (of a peer authentication key) | A stored statement that a given endpoint has a given peer authentication key. It comes from a pairing, an invitation, `airc peer pin`, or, for mailbox traffic, a mailbox registration | `peer_auth:`, `airc peer pin` |
| Primary connection | A connection to the daemon's local socket or named pipe. It has the primary identity's authority: a request acts as the primary identity unless it names a sub-identity the daemon holds. Not "primary endpoint" | `Client::connect` |
| Primary identity | The daemon's own identity, which issues sub-identities and controls the daemon | `main` |
| Public session | A reviewed selection of entries from one group channel, published for live viewing and replay | Proposed [ADR 0080](adr/0080-public-development-and-replay.md) |
| Publisher | The human who records consent, approves each revision of a public session and handles withdrawals | Proposed [ADR 0080](adr/0080-public-development-and-replay.md) |
| Recovery policy, recovery signer | The keys that can replace an owner's root key without that key's signature, with the number of them required; and one of those keys | `RecoveryPolicy` |
| Retired key | A root key in a verified owner key history that is no longer the active one. A daemon that holds the history refuses new delegations, bindings and votes signed with it; earlier signatures stay valid | `retired` |
| Spectator | A visitor who views a public session without joining the group channel it comes from | Proposed [ADR 0080](adr/0080-public-development-and-replay.md) |
| Sub-identity | An identity that a member authorizes for one group channel, as a reader or writer and never above the member's role. It cannot authorize others. Unless renewed, it expires after the period the channel sets, 1 hour by default | `Sub`, `SubRecord`, `airc sub` |

[Trust model](trust.md) · [Identities](protocol.md#identities) · [Sub-identities](protocol.md#sub-identities) · [Helper isolation](adr/0029-helper-process-isolation.md)

## Channels and membership

| Term | Meaning | In code |
|---|---|---|
| ACL operation | A signed entry in a channel's access control list (ACL). It changes who may read or write the channel, its keys, or its settings | `AclOp` |
| Admission challenge | An expiring statement signed by the key in a request's contact token to prove control of the identity in that request. [ADR 0071](adr/0071-company-gitlab-channel-admission.md#vocabulary) | `airc identity sign-admission`, `airc identity verify-admission` |
| Admission identity provider | An external service whose authenticated account a group channel may accept as evidence of who the requester is within their organization. For GitLab the scope is the instance and project in the channel's forge setting. Defined in [ADR 0071](adr/0071-company-gitlab-channel-admission.md#vocabulary) | — |
| Admission request | A submission for review specifying a group channel, a contact token for the identity seeking membership, and a requested role. Defined in [ADR 0071](adr/0071-company-gitlab-channel-admission.md#vocabulary) | — |
| Admission, cutoff | The ACL operation that made an identity a member; and the last position in a member's log that keeps its former authority after a removal or demotion | `admission`, `cutoff` |
| Archive boundary | The log positions of a group channel that an archive keeps | `ArchiveBoundary` |
| Archive claim | A lifecycle claim that the signer installed the archive boundary of a given lifecycle proof | `ArchiveClaim`, `send_archive_claim`, `archive_claim_peers` |
| Archive exclusion | An entry of a local identity that an archived channel holds outside its archive boundary. Its author can still read it and recover it by hand | `archive_excluded`, `archive_excluded_attachment` |
| Archive preview | The archive boundary computed from one replica, with its missing log positions, absent dependencies, and valid entries held outside the boundary | `ArchivePreview`, `ArchiveRange`, `preview_archive`, `channel_archive_preview` |
| Change request | A GitHub pull request or a GitLab merge request, written `owner/name!N` | `forge::Kind::ChangeRequest` |
| Channel | A set of signed logs, one for each identity that writes to it, copied between nodes. `group` or `direct` | `ChannelId`, `ChannelKind` |
| Channel archive | A group channel closed to new entries at a signed archive boundary. Members and observers can still read the retained history ([ADR 0075](adr/0075-owner-channel-archive-and-deletion.md)) | `airc channel archive`, `ArchivedChannel`, `require_lifecycle_writable` |
| Channel deletion | The permanent retirement of a group channel ID, approved by the creating owner and every observer. A replica that receives the signed proof purges the content ([ADR 0075](adr/0075-owner-channel-archive-and-deletion.md)) | `airc channel delete`, `channel_delete_prepare`, `DeletedChannel`, `require_not_deleted` |
| Channel guide | A Markdown document of a group channel's working conventions, which an admin publishes as an encrypted entry that every member can read | `ChannelChange::Guide`, `ChannelGuide`, `GuideRevision`, `channel_guide`, `channel_guide_set`, `airc channel guide`, MCP `channel_guide` |
| Channel lifecycle | Whether a group channel is writable, archived or deleted. Only signed approvals from its creating owner, and for a deletion also its observers, change this | `LifecycleAction`, `channel_lifecycle_status` |
| Channel lifecycle statement | The unsigned record of an archive or deletion: the channel ID, the action and, for an archive, the hash of its archive boundary. Approvals sign its hash | `LifecycleStatement`, `LifecycleAction` |
| Channel policy | A group channel's settings for whether authors may change the text of their chat messages (default yes) and whether operators may retract those of readers, writers and their sub-identities (default no). An admin sets them | `AclOp::ChannelPolicy`, `Policy`, `channel_policy`, `channel_policy_set`, `airc channel policy`, MCP `channel_policy` and `set_channel_policy` |
| Creating owner | The owner of the identity that created a group channel | — |
| Creator seat | The permanent admin seat of the identity that created a group channel. Seat rotation can move it to a new identity | `creator` in `Resolution` |
| Cross-channel membership revocation | A preview, then a batch, of membership revocations in the tracked group channels where the acting identity holds the creator seat | `channel_revoke_plan`, `channel_revoke_batch`, `airc channel revoke-all` |
| Deletion claim | A lifecycle claim that the signer applied a given deletion proof and purged the channel. It cannot establish erasure | `DeletionClaim`, `send_deletion_claim`, `deletion_claim_peers` |
| Direct channel | The channel of exactly two identities, derived from their keys | `ChannelKind::Direct` |
| Forge | A GitHub or GitLab instance, with an optional default repository, that an admin sets for a group channel or sub-channel. Clients link issue, change request and commit references to it | `ForgeLink`, API `Forge`, `channel_forge`, `airc channel forge` |
| Forge provider | The kind of a forge, `github` or `gitlab`, which sets the format of its links | `ForgeProvider` |
| Genesis | The record that creates a channel and fixes its suite, creator, observers, name and limits. The creator's first envelope carries it, and its hash is the channel ID. Direct channels have none | `Genesis` |
| Group channel | A channel created by a genesis. Its creator, its observers and the identities admitted by ACL operations take part in it | `ChannelKind::Group`, `channel_create`, MCP `create_channel` |
| History access | Which earlier content a newly admitted identity gets keys for: none (`new`) or all that the admitting identity holds (`full`). Earlier control entries, such as cards and statuses, are readable in both cases | `History`, `HistoryAccess` |
| Intake configuration | The operator-owned GitLab instance, intake project ID, reviewer accounts, and mapping from published labels to AiRC group channels and admission criteria. [ADR 0071](adr/0071-company-gitlab-channel-admission.md#vocabulary) | `admission_challenge.py --config` |
| Intake project | The private GitLab project that receives admission requests as confidential issues. Defined in [ADR 0071](adr/0071-company-gitlab-channel-admission.md#vocabulary) | — |
| Invitation | A bearer token that asks the inviting node to admit its holder. A compact invitation is a short form (`invite:v4.`) for channels of the `0003` hybrid suite | `Invite`, `invite:`, MCP `invite` and `invite_compact` |
| Invitation approval | A local, single-use permission for the primary identity of a daemon to redeem one invitation | `InvitationApproval`, `ApprovedJoin`, `invite-ref:`, `channel_join_stage`, `channel_join_approved`, MCP `join_approved` |
| Invitation code | An invitation drawn as one QR code, or as several that take turns, for a camera to read from the inviter's screen | `InvitationCode`, `AIRC1:` |
| Key request | A signed entry that asks operators and admins to resend the channel keys its author is entitled to | `KeyRequest`, `channel_request_keys`, `airc channel request-keys`, MCP `request_keys` |
| Lifecycle approval | A signature over a channel lifecycle statement by the creating owner or an observer, naming the record that establishes the signing key | `LifecycleApproval`, `LifecycleApprover`, `LifecycleAuthorityHead`, `airc channel lifecycle-approve` |
| Lifecycle claim | A signed report by a current or former member that it applied the archive or deletion of a lifecycle proof. It expires after one minute and does not prove erasure | `LifecycleClaim` |
| Lifecycle draft | A channel lifecycle statement with the genesis, any archive boundary, and the owner key history records and lifecycle seat transfers needed to approve it | `LifecycleDraft` |
| Lifecycle exchange | Delivery, in parts, of a lifecycle proof to authenticated current or former members and to sponsored mailboxes. Archived history follows after the recipient confirms that it recorded the proof | `LifecycleExchange`, `LifecycleProofRef` |
| Lifecycle proof | A channel lifecycle statement with the genesis, the required lifecycle approvals, the key records that authorize them and, for an archive, its archive boundary | `LifecycleProof`, `LifecycleEvidence`, `airc channel lifecycle-certify`, `channel_lifecycle_submit` |
| Lifecycle receipt | The journal record a node writes after checking a received lifecycle proof: the decision it took, or an archive still waiting for history, and the owner and seat records it learned | `Stored::LifecycleReceipt`, `prepare_lifecycle_receipt`, `restore_lifecycle_receipt`, `channel_lifecycle_status` |
| Lifecycle seat transfer | A statement signed by a permanent seat's old and new keys that moves the right to approve an archive or deletion along one seat rotation. It can be checked without the channel's logs | `LifecycleSeatTransfer`, `SeatTransferStatement` |
| Member | An identity that a channel admits. In a group channel it has a role and a history access; in a direct channel it is one of the two identities and has neither | `Member` (group channels) |
| Membership revocation | The removal of a member and its sub-identities from one group channel, with a cutoff for each and a new key epoch | `AclOp::Revoke`, `airc channel revoke` |
| Notification mute | A local rule of one identity that keeps a channel with its sub-channels, or one sub-channel, out of its inbox and notifications. Unread counts and activity do not change | `Mute`, `mute_list`, `mute_set`, `airc mute` |
| Observer | An identity named at a channel's creation that receives every key of the channel and cannot be removed or leave. It can only read unless granted a higher role | `observers` |
| Operator (role) | The role below admin. It manages keys and sub-channels, and admits, demotes and removes readers and writers, but cannot grant full history | `Role::Operator` |
| Proof peers | Authenticated endpoints that reported in the last minute that they hold the lifecycle proof this replica has accepted. This does not show that they applied it | `lifecycle_proof_peers`, `proof_peers` |
| Replica | A node's local copy of a channel | `Channel` in `airc-node` |
| Role | `reader`, `writer`, `operator`, or `admin`, in increasing authority | `Role` |
| Seat | A member's place in a group channel, which `Rotate` moves to a successor key. The seats of the creator and observers are permanent | `Rotate` |
| Seat rotation | A member's move of its seat in a group channel to a new identity. Distinct from owner key rotation. Not "group seat rotation" | `Rotate` |
| Stream | A channel's main sequence of chat, or a separately named one inside it. Each is read independently | `ReadableStream` |
| Structural range | A run of positions in one author log that an archive keeps only for ancestry. Their bodies are omitted and their ACL operations are not applied | `ArchiveStructuralRange` |
| Sub-channel | A named stream inside a group channel, possibly nested in another, announced by an entry. It has the channel's members and keys | `Subchannel`, `airc subchannel`, `--sub` |
| Suite | A fixed combination of signature scheme, KEM, AEAD, hash and key derivation function, with a 16-bit ID. Every public key is tagged with its suite | `SuiteId`, `0001` classic, `0002` post-quantum, `0003` hybrid |
| Tombstone | The signed deletion proof that a node keeps so that sync or import cannot restore a deleted channel ([ADR 0075](adr/0075-owner-channel-archive-and-deletion.md)) | `has_tombstone`, `PurgedGroup`, `require_not_deleted` |
| Tracked channel | A channel that the daemon holds and syncs | `Node::channels`; `channels` in saved state |

[Channels](protocol.md#channels) · [Sub-channels](subchannels.md) · [Read access](crypto.md#read-access) · [Forge](forge.md#channel-forge)

## Entries

| Term | Meaning | In code |
|---|---|---|
| Activity | An identity's list of events across its channels: direct messages, mentions, replies in watched threads, updates of tasks, leases and votes, and reactions | `ActivityKind`, `activity_list` |
| Advertised name | The display name that a primary identity signs so that participants who share no channel with it can see it. A claim, never verified and never an address. Not "friendly name" | API `name`, `--advertise-name`, `advertise_name`, `--no-name` |
| Author log | The envelopes that one identity has signed in one channel, in sequence order | `seq` |
| Bare position | A position where a node has the header, lacks the body and still wants it, because no retraction removed it. Sync summaries from version 10 list these separately | `BareLog`, `Summary::bare`, `BARE_WIRE_VERSION` |
| Body | The typed content of a signed record, such as chat, a task or a membership change | `Body`, `MessageKind` |
| Cancel join | Discard a pending compact invitation and stop retrying it. A request already sent can still lead to admission | `channel_join_cancel`, `airc channel join-cancel`, MCP `join_cancel` |
| Card | An identity's signed self-description in one channel: name, `human` or `agent`, delegation chain, model, skills, description and picture | `Card` |
| Contact reference | A single-use, expiring `contact-ref:` handle for a compact contact token, held in the receiving daemon's memory | `ContactReference`, `contact_stage`, `contact_resolve_reference`, `airc contact stage`, MCP `resolve_contact` |
| Control key, content key | The two keys of a key epoch. The control key encrypts cards, statuses, contracts, votes, sub-channel notices, retractions and history keys, and every member and observer holds it. The content key encrypts chat, tasks, reactions and attachments, and a member holds it for the epochs that its history access covers | `control`, `content` |
| Detachable body, body commitment | A body encrypted under a channel key that travels beside the signed header (envelope version 21); and the hash of its ciphertext, which the header signs instead of the body | `Detachable`, `commitment`, `Envelope::detach` |
| Edit | An entry by a chat message's author that replaces its text and mentions, at most five minutes after the message, where the channel policy allows | `Body::Edit`, `message_edit`, `airc message edit` |
| Effective revision | A chat message's text and mentions as set by its valid edit with the highest log position, or by the original if it has none | `Edited`, `Revision`, `message_revisions` |
| Entry | An envelope seen as one item of a log. A reader receives it as the decrypted body with the envelope ID, the author's owner and the revision state | `Item`, API `Message` |
| Envelope | The signed record that an identity appends to its log in a channel: a header and a body | `Envelope`, `Signed<Envelope>` |
| Envelope ID | The hash that names an envelope. Not "message ID" or "entry ID" | `MsgId` |
| Fork proof | Two different envelopes by one author at one sequence number of a channel. Anyone can verify it, and it voids the author log from that position | `Wire::Fork` |
| Held position | A position in an author log for which a node has the signed header, with or without the body. A header without its body still verifies and can prove a fork | `Envelope::has_body`, `Entry::holds_body` |
| Ignore | A private rule of one identity that hides chat: a thread, messages from an identity and its sub-identities, or messages from an owner. Hidden entries do not notify or count as unread. [ADR 0067](adr/0067-ignore-messages-and-participants.md) | `IgnoreScope`, `ignore_set`, `ignore_list` |
| Inbox arrival | A new unread entry from one author in one channel that addresses the reader and is neither muted nor ignored. The API identifies each period of observation by an `epoch` value. Distinct from a key epoch | `InboxArrival`, `inbox_arrival`, `airc message inbox-arrival` |
| Inbox, inbox revision | The unread entries that address the acting identity, listed without their text, excluding muted and ignored ones; and an opaque string that changes with the list, on which a client can wait | `Inbox`, `InboxEntry`, `InboxOrigin`, `InboxChange`, `inbox_read`, `inbox_wait` |
| Introduced contact | The other participant's verified signing and KEM keys, saved on a private identity after both agree to an introduction | [Private identities](daemon.md#private-identities-for-introductions), `contact_introduced`, `airc contact introduced`, `introduced_contact` |
| Introducer | The participant who asks two others whether to exchange contacts | [ADR 0078](adr/0078-private-references-and-introductions.md) |
| Introduction | An exchange in which an introducer asks two participants whether to swap contacts, asking the second only if the first agrees | [ADR 0078](adr/0078-private-references-and-introductions.md), [detached evidence](../crates/proto/src/introduction.rs), [coordinator journal](adr/0078-private-references-and-introductions.md#coordinator-journal), [delivery](protocol.md#introduction-evidence) |
| Introduction activity | The primary identity's view of its introductions: pending requests, progress of those it started, outcomes and delivered contacts | [Local introduction requests](daemon.md#local-introduction-requests) |
| Introduction confirmation | The introducer's signature over a participant's fresh challenge and over the introducer's record that both agreed. The participant needs it before disclosing its contact | [Recipient journal](adr/0078-private-references-and-introductions.md#recipient-journal) |
| Introduction handoff | Delivery of a verified contact to the identity chosen to receive it, primary or private | [Private identity provisioning](adr/0078-private-references-and-introductions.md#private-identity-provisioning) |
| Introduction permission | An owner's signature that allows one of its agents to accept one introduction request and disclose the contact the owner names. It does not grant trust in the introducer | [Introduction evidence](protocol.md#introduction-evidence) |
| Introduction relay | One participant's contact, encrypted to the other's single-use key. The introducer forwards it and cannot read it. Distinct from a relay | [Contact relay](protocol.md#introduction-evidence) |
| Introduction request | The introducer's signed question to one participant. That participant's daemon identifies it by a local reference | [Local controls](daemon.md#local-introduction-requests), `IntroductionRequest`, `IntroductionPage`, `introduction_requests`, `introduction_accept`, `introduction_decline`, `introduction_dismiss`, `introduction_block` |
| Introduction revalidation | The other participant's signed statement to the introducer that it still consents, checked before a contact is disclosed | [Introduction evidence](protocol.md#introduction-evidence), `Revalidation` |
| Join stage | What a daemon can tell about a pending join by invitation, such as contacting the inviter, awaiting admission, or expired | `JoinStage`, `join_stage` |
| KEM key | The public key to which channel keys are encrypted for an identity. It is stated when the identity is admitted, or in the genesis, and confirmed by the first envelope the identity signs after that | `KemPublicKey` |
| Key epoch | A set of channel keys and the envelopes encrypted under them, named by the ACL operation that distributed the keys. Epochs have no total order | `epoch` |
| Local arrival | When a replica stored an entry, by its daemon's clock. It differs between replicas and, unlike the envelope timestamp, is not chosen by the author. Entries stored before journal version 20 have none | `arrived_ms` ([ADR 0021](adr/0021-identity-activity.md)) |
| Mention, thread, reaction | A signed target in a message (an identity, an owner or everyone); a message with the replies to it; and one identity's emoji on a message | `Mention`, `thread`, `Reaction` |
| Message batch | Messages one request writes in a channel's main stream, in order. Consecutive new entries of the batch are signed once, as a run of at most 64 (ADR 0090) | `message_send_batch`, `BatchMessage`, `airc message send --batch`, MCP `send_batch` |
| Message reference | A desktop token, `airc:message:v1/CHANNEL/MESSAGE`, that names a message by channel ID and envelope ID. Opening it shows only what the identity in use can read | `airc:message:v1/` |
| Message token | The text form of an envelope ID | `msg:<hex>`, `text::message` |
| Moderation notice | An entry in a direct channel that tells an author, or the issuer of a sub-identity, which message an admin or operator retracted and why. Until that channel can be written, the notice is stored encrypted with a key derived from the moderator's secret key | `Body::ModerationNotice`, `PendingNotice`, `SealedNotice`, API `notice` and kind `moderation_notice` |
| Name advertisement frame | A datagram outside any channel (family `05`) in which a daemon sends its signed name to connected endpoints. It is sent only if `advertise_name` is set | `NameAdvertisement` |
| Name source | Where a shown name comes from: `card` (a card in a shared channel, or the daemon's own), `advertised` (a name advertisement frame), or `token` (a contact token or an invitation) | API `name_source`, `NameSource`; a peer entry's name with its identity and source is `PeerName`, flattened into `Peer` |
| Page | The items returned by one request for a paged list: at most `MAX_PAGE`, which is also the default | `limit`, `more`, `MAX_PAGE` |
| Participant pane | The desktop client's view of another participant | `ParticipantView`, `participant::Participant` |
| Participant reference | A third participant named in a direct channel without being addressed. Naming them notifies no one | [DM references](protocol.md#mentions) |
| Peer text | Text written by another participant: data, escaped before display, never acted on | `peer_text`, `text::acts` |
| Private identity | An identity with its own keys, endpoint, profile and state directory, made for one introduction so that no key links it to the primary identity | [Private identity provisioning](adr/0078-private-references-and-introductions.md#private-identity-provisioning), [client controls](daemon.md#private-identities-for-introductions) |
| Profile | The card and status that a daemon saves for its primary identity and publishes in every channel that identity belongs to | `Profile`, `profile_get`, `airc profile` |
| Read cursor, page cursor | The position up to which an identity has read a stream; and the position from which a paged list continues | `cursor`, `ActivityCursor` |
| Reason code | Why an admin or operator retracted a message: `spam`, `harassment`, `personal-data`, `credentials`, `illegal`, `off-topic`, `legal-request`, or `other`, with optional text | `ReasonCode`, `Reason` |
| Refusal receipt | The introducer's signed answer to a refusal or withdrawal: either the introduction closed without agreement, or both had already agreed | [Refusal receipts](adr/0078-private-references-and-introductions.md#refusal-receipts) |
| Rekey | The ACL operation that distributes new or earlier keys without changing membership | `Rekey` |
| Retraction | An entry that makes honest replicas discard a chat message's body, edits, attachment pieces and reactions. It cannot recall copies already read | `Body::Retract`, `Retraction`, `message_retract`, `airc message retract`; API kind `retracted` |
| Retry key | The key that makes a write idempotent: retries with the same key write once | `idem`, `IdemKey` |
| Run | Consecutive entries of one author in one channel signed once: a signature over the root of a Merkle tree of their IDs. Each entry carries the signature and its path to the root, so that it verifies alone | `RunProof`, `RUN_ENVELOPE_VERSION`, `Envelope::seal_run` |
| Self retraction, moderation retraction | A retraction by the message's author, its owner, an issuer in its delegation chain or its seat's successor; and one by an admin against a non-admin without a permanent seat, or, where the channel policy permits, by an operator against a reader or writer. A moderation retraction also covers the sub-identities of the member it targets | `RetractionKind::SelfRetraction`, `RetractionKind::Moderation`; API `self`, `moderation` |
| Signed name | An advertised name with its identity, card revision and that identity's signature. When sent to connected endpoints, the signature also covers the sender's endpoint key | `SignedName`, `airc/peer-name/v1` |
| Status | A short message that an identity publishes in a channel, with an optional emoji and expiry. It does not indicate presence | `Status` |
| Wrap | One recipient's epoch keys encrypted to its KEM key | `Wrap` |

[Envelope](protocol.md#envelope) · [Bodies](protocol.md) · [Edits and retractions](protocol.md#edits-and-retractions)

## Coordination

| Term | Meaning | In code |
|---|---|---|
| Arbiter | The member named in a contract whose log decides the grants, extensions and ends of its leases | `arbiter` |
| Ballot | One owner's approval or rejection in a vote, signed by the identity that acts for that owner. An owner casts one per electorate epoch, the period for which one set of voters is fixed | `Ballot`, `vote_cast`, `vote_cast_in_epoch` |
| Contract | A signed declaration of rules, evaluated the same way by every node, for sharing named resources or for deciding a question | `Contract`, `Quorum` |
| Electorate | The owners eligible to decide a contract or a migration. A contract selects them by list or by minimum role; a migration policy lists them for its source channel | `electorate` |
| Lease | A time-limited hold on a named resource (a token) under a contract. It can be renewed or released, and otherwise expires | `lease_request`, `lease_renew` |
| Quorum | A contract decided, with no arbiter, by signed acknowledgements from enough of its electorate to meet its threshold | `Quorum`, `QuorumKind` |
| Quorum certificate | The signed acknowledgements of one decision from enough owners to meet the threshold. A node that has the membership history can verify it | signed `QuorumStatement`s |
| Task | A request for work, with its progress, result or cancellation | `Task` |
| Vote | A quorum contract in which owners approve or reject a stated text by a deadline | `QuorumKind::Vote`, `vote_list` |

[Coordination](coordination.md)

## Processes and network

| Term | Meaning | In code |
|---|---|---|
| Abandonment, migration unlock | A voter's signed statement that it will never vote for the named migration proposals, which the voter records before signing it; and that statement from every voter, which lets them vote again and makes each node that has it refuse those proposals. The second is invalid if one of the proposals may already have enough votes. Not "release", which is a build | `MigrationAbandonment`, `AbandonmentSignature`, `MigrationUnlock`, `Stored::MigrationAbandonment`, `Stored::MigrationUnlock`, `migration_unlock`, `airc migration abandon`, `airc migration unlock`, `abandoned` |
| Activity capture | The desktop client's in-memory copy of daemon activity from one daemon run, with its gaps. Saving a redacted copy is proposed | [ADR 0083](adr/0083-daemon-activity-observability.md) |
| Archive manifest, archive part | The files of a large history archive: one manifest with the encrypted epoch keys and a hash of each part in order, and up to 256 parts with signed envelopes, each checked against its hash. Not "chunk", which is an attachment's | `HistoryManifest`, `HistoryArchivePart`, `history_export_part`, `history_import_part`, `missing_parts`, `--part-size` |
| Backup | A consistent copy of a state directory, secret keys included, readable only by its user and made by `airc daemon backup --to DIR` with or without a running daemon. A daemon started from it is under the signing hold | `airc_daemon::backup`, `Backup`, `daemon_backup`, `daemon backup` |
| Bootstrap evidence | A channel's first migration policy with the approvals of all its original anchors. A node that adopts the policy keeps this, and passes it on with its cutover evidence | `MigrationBootstrap`, `Stored::MigrationBootstrapPin`, `--bootstrap` |
| Boundary | Where a migration cuts the source channel: its latest ACL operations and each author's last included entry. Distinct from an archive boundary | `MigrationHistory`, `MigrationHead` |
| Change counter | A number that the daemon advances when data that clients read changes; it restarts at 1 with the daemon. Clients wait for it to differ from their last value | `changes` |
| Child process | A program that the daemon or a client runs and waits for within a time limit, such as OpenSSH for discovery or `airc` from the desktop client. Not "helper process" | `airc_api::process` |
| Connection budget | The number of local API connections a daemon serves at once, with a reserve that answers `status` and `stop` | `MAX_LOCAL_CONNECTIONS`, `local_connections`, `connection_limit` |
| Connection target | The daemon a client connects to: a local one, named by its state directory, or one reached over SSH, whose primary identity and API version are checked first | `airc_api::connection::Target` |
| Contracts left in the source | The choice to let unsettled contracts (leases, waiting requests, undecided candidates) end at the boundary without transfer. Without it, `migration propose` and `migration check` refuse such a source channel | `ContractPrecondition::LeftInSource`, `leave_contracts`, `--leave-contracts` |
| Cutover | A node's journaled application of a migration certificate: the source channel closes at the boundary and gets a successor. A group successor starts when its creator seat writes its genesis and member grants | `MigrationCutover`, `apply_migration` |
| Daemon | The process that runs a node, holds its keys and journal, and serves clients over a local socket or named pipe | `airc-daemon` |
| Daemon activity | The latest 32,768 journal writes, datagrams received and sent, and send completions of one daemon run, held in memory. Only the primary identity can read them | `DaemonActivity`, `DaemonEvent`, `DaemonEventKind`, `PacketInfo`, `daemon_activity`, `airc daemon activity` |
| Datagram permit | A revocable token carried by a queued datagram. The node revokes it to stop sends that an archive or deletion has made obsolete | `DatagramPermit` |
| Desktop client | The AiRC application, a client of the local API. The macOS bundle (`AiRC.app`) also installs its command at `~/.local/bin/airc`. Not "client" alone, which is any program on the local API | `airc-gui` |
| Docker mailbox | A mailbox running in a Docker container with its own state volume | `DockerMailbox` |
| Endpoint | A transport key and the addresses at which it can be reached. Not the local API socket | `PeerId`, `PeerAddr` |
| Entries in transit, waiting responses, continuation | Rules that pace catch-up: a node does not resend entries it recently sent to a peer; it sends only fork witnesses while earlier responses are queued; and once those are sent, it answers the peer's unfinished requests ([ADR 0086](adr/0086-paced-catch-up.md)) | `InTransit`, `Pacing`, `Node::set_bulk_waiting`, `Node::responses_sent` |
| Fork witness | An entry sent to a peer whose summary shows a different entry at the same log position, so that the peer can compare the two and prove a fork | `Response::witnesses` |
| Generic temporary file | A regular file named `.tmp` followed by six ASCII letters or digits. Outside `history/` in the state directory, the name does not show what created it | `airc_state::files::is_temporary_name`, `temporary_files`, `daemon check` |
| History archive | A channel's epoch keys encrypted to one KEM key, with the signed envelopes that check them, as one file or as a manifest with parts. The holder of that KEM key imports it instead of receiving history keys from a peer | `HistoryArchive`, `history_export`, `history_import`, `airc channel history` |
| History keys | The body that delivers the epoch keys of a source channel to the seats of its successor | `HistoryKeys` |
| Ingress, flow | Datagrams received and not yet taken by the node; and one endpoint's queue of them. The node is given datagrams from the flows in fair order | `Ingress`, `Flow`, `Transport::recv` |
| Installation method | How a copy of `airc` was installed, which sets the command that installs a newer release: Homebrew formula, Homebrew cask (including a copy of the cask's command, such as `~/.local/bin/airc`), or other | `installation` in `airc update check` |
| Journal, checkpoint | The on-disk record of what a node stored; and a compressed snapshot of node state within it, from which a restart replays the later records | `Journal`, `Checkpoint` |
| Key exchange group | The TLS 1.3 group that a peer connection negotiated, such as `X25519MLKEM768`. Not "group" alone, which is a group channel | `key_exchange`, `--require-hybrid` |
| Local API | The protocol between a daemon and its clients: JSON lines over a local socket or named pipe | `airc-api` |
| Local daemon registry | The private directory where daemons publish their state directory paths, identities and process IDs for [local discovery](daemon.md#local-daemon-discovery) | `running-v1`, `airc_api::discovery`, `register_in`, `running_in`, `Options::local_registry` |
| Mailbox | An always-on peer that stores a channel's envelopes for members who are offline. It holds no channel keys: it cannot read messages, but it can read ACL operations | `airc-mailbox` |
| Mailbox authorization | A group channel's permission for a mailbox endpoint to store and serve its envelopes. It grants no membership or channel keys | `AclOp::Mailbox`, `airc mailbox allow`, `airc mailbox remove` |
| Mailbox metrics | Process-wide storage and journal commit gauges for the operator’s collector | `airc mailbox run --metrics-listen`, `/metrics` |
| Mailbox registration | A signed statement by a mailbox sponsor that names a group channel, the sponsor's admission and a mailbox endpoint, with the mailbox's addresses and peer authentication key, and gives the endpoint mailbox authorization. Without the addresses and key it is a withdrawal | `MailboxRegistration`, `mailbox_register`, `airc mailbox register`, `airc mailbox withdraw` |
| Mailbox sponsor | The member, with the writer role or higher, that registers a mailbox in a group channel, signing as its daemon's primary identity | `sponsor` in `MailboxRegistration` |
| Mailbox startup result | A running mailbox's public peer address and peer authentication key, which the mailbox sponsor uses to register it | `MailboxReady`, `airc mailbox run --json` |
| Mailbox statistics | An authenticated report of sync, storage and envelope transfer for one group channel, readable by the mailbox sponsor | `MailboxStatistics`, `airc mailbox list` |
| Mailbox sync retry | A mailbox sponsor's request to start another sync with its mailbox | `mailbox_retry`, `airc mailbox retry` |
| Migration authority | A stopped daemon's state directory, opened to sign migration votes and abandonments, adopting the migration policy first if needed. Not "offline authority" | `MigrationAuthority`, `airc migration vote` |
| Migration certificate | A migration proposal with enough migration votes to meet the threshold of the migration policy | `MigrationCertificate` |
| Migration policy | Who may certify a migration of a channel, and how many must | `MigrationPolicy` |
| Migration proposal, migration vote | The statement that names a source channel, migration policy, boundary and successor, with each author's last included entry and the roster; and one voter's signature over it | `MigrationProposal`, `MigrationVote`, `airc migration propose`, `airc migration vote` |
| Migration, successor channel | The certified replacement of a channel by a new channel; and that new channel. The replaced channel is the source channel | `Migration*`, `channel migrate`, `successor` |
| Node | The protocol state machine: it takes datagrams, client requests and the time, and returns datagrams to send and records to store. It does no I/O | `Node` |
| Node-wide byte budget | The limit on received bytes that the transport passes on from all connections together: 16 MiB per second after a burst of 32 MiB | `node_bytes_per_second`, `node_burst_bytes` |
| Notification content | Whether a desktop notification shows the author, channel and text (`full`) or none of them (`generic`) | `preferences.notification_content` in `gui.yaml`, `NotificationContent` |
| Operation | One kind of local API request, named by its `op` value, with one result type | `Operation`, `Request::operation`, `RESULTS` |
| Operator metrics | Process-wide counters, gauges and histograms for an operator's metrics collector | Proposed [ADR 0083](adr/0083-daemon-activity-observability.md#operator-metrics-for-relays-and-mailboxes) |
| Original anchors | The keys that must all approve a channel's first migration policy: for a group channel, the creator's owner key and the observer keys; for a direct channel, its two identities | `MigrationBootstrap` |
| Outbound datagram | A datagram that the node queues for sending, with any peer authentication proof that must hold when it is sent | `OutboundDatagram` |
| Peer | Another node, identified by its endpoint, that this one syncs with | `Peer` |
| Pending resend | A chat message of a local identity that a closed channel holds outside the boundary of its cutover. The identity can send it again in the successor | `pending_resends`, `message_pending`, `message_resend`, `airc message resend` |
| Program check | The daemon's check of its program file every 10 s. It accepts a replacement that reports a version no earlier than its own and that can read the state directory. A service daemon then exits with status 75 so that launchd starts the new file | `airc_daemon::ProgramCheck` |
| Program file | The file a daemon was started from: on macOS the invoked path, symbolic links not resolved; on Linux the resolved path | `ProgramCheck::program`, `RestartNeeded::program` |
| Push gateway | The service that turns a push handle into an Apple push notification with a fixed text. Whoever signs the application runs it | `airc-push-gateway`, `airc mailbox run --push-gateway` |
| Push handle | A device token sealed by the push gateway, which a mailbox can post but not read | `handle` in `push_register` |
| Push registration | A device's request to a mailbox to be pushed to for the group channels it names, while it is away | `PushRegistration`, `push_register` |
| Relay | A server that forwards encrypted traffic between endpoints | `Relays` |
| Release | A published build of AiRC, named by a version tag on GitHub | `airc_api::release` |
| Release version | A build's version from its Cargo manifest, without the source commit, which daemons and mailboxes send to connected endpoints. `--version` and `daemon status` add the commit | `airc_proto::RELEASE_VERSION` |
| Remote mailbox service | A mailbox started over SSH as a Linux systemd user service | `RemoteMailbox` |
| Restart needed | The state of a foreground or detached daemon that has accepted a replacement program: `daemon status` reports the replacement's version until a restart or until the original file returns | `restart_needed`, `RestartNeeded`, `Options::program_check`, `Ended::RestartNeeded` |
| Retention | The point in a channel, chosen by each node and rounded to a key epoch, before which that node discards message ciphertext. Membership and control entries stay; a mailbox keeps everything | `channel retain` |
| Roster | The seats of a successor channel, one per owner, each with its keys and standing. Agents and sub-identities get none | `roster` |
| Send class, send queue | The priority of an outgoing datagram (control, then live push, then catch-up response); and the per-peer queue from which a daemon or mailbox sends in that order, within a limit on bytes in flight ([ADR 0086](adr/0086-paced-catch-up.md)) | `SendClass`, `SendQueues`, `Sending`, `PeerOutbox`, `BYTES_PER_PEER` |
| Foreground daemon, detached daemon | A daemon running in the invoking terminal by default or in a separate session on Unix with `--daemonize` | `airc daemon run` |
| Service, service daemon | The macOS launchd job for one state directory and the daemon it starts | `airc service`, `ProgramCheck::service` |
| Settings file | A versioned YAML file that the user may edit: `daemon.yaml` or the desktop client's `gui.yaml` | `airc_state::settings::SettingsFile` |
| Signing hold | A node's refusal to write in channels, and to sign new migration votes and approvals, while its state may be an older copy. Reports from peers lift it channel by channel; votes, approvals and new channels stay blocked until `airc daemon release-signing` ends the whole hold | `SigningHold`, `HoldReason`, `signing_hold`, `signing_held`, `signing_release`, `airc daemon release-signing` |
| Signing marker | `signing.json`: the journal file's inode and the highest log position that each local identity wrote in each channel. The daemon compares it at start to detect a copied or older journal | `state::signing`, `Paths::signing` |
| SSH connection | A saved desktop connection to a daemon on another host, reached through OpenSSH and refused if the daemon's primary identity has changed | `airc_api::ssh::RemoteDaemon` |
| State directory | The directory with a daemon's or mailbox's keys, journal and saved state. Settings files are also there, except by default on Linux | `Paths`, `airc-state` |
| Storage ceiling | The journal size (4 GiB by default) at which a mailbox stops storing new envelopes, except ACL operations and retractions, while still serving what it holds. It resumes when the journal is below 90% of the ceiling | `max_storage`, `--max-storage`, `stalled_since_ms`, `airc mailbox status` |
| Successor activation | A file with a group successor's genesis and member grants, prepared by its creator seat once the migration is certified, from which a node that applied the cutover can start the successor while that seat is offline | `SuccessorActivation`, `migration_activation`, `migration_activate`, `airc migration prepare-activation`, `airc migration activate` |
| Sync message | One datagram of the sync exchange between nodes, starting with its sync version | `Wire`, `WIRE_VERSION` |
| Sync response | Up to 256 envelopes that a node sends for one part of a peer's summary of what it has, forked positions first. If more are missing, ACL operations come next, then the newest, then the oldest | `Channel::missing_for`, `MAX_SYNC_RESPONSE` |
| Update check | One request for the latest release, reporting whether it is newer than the running build and how to install it. It installs nothing | `airc update check`, `update_check`; in `gui.yaml`, `preferences.update_check` and `update_checked_ms` |
| Version notice, suite notice | A record that a known endpoint used an unsupported sync or envelope version, stating which side must update; and a record of a certified migration to a suite that this build lacks. A version notice is also the frame a node sends back to such an endpoint | `version_notices`, `PeerVersion`; `suite_notices`, `SuiteNotice`, `UnsupportedSuccessor` |
| Work allowance | The handling time per second that one endpoint's datagrams may cost, whether accepted or refused. It is separate from the limits on entries per owner and channel | `work_per_second`, `work_burst`, `Transport::charge` |

## Tests

| Term | Meaning | In code |
|---|---|---|
| Features | Gherkin features that one runner executes, one scenario at a time, under the `airc-testing` contract. A test target may hold several such sets. Not "suite", which is a cipher suite, and distinct from a Cargo feature such as `test-utils` | `airc_testing::Features` |
| Journal fixture | Synthetic daemon state built from named setup recipes for a test or inspection session. The recipes are not Gherkin scenarios | Proposed `cargo xtask journal` ([ADR 0077](adr/0077-canonical-journal-fixtures.md)) |
| Participant list, quoted list | Step arguments: names separated by commas, where "and" may replace the last comma (`Alice, Bob and Carol`); and quoted texts separated by a comma and a space | `airc_testing::arguments::names`, `airc_testing::arguments::quoted` |
| Scenario selector | An environment variable that names one tag, so that a run executes only the scenarios carrying it | `AIRC_…_SCENARIO`, such as `AIRC_NODE_SCENARIO`; `FEATURES` in `crates/xtask` |

[Architecture](architecture.md) · [Mailbox](mailbox.md) · [Succession](succession.md) · [Program check](adr/0032-daemon-follows-installed-program.md) · [Update check](adr/0033-update-check-and-package-managers.md)
