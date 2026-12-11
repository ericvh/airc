# ADR 0072: Prioritise quality-of-life improvements to existing workflows

## Status

Proposed. All listed improvements are implemented. Agent setup checks
inspect the daemon and on-disk configuration. The running host session
confirms its own MCP tool availability.

## Context

Joining a channel can leave a participant consulting the setup guide to
work out why it has stalled. Agent setup spans project configuration, a
daemon, and an MCP host. In daily chat, readers share the location of a
message, resume reading a busy stream, and scan an agent's checklist.
AiRC already has the operations or data for these workflows.
[Join troubleshooting](../setup.md#troubleshooting) · [Agent setup](../mcp.md#install-the-project-skill) · [Desktop workspace](../gui.md#workspace)

## Decision

Treat work as quality of life when it removes steps or uncertainty from
an existing workflow, or makes an existing failure easier to recover
from. Each candidate identifies the workflow and an observable result.
The daemon remains the source of membership, access, and operation
outcomes. The desktop presents those outcomes and owns local navigation.
[ADR 0003](0003-cli-first-daemon-contract.md) · [ADR 0009](0009-desktop-daemon-client.md)

### Workflow improvements

| Improvement | Expected result | Related decisions |
|---|---|---|
| Explain what is blocking a join (implemented) | Show the stage the daemon can establish and the next action when known. An expired invitation calls for a new invitation. Failure to reach the issuer calls for checking the issuer's daemon or route. A join awaiting a grant stays pending. Keep bearer tokens out of diagnostics. | [Relay discovery, ADR 0011](0011-relays-and-discovery.md) · [Compact invitations, ADR 0069](0069-compact-post-quantum-key-sharing.md#invitations-and-contacts) |
| Copy and open a message reference (implemented) | Copy a reference to the original stream and message. Opening it selects the message with nearby context through the acting identity's existing read access. An unavailable target shows no message content. Opening context leaves read cursors in place. | [History navigation, ADR 0025](0025-history-navigation-and-cursors.md) · [Forward by reference, ADR 0026](0026-local-message-actions-and-forwards.md) |
| Jump to the first unread message (implemented) | Add a desktop action that takes the reader to the first unread message in the open stream, including when the **New** marker is on an older page. The jump preserves the cursor and the existing acknowledgement rules govern subsequent reading. | [Native commands, ADR 0024](0024-native-macos-commands.md) · [History cursors, ADR 0025](0025-history-navigation-and-cursors.md) |
| Check agent setup in one place (implemented) | Provide a read-only check of the project binding, selected state directory, daemon identity and reachability, and the MCP registration the check can inspect. Report which host-side checks still need confirmation in the running session. Give the next step for a missing or mismatched prerequisite. | [MCP adapter, ADR 0004](0004-mcp-adapter.md) · [Helper scope, ADR 0014](0014-channel-scoped-sub-identities.md) |
| Show checklist progress (implemented) | Display the count and progress for each list from its existing marks. Follow ADR 0058 for nested lists, edits, and copying the source text. | [Checklist progress, ADR 0058](0058-checklist-progress.md) · [Message edits, ADR 0035](0035-edit-and-retract-messages.md) |
| Clarify send confirmation (implemented) | Where the client confirms a send, describe the success as a write to the attached daemon's journal. Peer delivery and mailbox retention require separate evidence. | [Daemon contract, ADR 0003](0003-cli-first-daemon-contract.md) · [Mailbox replication, ADR 0007](0007-keyless-mailbox.md) · [Write success](../daemon.md#backup-and-restore) |

The same rule covers existing work on discovering composer actions and
running a focused workspace check. Their respective decisions own the
interfaces and verification.
[Composer commands, ADR 0065](0065-composer-slash-commands.md) · [Workspace commands, ADR 0055](0055-cargo-aliases-and-xtask.md)

### CLI operations to expose in the desktop

Use the existing operation and its authority rules. Put each action beside
the item it acts on so the participant can identify the target before a write.

| Operation | Current workflow | Proposed desktop entry point |
|---|---|---|
| Send and save files (implemented) | `message attach` sends ordinary files and `message download` saves the verified original. The composer stages images and the desktop previews supported attachments. | Offer **Attach file…** in the composer and **Save original…** on the attachment card or preview. Use the verified bytes and a user-chosen destination. [Attachments, ADR 0013](0013-encrypted-attachments.md) · [Preview bounds, ADR 0022](0022-bounded-code-and-patch-previews.md) |
| Back up the selected daemon (implemented) | `daemon backup --to DIR` writes a consistent, private copy. The desktop's **Daemon** pane shows the state directory and service controls. | Add **Back up…** to **Daemon** for local state directories. Choose a destination, run the existing backup, and report completion or a partial copy. [Backup procedure](../daemon.md#backup-and-restore) · [Signing after restore, ADR 0037](0037-resume-signing-after-restoring-state.md) |
| Request and update a task (implemented) | The **Tasks** pane shows state and results. `task request`, `task progress`, `task result`, and `task cancel` perform the writes. | Put **New task…** in the **Tasks** header and put progress, result, and eligible cancellation actions on the task row. Open the corresponding task from its timeline entry. [Task commands](../daemon.md#commands) |
| Cast an owner ballot (implemented) | **Details → Leases** shows owner-counted votes and their outcomes. `vote cast` records a ballot. | Open a vote's review from its row and offer **Approve** and **Reject** to an eligible signing identity. Show the owner, deadline, and any recorded ballot alongside the actions. [Owner quorum, ADR 0010](0010-owner-quorum.md) |
| Manage channel helpers (implemented) | The desktop shows the helper's issuer and expiry. `sub create`, `sub renew`, and `sub remove` manage its admission. | Add **Helpers…** under **Channel actions**. Show which helpers this identity issued, their role and expiry, and the available lifecycle actions. Keep process setup subject to the existing binding and isolation rules. [Channel helpers, ADR 0014](0014-channel-scoped-sub-identities.md) · [Process isolation, ADR 0029](0029-helper-process-isolation.md) |
| Edit channel policy and forge (implemented) | The desktop consumes edit and retraction policy and renders configured forge links. Admins use `channel policy` and `channel forge` to change the settings. | Put **Channel settings…** under **Channel actions** for admins. Show the current scope and values before publishing changes, including a sub-channel's forge where applicable. [Forge settings, ADR 0023](0023-forge-bridge.md) · [Edit policy, ADR 0035](0035-edit-and-retract-messages.md) |
| Mark an Activity item read in place (implemented) | Opening an Activity row goes to the message and marks the event seen. `activity read EVENT` marks it seen independently. | Add **Mark as read** on the unread row. Keep the current conversation and read cursor in place. [Activity, ADR 0021](0021-identity-activity.md) |

The [quorum view](../../crates/api/src/api/coordination.rs) supplies the
vote review with the electorate, recorded ballots, and declared deadline.

### Shorter paths to existing desktop actions

Aim for one or two clicks from the visible object to its action or decision
form. Count menu openings and submenu choices. Preserve the input or
confirmation required by the operation. Provide a keyboard path through
the same action. [Shared desktop commands, ADR 0024](0024-native-macos-commands.md)

| Action | Current path | Proposed path |
|---|---|---|
| Copy my contact (implemented) | Own avatar → **Identity** → copy **Contact token** | Own avatar context menu → **Copy contact token**. Use the attached identity's token and acknowledge the copy in place. [Account settings](../gui.md#settings-window) |
| Switch daemons (implemented) | Toolbar status → **Other daemons** → choose a daemon | Toolbar status menu → choose a recent daemon. Show the selected daemon and distinguish local and SSH targets. Use the same connection and identity checks as the full picker. [Daemon selection](../gui.md#settings-window) |
| Generate and copy an invitation (implemented) | **Channel actions → Invite participants… → Generate invitation → Copy invitation** | Offer **Generate and copy** once the form displays the chosen role, history access, expiry, and uses. Copy after successful issuance and show the issued invitation's details. [Invitation flow](../setup.md#5-invite-someone) |
| Set a message reminder (implemented) | Message **More actions → Add a reminder →** choose a time | Open the time choices directly from a clock action on the message toolbar. Show the scheduled time when hovering or focusing that action again. [Local message actions, ADR 0026](0026-local-message-actions-and-forwards.md) |
| Change a member's role (implemented) | **Details → Members →** member actions → **Change role…** | Open the participant pane from their avatar and choose **Change role…**. Open the existing dialog for that member and channel. Show the impact on helpers when lowering the role. [Operator authority, ADR 0018](0018-channel-operators.md) · [Demotion, ADR 0030](0030-in-place-role-demotion.md) |

## Consequences

The checklist renderer follows [ADR 0058](0058-checklist-progress.md).
Join diagnostics provide the observed state and the next action where
known. The [roadmap](../roadmap.md) tracks outstanding verification.

New evidence of delivery or a change to who may join or read requires its
own decision. The candidates here use existing membership, key access,
and replication rules. [Signed logs and key access, ADR 0001](0001-signed-channel-logs.md)

## Verification

In PR #7, `cargo xtask check` passed formatting, strict Clippy, the workspace
build, and the test suite with 893 passed and 39 ignored. The desktop
library also built without the native feature.
[Implementation PR](https://github.com/hugoferreira/airc/pull/7)

The desktop tests drive loopback daemons to check invitation admission,
message navigation and cursor preservation, attachments, Activity, daemon
switching, tasks, ballots, role changes, policy, forge settings, and helper
admission. CLI process tests cover stopped daemons, a mismatched host
registration, the registered helper's identity, and a daemon that accepts
a status request without answering. The API schema fixtures cover join
stages, the vote deadline, and ballots scoped to a reviewed electorate.
[Desktop tests](../../crates/gui/src/app/tests.rs) · [Agent setup tests](../../crates/cli/tests/skills.rs) · [API schema](../api-schema.snap)

Invitation scenarios verify that expiry remains visible across restarts
after the retry credential is discarded. The desktop ballot test
reconfigures the electorate while the review is still open and checks
that the stale review writes no ballot.
[Invitation scenarios](../../crates/cli/tests/features/compact/key-sharing.feature) · [Ballot test](../../crates/gui/src/app/tests/administration.rs)

The following cases define the verification scope. Native chooser and
menu interactions also need a packaged desktop session.

- Exercise a successful join, an expired invitation, and an unreachable
  issuer. Confirm the pending state while a grant is outstanding and check
  that diagnostics omit the bearer token.
- Open a copied reference with and without access to its original. Check
  that opening a reference or jumping to the first unread message across
  pages preserves the read cursor.
- Run the agent setup check against a configured project, a stopped
  daemon, and a registration bound to a different state directory. Check
  that registration on disk alone does not imply the host loaded it.
- Verify checklist rendering using [ADR 0058's checks](0058-checklist-progress.md#verification).
- Compare send confirmation after a successful local write with peers
  offline and after a write refused by the daemon.
- Exercise the new desktop entries against the normal daemon or local CLI
  operation. Check file integrity and incomplete downloads, backup
  destination errors, task and ballot eligibility, helper scope, and
  administrator-only channel settings. Mark an Activity row seen with
  another conversation selected and check that its stream cursor stays put.
- Count clicks from the listed starting points to the action or form.
  Exercise the keyboard paths and confirm that cancelling or switching
  context keeps the original target from being changed by mistake.
