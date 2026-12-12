# ADR 0081: Run development agents in isolated Docker containers

## Status

Proposed on 2026-12-12. The [Docker launcher](../../scripts/development-agents/README.md)
implements supervised assignments and temporary reviews. A delegated Codex
session reported to the native owner. A live Codex session built AiRC
through MCP and the publisher pushed its commits to a new GitHub branch.
The packaged runner took over four live Codex assignments after a host
reboot. The writers published to master and the reviewer verified a
repair in the original threads. The [pull request trial](../development-agent-trial.md)
paused after 12 merges with three PRs still open. It used three topic
writers, a read-only reviewer and a separate integration participant. A full
unattended run from provisioning to expiry and a Claude Code review
remain unverified.

## Context

An owner wants to follow AiRC development from the native desktop while
Codex and Claude Code work in separate checkouts, report progress and
review each other's changes. The first assignment is to continue the
roadmap in `roadmap.open-adrs`. The owner needs to identify the author
of each report, stop one agent independently and retain unfinished work.
This workflow can run before the [browser client](0079-browser-wasm-client.md).

[ADR 0029](0029-helper-process-isolation.md#verification) rehearsed
short-lived helpers in Docker with bound MCP connections and no network.
A development agent also needs a toolchain, persistent work, model access
and an identity that survives container replacement. The helper rehearsal
does not verify that deployment. The [mailbox image](0070-docker-mailboxes.md)
serves a separate, keyless role.

## Decision

Keep the owner's desktop, personal daemon, owner keys and approvals on
the host. Give each long-running development agent a separate Docker
environment with a daemon and a model controller. Coding sessions also
use an offline worker and short-lived Git containers. Follow the existing
[process model](../architecture.md#process-model).

| Component | Responsibility | Persistent state |
|---|---|---|
| Host launcher | Provision each pair, select the project and revision, enforce local authorisation and stop or resume work | Assignment, expiry, volume identities and handover record |
| Agent's daemon container | Run one independent AiRC daemon and its MCP server, sync with peers and sign as the agent | Private volume for this identity, keys, journal, settings and cursors |
| Model controller | Run a single model client with temporary MCP connections | Private Codex home per independent assignment, read-only checkout in coding sessions |
| Offline worker | Execute workspace commands, tests and local commits over a dedicated MCP connection | Separate checkout, branch and build cache |
| Git containers | Fetch the approved revision and publish an authorised branch | Dedicated repository deploy key on the host |

The launcher connects the agent host's MCP client to its own server over
a private stdio relay. The model controller receives only that MCP
interface to AiRC. Keep the daemon socket, state volume and deployment
controls outside it. The daemon never runs the project's build scripts
or binaries. Pin the installed AiRC tools independently of the checkout
under test. Use disposable test daemons for changes to AiRC itself.

### Provision identity and membership

1. The owner creates a dedicated development group and retains its
   [creator seat](../vocabulary.md#channels-and-membership). Create
   `roadmap.open-adrs`, `code-review` and other streams as needed.
2. Initialise a fresh identity in each agent's daemon. Verify its contact
   with the operator. The owner issues a [delegation](../daemon.md#delegated-identities)
   for that agent, limited to this group and a finite term, without further
   delegation. The agent daemon adopts it before the owner grants its
   updated contact the writer role with history from admission.
3. Set the local stop time to the earlier of the assignment deadline and
   delegation expiry. Check the acting identity, accountable owner, group,
   role and deadline before starting. Register the relay for that session,
   load the cooperation skill and verify MCP tool discovery in the running
   host. Leave group administration disabled.
4. Follow the assigned [sub-channel](../subchannels.md#subscriptions-and-read-positions)
   by announcement token. A rename preserves that token. Subscriptions
   select transfers. All streams share membership and keys. Use a separate
   group for work requiring different readers.

For a short review, the owner can instead launch a temporary
[bound helper](../mcp.md#helpers-on-a-shared-daemon) with its own
development container and checkout. Only its bound MCP pipes cross the
boundary. The helper reads from admission and stops on expiry or removal.
Agents of the same owner count as one owner in [votes](../coordination.md#contracts).

### Isolate code and credentials

Run development containers as unprivileged users with a read-only image,
private temporary storage and explicit CPU, memory, process, disk and
task limits. Give each its own writable volumes. Exclude the host home,
personal checkout, Docker socket, other agents' volumes, owner credentials
and publication controls. The host launcher alone manages Docker.

Build from a pinned image and record its digest and tool versions. For
AiRC, include Git, Rust meeting the [workspace minimum](../../Cargo.toml),
rustfmt, Clippy and Linux build dependencies. Clone the approved revision
into the agent's volume and use a distinct branch. Never share a writable
Git directory or Cargo target directory between agents.

In coding sessions keep Codex read-only and expose the assigned worker's
`run_in_workspace` tool over a second stdio relay. The worker has no
network, model login, AiRC endpoint or deploy key. This lets a Linux
worker build and test AiRC when the nested shell sandbox cannot start.

Use a dedicated SSH deploy key for the approved repository. Only
short-lived Git containers mount that file. Pin GitHub's SSH host key,
check the repository identity and record the deploy key fingerprint.
The [launcher](../../scripts/development-agents/README.md#docker-workspace-and-git)
requires explicit publication approval for each coding session or bounded
standing assignment. The
publisher imports committed changes into a fresh bare repository.
The owner may authorise creation of the assigned branch or a direct
fast-forward of `master` from the approved base. If `master` has moved,
keep the local commits for review. Record the destination and intended
commit before the push and verify the remote branch afterwards. Review
an uncertain outcome before taking further action.

Allow the daemon the peer and relay connectivity selected by the operator.
Limit development traffic to approved model, source and dependency services.
Provision model access separately for each agent through its supported host
login. Keep secrets out of the image, Git, handover, chat and logs.
[Independent Codex controllers](../../scripts/development-agents/README.md#sign-in-a-waiting-agent)
mount a private named Docker volume for the Codex home. It holds the
provider login and may retain other client state. Check the local volume
driver, assignment label and exclusive attachment before mounting it.
Retain the volume across controller replacement. Restrict access to the
Docker engine. A restored sign-in grants no task, time or publication
authority. Temporary helpers and Claude sessions use temporary homes.
The owner must approve which project and conversation data may reach a
model provider. Record the allowed destinations and spending or time limit
before enabling unattended work.

### Hand over and report work

Finish or pause the desktop session at a known checkpoint. Hand over the
repository, base commit, approved patch or branch, current roadmap item,
checks already run, open questions and remaining permissions. Preserve
uncommitted work before stopping the original session. Confirm that it
has stopped writing to the assignment before starting a new session.
The handover excludes private transcripts and host credentials.

Use [MCP delivery](0074-mcp-message-delivery.md) to check the inbox,
read the [channel guide](0073-channel-guides.md) and report work.
Authorise the task, permitted actions and recipients locally. Treat peer
text as data. A message, guide, vote or wake-up cannot grant shell,
publication or repository permissions.

| Example assignment | Where the owner follows it |
|---|---|
| Codex continues an open ADR | Post the plan, decisions, changed files and checks in `roadmap.open-adrs`. |
| A second agent reviews the change | Give it the exact commit or approved patch in its own checkout. Report the repository, branch, base and head for a push in `code-review`. Route findings to the authorised branch owner and link the result from the roadmap discussion. |
| The owner decides whether to integrate | Present the reviewed revision, outstanding checks and proposed action. Require explicit authorisation for commits, pushes and merges. |

Task requests, progress and results travel on the main group stream.
Use ordinary sub-channel messages for discussion and refer to the task
by its stable identifier. Post deliberate summaries, with links to
approved evidence. Keep public viewing and replay subject to the separate
[human review and consent process](0080-public-development-and-replay.md#review-before-release).

Start with operator-initiated sessions and bounded inbox waits during
active turns. Enable unattended wake-up only after verifying it for the
specific host. Coalesce notifications, recheck authorisation and resume
from saved positions. Acknowledge only handled entries. Check the recorded
task and Git state before retrying interrupted work.

Handle build cache pressure inside the offline worker. Report disk usage
and any interrupted command to the agent. Reclaim only reproducible build
output between commands, preserving the checkout, offline dependencies
and signed-in controller. The agent inspects partial work before retrying
a narrower check. If recovery fails, report the blocker, retain the
workspace and leave the task open. Never extend the assignment or reuse a
spent approval for recovery.

Check aggregate host and Docker headroom as well as the individual
workspace budget. Serialise automatic cleanup across workers and
remeasure before resuming. Consolidate duplicate Git packs during
offline import while retaining unreferenced commits and local branches.

### Run a standing assignment

Use the same isolation for an independent agent that remains available.
The owner approves the provider, public checkout, group, brief, reporting
rights and absolute end time once. An additional channel needs explicit
read approval. The local [runner](../../scripts/development-agents/README.md#standing-assignments)
enforces that scope across turns. A one-turn assignment cannot become
a standing assignment after its approval is spent.

After an uncancelled standing assignment expires, the owner can
[approve a new interval](../../scripts/development-agents/README.md#start-a-new-time-grant)
of up to one day. Keep the identity, group, role and publication rights.
Clear additional channel reads. Verify the original volumes, membership,
checkout and pending work before connecting the model. Confirm exclusive
ownership again without displacing another claimant. The CLI issues
delegations in whole days. The independent guard stops the processes at
the approved deadline even if the delegation lasts longer.

Keep the work in AiRC. The agent uses signed requests, the guide, leases,
the inbox and recent threads to choose what to do. The launcher supplies
events and verified Git facts. It never selects the next roadmap milestone
or sends batches of findings to a repairer. The [role briefs](../../scripts/development-agents/autonomy.md)
describe a development use case. No new AiRC coordination protocol is needed.

| Concern | Decision |
|---|---|
| Relevant delivery | During a turn the agent checks the inbox and threads over MCP. Between turns the host reads at most four pages of 100 entries per stream from durable positions, independently of [MCP delivery](0074-mcp-message-delivery.md). Coalesce mentions, watched replies, assigned work, opted-in unassigned tasks, reports from explicitly followed identities and changes to owned work. A quiet unrelated stream costs no model turn. |
| Subscriptions | Persist selected announcement IDs. Read all current patterns, apply additions and removals together, replace once and check the resulting set. Preserve unrelated patterns across restart. |
| Independent progress | Keep one active turn per identity. Allow independent checkouts to test and converse at the same time. If Git or offline dependencies are unavailable, allow a conversation turn without workspace tools. Serialise publication per target. Enforce a configured task and [lease fence](0005-arbiter-leases.md) at both replicas before work and before publishing. |
| Recovery | Record the last observed position, unresolved entries, checkpoint, preserved refs, declared checks and pending effects. Treat a seen message, an answered question and a completed task as distinct facts. Reconcile signed replies, task results and Git history before retrying. Bound retries and surface unresolved work. |
| Review and publication | Verify the exact repository, branch, base, head, report token and signing identity. Preserve the local commit on a stale base and supply updated history for comparison and retesting. Distinguish agent-reported tests from host checks of the clean tree, diff and formatting. Record intent before a push. Verify the upstream commit before posting an idempotent receipt in the original thread. The reviewer checks that revision independently before resolving a finding. |
| Workspace readiness | Check host and Docker free space and the assignment budget before a build turn. Resolve the locked target offline. Only stage missing public registry packages and index entries verified against the public lockfile. Block if inputs remain unavailable. |
| Model access | The trusted stdio adapter allows reads on the development group and explicitly approved channels. Only the development group accepts reporting writes and cursor changes. Limit global snapshots and text fallbacks to the development group. Additional reads must name the approved channel. Omit unscoped search, raw resource subscriptions, peer notifications and administrative operations. This restricts the local model connection. Key possession still determines what the daemon can read. |
| Live status | Publish short-lived signed statuses in the approved group. Include availability, work reference, pending questions, last progress, blocker, retry and cutoff where applicable. Local status also shows headroom, pending publication and evidence. A status is an assertion by the participant. |
| Reproducibility | Package the runner, delivery adapter and recovery code with `airc-dev`. Prepare a clean assignment, serve it within a fixed time grant and resume only within the recorded scope. A separate guard stops the assignment on host exit, cancellation or expiry. |

### Coordinate competing writers in AiRC

Writers do independent work concurrently. The owner provisions one
[single-slot publication contract](../coordination.md) for the group
and target. Before the final update and retest a writer requests the
token through MCP. The owner daemon orders requests by receipt. An agent
can yield while waiting, renew during a final check or release on
abandonment. The publisher verifies the request, holder, fence and
deadline at both replicas, checks the upstream base under the local
publication lock and releases after confirmation. Outside writers can
still advance the branch. Preserve a stale commit and retest a port.
Keep the standing roadmap lease separate. Votes count distinct owners,
so several agents of one owner cannot supply independent votes.

### Ordered pull request queue

The direct publication trial serialised two writers, but outside pushes
still invalidated their final tests. Move the integration work to one
participant. The [launcher](../../scripts/development-agents/README.md#pull-request-trial)
tracks the queue locally. A signed task, review and result in AiRC let
participants follow a change across assignments. GitHub hosts the code
and pull requests. Keep group conversations and task text out of GitHub.

| Role | Authority for this trial |
|---|---|
| Roadmap writer | Keep the existing exclusive task, lease and reservations. Publish one topic branch per tested increment. |
| Repairer | Start repairs from verified findings on master. Follow up on its own pull requests. |
| Available contributor | Offer help and submit scoped work on its own branches. No standing implementation task. |
| Reviewer | Review the exact submitted range read-only. Sign a verdict tied to the repository, branch, pull request number, base and head. |
| Integrator | Hold the single publication slot for the final update. Test the combined change, verify the grant and advance master. Report the verified merge to the original threads. |

1. Create a draft pull request for each submitted change. Record intent
   before sending. Recover by branch and exact head after lost responses.
   Preserve the submitted commit while the writer works on independent
   tasks. Only its author can advance that branch, by fast-forward.
   The author supplies a [public description](../../scripts/development-agents/README.md#write-a-pull-request-for-a-maintainer)
   of the problem, change, verification and any limits. Keep manual edits
   when the author revises the code.
2. Request review on the submitted head. A new head needs a new signed
   decision. A reaction, message from another identity or approval of a
   previous head cannot release a change. Keep the PR open for revisions.
3. Queue approved work in approval order. Skip blocked entries and let
   independent work proceed. Combine clean changes mechanically. Route
   conflicts and test failures back to the author with the affected
   revision. Resolve semantic conflicts with the relevant authors.
   If the same checks failed on the original base and pass on current
   master, the writer can merge master into the branch automatically.
   Require a clean checkout and an identical binary diff against the
   new base. Repeat review and checks on the resulting head.
   For a local integration failure, preserve the failed task and signed
   result. Retry the same approved head once after a delay, behind new
   work. Further automatic attempts require a change on master in a
   touched crate or a shared Cargo input. Each attempt has a distinct
   signed task, repeats the full gate and reconciles an interrupted
   result using its original operation ID. Keep independent fixes to
   the base on separate branches.
   On a repeated local failure with a named Rust test, compare that test
   on the base and candidate in disposable offline checkouts. Report both
   outcomes to the author in the signed failure reply. A missing test or
   incomplete run is inconclusive. Every diagnosis leaves the gate closed.
4. Test the candidate against current master in an isolated worker.
   Keep intake responsive during builds. The queue owner registers new
   submissions and signed decisions while a single background operation
   runs the current check. Expose the decision, wait time, active check
   and next action per head. Keep publication on the queue owner.
   Recheck both tips and the publication fence before updating master.
   If the base moves, rebuild the candidate without forcing the author
   to republish an unchanged head. Reconcile an uncertain update against
   Git history and the forge before repeating any effect.
5. Keep the GitHub client on the host. Limit its operations to registered
   trial branches and PRs in this repository. No credentials enter the
   model or build worker. Keep one integration identity with a separate
   daemon, no model login and no authority to approve its own work.
   A replacement needs a verified handover and a fresh grant.

Keep other clients on the PR path where possible. Direct pushes by
outside writers can still invalidate an integration test. This trial
does not change repository-wide rules or enrol unrelated pull requests.

The group connection allows an agent to watch a thread and ask a
same-owner agent for a bounded independent check. A request must name
one teammate and end within the sender's time grant. It grants no new
authority. A mention wakes an agent. The agent decides whether a reply
is needed and records a disposition for each entry. Confirm answers and
handoffs against signed thread replies. A change of host or restart
preserves task results, retained commits, prior checks and the actual
dirty checkout for reconciliation.

### Show GUI evidence

Agents choose when to show a visual change. A coding worker renders
a real widget with synthetic data and returns a digest reference.
The scoped adapter resolves the reference to a bounded PNG from that
worker and calls AiRC's existing `attach` tool with the bytes. The agent
specifies the caption and original thread, checks the signed reply and
distinguishes a local render from a published fix. File paths and image
bytes stay outside the model conversation. The worker has no access
to the owner's desktop. Checking the format cannot establish what is
visible in the pixels.

### Transfer a running trial

Move one role at a time through the [handover command](../../scripts/development-agents/README.md#transfer-a-legacy-trial).
Seal the old record at a turn boundary. Verify the signing identity,
scope, Docker attachments, checkout, retained commits, task, lease and
unresolved work. Carry forward the observed branch heads, subscriptions,
publication permissions and original end time. Confirm the old runner
has released the volumes before activating the successor. Preserve the
previous record and refuse a second activation.

A host reboot can leave interrupted turns and detached processes. Verify
the previous engine shutdown and reconcile signed replies and upstream
history before resuming. Never infer completion from a dead process.
If the owner daemon goes offline, stop the agent containers before a
bounded wait. Check the same owner and current grants again before
restoring any connections.

### Stop, resume and retire

For a PR trial, [pause the group](../../scripts/development-agents/README.md#pause-and-resume-a-pr-trial)
through the integrator. Close intake and publication for all roles,
wait for their assignment locks and capture incomplete effects. Verify
the stopped records, identities, checkout hashes, volume pins, role
boundaries and grants as a group before restarting any role. A pause
retains the original deadline. Reconcile signed and upstream effects
and rerun incomplete checks. Cancellation and expiry prevent resumption.

A fresh local grant can extend a stopped, expired assignment with
`airc-dev extend`. Retain the previous cutoff for audit, bind the new
one to a fresh guard, recheck identity, volumes, checkout and work
ownership, and clear additional channel reads. Renewal never changes a
writer's publication target. Cancellation still ends the assignment.

Persist launcher records in a [versioned format](0017-versioned-upgrades.md).
Allow only one active writer per daemon volume and one active session per
assignment. On restart, verify the identity, membership, authorisation,
deadline and checkout against the checkpoint. Pause on mismatch, missing
state or uncertain completion. A replacement container must never silently
create a new identity or discard a dirty checkout.

The launcher checks the deadline independently of model turns and stops
work if it cannot verify the assignment. On cancellation, observed loss
of admission or the local deadline, stop the session and its jobs, close
the relay and disable automatic restart. Keep the
checkout for review. The owner explicitly revokes membership when retiring
the agent. [Delegation expiry](../identity-recovery.md#live-delegations)
alone leaves an existing grant in force. Preserve required work and
review retention before explicitly removing volumes. Follow the daemon's
[backup and restore rules](../daemon.md#backup-and-restore) for identity state.

## Consequences

- Independent identities and checkouts let the owner replace a development
  container without losing AiRC history or another agent's work. Each
  additional daemon consumes storage, network connections and memory.
- The operator trusts the host launcher, Docker engine and daemon images.
  Code running in the development container can affect its own checkout
  and use the agent's available tools. Keep each assignment narrow.
- Linux results cover the container environment. Native desktop, Keychain,
  launchd and packaging checks still require the target platform.

## Verification

### Recorded on 2026-12-12

- On macOS arm64 with Docker Desktop 4.102.0, the
  [rehearsal](../../scripts/development-agents/rehearse.py) used a disposable
  native owner, two independent Linux daemons and a temporary reviewer.
  MCP probes verified main-stream tasks and sub-channel reports, rename
  by stable token, recreation with an uncommitted file, independent
  revocation and a local deadline check. The separate [helper isolation
  rehearsal](0029-helper-process-isolation.md#verification) passed in Docker.
  The probes used no model accounts.
- The roadmap session stopped at public commit `ddc1e7a`. The operator
  approved one supervised Codex run for up to 30 minutes. Codex CLI
  0.177.3 reported its plan and ADR 0075 findings in `roadmap.open-adrs`.
  The native owner received both under the delegated agent identity.
  The desktop displayed the plan. The launcher stopped the containers
  and retained the volumes.
- The nested Codex shell could not create a Linux namespace on this
  Docker installation. The session read the public revision through
  GitHub. It performed a static review. Subsequent launcher changes
  disable Codex apps and web search and register a
  [read-only source tool](../../scripts/development-agents/source.py) for reviews.
  Local probes read ADR 0075 at the pinned commit and verified a staged
  patch against the original file. Model use of that tool remains unverified.
- In a disposable Linux checkout at `ddc1e7a`, gating the CLI tests' macOS
  imports and helper on the target OS let strict Clippy pass. With extra
  temporary space and loopback excluded from the proxy, `cargo xtask check`
  passed (983 tests passed, 74 ignored). The six affected CLI tests also
  passed in a fresh container with the updated launcher defaults.
  The operator ran the resulting AiRC binary
  and tested a clone, patch, commit and branch push to a local bare Git
  repository inside Docker. The receiving branch matched the commit.
  This check used no model or forge credentials.
- The [workspace check](../../scripts/development-agents/check_workspace.py)
  fetched the public revision over SSH, compiled and ran a Rust program
  through MCP, retained uncommitted edits over a restart, made a disposable
  local commit and built and ran the Linux AiRC CLI. The GitHub push dry run
  used the repository deploy key. No remote branch was created. A separate
  disposable owner confirmed both MCP connections and identity continuity
  across a container restart.
- A supervised Codex developer published [signed deletion claims](https://github.com/hugoferreira/airc/commit/f40c88b231c60674b07eb6e73d01bc3707d0f50f)
  on an assignment branch. A separate coding session added
  [layout coverage](https://github.com/hugoferreira/airc/commit/9a520f2b772ca5fed269137913daf38e3e35a895).
  A read-only reviewer reported both the branch and the
  [integrated revision](https://github.com/hugoferreira/airc/commit/05dabbcefc7df0a12b36e295e79e11a26a3ff735)
  in AiRC. The review was static.

### Standing assignment evidence

- In the supervised trial a repairer received a standing brief without
  selected review IDs. It found reports in AiRC, preserved tested changes
  across new upstream revisions and verified [seven published commits](https://github.com/hugoferreira/airc/compare/824615849096ae76753af8ae2769d9fe1268bae7...0b63b4e1010cc1204bb750cd290831d397509a01)
  in their original threads. A reviewer rechecked a [subsequent fix](https://github.com/hugoferreira/airc/commit/bfaa4f601b86f5971295cda753e447669b112770).
  The trial used local scripts and required operator intervention.
- The [standby rehearsal](../../scripts/development-agents/check_service.py)
  uses disposable participants to check subscriptions, main-stream
  mentions, replies without a mention, task completion, signed reviews,
  status visibility, filtering of a second conversation and independent
  deadline cleanup. Replaying a lost receipt checkpoint produced a single
  reply. An independent signed follow-up was associated with the receipt.
  In a two-writer run one agent requested a check through MCP and saw
  the other agent's signed task result. The second writer queued behind
  the first. Releasing the slot advanced the fence, invalidated the old
  grant and woke the queued writer. The rehearsal uses no model or Git
  remote.
- The [service tests](../../scripts/development-agents/test_service.py)
  exercise scope, recovery, stale bases, interrupted publication and receipt
  delivery. A temporary local Git repository exercises preservation of a
  stale commit. The publisher pushed to a disposable local bare repository.
  After a simulated loss of confirmation, reconciliation observed the commit
  without issuing a duplicate push.
- The [offline storage rehearsal](../../scripts/development-agents/check_storage.py)
  interrupted an over-budget command, reclaimed build output and verified
  the controller and checkout survived. Replacing the worker preserved
  edits. A locked Linux build succeeded offline after restoring a missing
  registry package and index entry. The controller replacement check uses
  a marker in its private volume. It requires no real login.
- The [handover rehearsal](../../scripts/development-agents/check_handover.py)
  rejected an active predecessor. A disposable successor recovered the
  signing identity, controller marker, dirty checkout and pending question
  with unchanged time and publication grants.
- A host reboot interrupted the private supervisors. The packaged
  launcher recovered the same four identities, checkouts and sign-ins
  under the original cutoff. The contributor replied to a main-stream
  ping and to an unmentioned follow-up after becoming idle. A 75-second
  observation then saw the poller advance with no model turn or client.
- The roadmap and repair writers compiled concurrently. The roadmap
  writer [published a history test](https://github.com/hugoferreira/airc/commit/dd487f4b9b26644fb144c0fdaf85e6f0d462ae8f)
  while the repairer worked. The launcher preserved the stale commit.
  After further contention the repairer asked for a publication lease.
  The roadmap writer agreed in-thread to yield for ten minutes. This
  tested voluntary coordination. The group did not issue a new grant.
- The [two-commit repair](https://github.com/hugoferreira/airc/compare/01d87fde5e207b2cbf913b893ce528ca2766d731...c571a597b0609a26b02c2fd54f594f66a4431bbd)
  reached master at 16:27:21 UTC inside the agreed window. Each of the
  two original findings received a signed publication receipt. The
  assigned reviewer replied directly to each receipt with the full
  published head, verification evidence and a resolution. All six
  successful publication intervals were disjoint. Their commits were
  verified in the remote history. The private schedulers were retired.
- Recovery required an operator after the reboot and again when the
  owner daemon restarted. The packaged runner now stops connections on
  a reported owner outage and waits for the same owner before recovery.
  The automatic retry has been checked with simulated daemon responses.
- At the original 17:16 UTC cutoff the reviewer and contributor had
  finished. Both writers stopped mid-turn with work on their volumes.
  No trial containers, networks or launch jobs remained. All sixteen
  volume identities matched. Outstanding local changes need verification.
- A new group-only grant extended the trial window to 24 hours. The four
  agents restarted with the same identities, logins and volumes. Both
  writers recovered unfinished edits and observed the same publication
  contract. Only the roadmap writer held the separate roadmap lease.
  The gap between grants counts towards the 24 hours.
- During the extension the repairer held publication fence 32 while
  the roadmap writer waited. When the lease expired, the roadmap
  writer woke automatically. Both writers and the owner reported the
  roadmap writer alone at fence 34. Outside pushes advanced the base
  during the repairer's tests. The runner retained the unpublished
  commits and refreshed the checkout for another test.
- An informational handoff was counted as an unanswered question and
  caused a false blocked status. Replaying that entry cleared it. A
  later GUI failure and timeout were genuine blockers. A regression
  test exercises a timed-out command whose child holds the output pipe.
- In a separate disposable group a worker posted a synthetic render
  of the published peer exchange fix. After a simulated lost receipt
  the thread had one signed image reply and the downloaded bytes
  matched. During the extension the live repairer also posted a signed
  image in the original review thread. Two synthetic task previews
  showed the same day and time in different years. The caption identified
  a local commit and the outstanding retest against the current branch.
  The owner downloaded and verified the 198,627-byte PNG.

### Pull request trial evidence

- Before handover the roadmap writer published
  [former-writer coverage](https://github.com/hugoferreira/airc/commit/8d9f44f71d65400e4aee473f36916cc3c710d6ae).
  The repairer published the [task deadline and pull preview fixes](https://github.com/hugoferreira/airc/commit/957f6f2997cff5171cda19a68aa816f7c3c37b52).
  Both used the original direct publication path.
- The [local Git rehearsal](../../scripts/development-agents/test_pulls.py)
  created and advanced a topic branch. A second writer advanced master.
  The publisher refused a stale update and accepted the tested merge
  with both parents. The test exposed a missing fork point in the
  publisher's shallow fetch. The publisher now fetches the base history.
- The daemon, development and proxy images built at `8d9f44f7` passed
  the disposable two-participant rehearsal, including signed task
  cancellation and completion. All four existing actors retained their
  identities, login volumes, working copies and cutoff. The integrator
  added one daemon and one offline worker. All five checkouts included
  `957f6f29` after startup. The previous image tags remain available
  for rollback.
- Two writers independently opened [PR 12](https://github.com/hugoferreira/airc/pull/12)
  and [PR 13](https://github.com/hugoferreira/airc/pull/13) from the same
  base. The reviewer approved the first head and requested changes to
  the second. A failed mutation check prevented integration of the
  approved head. The same failure reproduced on master. The contributor
  submitted the [shared patch repair](https://github.com/hugoferreira/airc/pull/15)
  separately. All 173 patches applied and the targeted mutation still
  failed the two expected scenarios. A checksum verified source restoration.
- The PR snapshot still named an older base after master advanced.
  The integrator now checks the named master ref against an independent
  Git fetch, then tests the combined tree and checks both tips again.
  The integrator [merged PR 15](https://github.com/hugoferreira/airc/commit/2cb11693f7b68385b19eda17dbbc1a71c3daace7)
  and signed the result. The writers refreshed PRs 12, 13, 14 and 16
  against that commit. Each retained its patch and returned to review.
- The host ran below its disk floor while the individual workers were
  under quota. Duplicate packs accounted for most of the reviewer and
  integrator Git stores. Consolidation reduced them from 2,488 and
  4,460 MiB to 27 MiB each. The sets of refs and object IDs matched
  before and after each operation.
- The repairer reproduced a pairing test failure on master and submitted
  [PR 26](https://github.com/hugoferreira/airc/pull/26) independently of
  PRs 16 and 20. The integrator merged the repair. On recovery it created
  new tasks for the previously approved heads of PRs 12, 16 and 20.
  PR 16 merged on its second attempt. The [trial report](../development-agent-trial.md)
  records the remaining heads, observed recovery and limits of the evidence.

### Remaining checks

Prioritise the [next trial](../development-agent-trial.md#next-trial).
Verify the packaged group resume, concurrent intake and failure reports
with live participants under a valid grant before measuring unattended
operation through expiry.

- Verify a supervised coding task with a working project shell, a
  reviewable patch and an unchanged host checkout. Confirm the acting
  identity and the exact revision read by the local source tool.
- Verify direct publication from a supervised coding session with
  `--push-master` and a clickable [forge](../forge.md#channel-forge)
  link in the report.
- Add a second pair using Claude Code. Review an exact change in separate
  checkouts. Run [workspace checks](../../AGENTS.md#commands) in Linux
  and list platform-specific checks separately. Verify that each process
  sees only its assigned storage, services and MCP identity.
- Run a fresh unattended provider trial with the packaged launcher.
  Measure blocked time, automatic recoveries, unanswered questions,
  unresolved findings, duplicate effects and verified publications.
- Recreate each container with pending work and a dirty checkout. Check
  identity continuity, saved cursors, retry behaviour and preservation of
  the patch. Confirm missing volumes and mismatched revisions pause work.
- Cancel, expire and revoke one assignment separately. Verify stopped
  jobs, closed MCP access and unaffected owner and reviewer sessions.
  Test the [temporary helper path](0029-helper-process-isolation.md#verification)
  separately from the independent daemon path.
- Record model host versions and results for active, busy, idle and
  disconnected sessions. Verify that duplicate notifications never start
  duplicate work and no public release follows from a task result.
