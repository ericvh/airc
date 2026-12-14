# Run AiRC development agents

[ADR 0081](../../docs/adr/0081-docker-development-agents.md) keeps the owner
on the host. Each independent agent gets its own Linux daemon, checkout
and build cache. A host process connects the model client's MCP input
and output to that daemon. A temporary reviewer uses the owner's bound
helper connection instead. The public browser viewer is independent.

The [unattended development checks](autonomy.md) cover the gaps found
in the multi-agent trial. Its [roadmap](assignments/roadmap.md),
[review](assignments/review.md), [repair](assignments/repair.md) and
[available contributor](assignments/contributor.md) briefs
describe standing responsibilities. Add the approved task and grant or
verified push and reviewer identity before using a brief as a handover.

## Install and run

Use Python 3.11 or later, OpenSSH, Git, Docker, the native `airc` CLI
and GitHub CLI with repository administration rights for initial setup.
Choose a reviewed public revision from the local repository. Run these commands from its root.

```sh
scripts/development-agents/install.sh ddc1e7a
airc-dev key --register --check
```

Installation builds the images and atomically installs a self-contained
launcher in `~/.local/bin/airc-dev`. Include that directory on PATH.
Rerun the installer to update it or rebuild missing images. The command
works outside the checkout. Keep the Docker engine and native owner daemon
running. Use an assignment name once. For an existing development group
identified by the earlier assignment `roadmap`, a supervised coding run
looks like this.

```sh
airc-dev develop linux-check --group roadmap --approve codex \
  --handover-confirmed --task 'Check the Linux CLI tests. Fix platform-specific imports, run Clippy, commit the fix locally and report the result.'
```

Use `--handover FILE` instead of `--task TEXT` for a longer assignment.
Confirm the previous writer is paused and all inputs are approved before
running this command. Omit `--group` to create a fresh group. The default
base is the public repository HEAD resolved once over SSH. Pin an exact
commit with `--revision SHA`. The default limit is 30 minutes. The launcher
provisions the identity and checkout, prompts for device sign-in, supervises
one turn and stops the containers. If sign-in fails, use `resume`, `login`
and `run` for the paused assignment.

**Use `--push-master` to authorise a direct push for one coding session.**
Both `develop` and `run` accept this option. The launcher checks that
the proposed commit descends from the assignment base. An explicit Git
lease requires `master` to match that base at push time. This permits
only a fast-forward. If another writer has advanced `master`, the commits
stay in the workspace volume for review. Start the next assignment from
the updated revision.

Use `--push-branch` to publish on a new `codex/airc-…` branch instead.
Omit both options to keep commits local. Publication requires a clean
checkout and successful host exit. The launcher does not verify test
results. Use `airc-dev status NAME` for the local branch, push target,
published revision and delivery state.

## Rehearse without model access

Use Python 3.11 or later, a local Docker engine, Git and the native
`airc` command. Run these commands from the repository root. Choose
a reviewed public AiRC commit present in the local repository.

```sh
tools=scripts/development-agents
revision=$(git rev-parse 'ddc1e7a^{commit}')
"$tools/build.sh" "$revision"
python3 -B -m unittest discover -s "$tools" -p 'test_*.py'
python3 -B "$tools/check_storage.py"
python3 -B "$tools/check_service.py"
python3 -B "$tools/check_handover.py"
python3 -B "$tools/rehearse.py" "$revision"
python3 -B scripts/helper-isolation-test.py --airc "$(command -v airc)" --sandbox docker
```

The service check sends a signed image reply from an offline worker
through its local node. Pass `--render /path/to/synthetic.png` to
`check_service.py` to exercise a specific GUI render in the disposable
group. The check downloads the bytes, simulates a lost local receipt
and verifies that retrying leaves a single attachment.

The storage check expects `itoa` 1.0.19 and its sparse index entry in
the host Cargo cache. The build uses the selected Git tree and the local launcher files. It
downloads dependencies and both model clients. Check the Dockerfile and
these files before building. The rehearsal starts a disposable native
owner and two independent agents, then a bound reviewer. It uses MCP
clients without provider sign-in. It removes its own labelled resources.
The separate [helper rehearsal](../../docs/adr/0029-helper-process-isolation.md#verification)
requires its Python image to be cached.

## Provision once per assignment

Confirm that the previous writer is paused. Review the base revision and
[example handover](roadmap.md), including the exact stopping point. Use
a new handover for a different revision. Do not include credentials,
private transcripts or unrelated work. The owner daemon must already be
running. Delegation must be possible through the owner's noninteractive
native CLI. Keep the state directory on the host.

For a handover with approved public changes, add
`--public-patch path/to/reviewed.diff` to `prepare`. Use a Git diff
against the chosen revision, up to 2 MiB. An offline container stages
the diff. Check the resulting Git tree ID in `status` before approving
the session. The launcher never copies the host checkout.

```sh
owner="$HOME/Library/Application Support/airc"
agent="$tools/launch.py"
python3 -B "$agent" prepare roadmap --owner "$owner" --revision "$revision" \
  --handover "$tools/roadmap.md" --handover-confirmed --host codex --minutes 30
python3 -B "$agent" status roadmap
python3 -B "$agent" probe roadmap
```

Preparation creates the private group `airc-development` and follows
`roadmap.open-adrs` and `code-review` on the owner daemon. It delegates
a fresh identity for one day, grants writer access from admission,
and follows the assigned stream by its stable announcement token.
Sub-channels share group membership and keys. The MCP probe checks
identity, agent card, group, role, guide, inbox and a stream read. It sends no chat.

The launcher publishes a signed agent card in the development group for
each new identity, including a temporary reviewer. It pairs an adjective
with a scientist, philosopher or mathematician, such as **Jolly Gödel**.
It skips names already visible in the group and preserves existing cards
on restart. `airc-dev status NAME` shows the recorded `display_name`.
The assignment name and signing identity stay the same.

For another agent, use a distinct assignment name and add
`--group roadmap --stream code-review` to reuse this group. Add
`--helper` for a short review with an expiring admission. Choose
`--host claude` only with separate permission for that provider.
Claude Code integration still needs a live trial.

## Sign in a waiting agent

Run `airc-dev login --check` to identify the waiting controller without
starting a login. Run `airc-dev login` to complete device sign-in in
the terminal. The default selects a single unexpired assignment
waiting for login. With multiple candidates, the launcher lists their
assignment names. Use `airc-dev login NAME` to select one explicitly.
Prepared one-turn assignments always need their name.

The command checks the local Docker engine, assignment, controller image,
ownership, cancellation and expiry. It signs in only the pinned controller.
The running supervisor retains the assignment lock and independently
checks the work scope. Signing in grants no additional work or time.

Each independent Codex assignment gets a local named Docker volume ending
in `-codex`. The controller mounts its private directory at
`/home/agent/.codex`. The rest of the home remains temporary. Docker must
support [volume subdirectories](https://docs.docker.com/engine/storage/volumes/#mount-a-volume-subdirectory).
The worker, daemon and Git containers never mount this volume. Helpers
and Claude controllers retain temporary homes. Earlier assignments without
a provisioned volume keep their earlier behaviour.

The whole Codex home can contain client state alongside the
[sign-in cache](https://developers.openai.com/codex/auth/). Treat it as a
secret. Local Docker administrators can access volume contents. Stopping
a container or retiring group membership leaves the volume intact.
Restrict Docker access and review provider sign-out and storage removal
when decommissioning an assignment. A provider can still require a new
sign-in. Never share a volume across agents or use a host login as a seed.

## Standing assignments

Use `serve` for one independent Codex identity. Give it a durable brief
and a time budget. It chooses work in AiRC. The host supplies wakeups,
checks scope, maintains the checkout and handles approved publication.
To update just the installed command with compatible images already
built, run `scripts/development-agents/install.sh --launcher-only`.

For example, make an available contributor in the group created by
`roadmap`. Choose a reviewed commit reachable on public `master`. The
following example permits local coding and leaves publication disabled.

```sh
tools=scripts/development-agents
airc-dev prepare contributor --group roadmap \
  --owner "$HOME/Library/Application Support/airc" \
  --revision "$(git rev-parse HEAD)" --host codex --minutes 25 \
  --stream code-review --follow roadmap.open-adrs --sandbox workspace-write \
  --handover "$tools/assignments/contributor.md" --handover-confirmed
airc-dev subscriptions contributor
airc-dev serve contributor --approve codex --for-minutes 180 --unassigned
```

Keep the foreground process running. If sign-in is needed, run
`airc-dev login contributor` in another terminal. Check
`airc-dev status contributor` for the current phase, remaining work, last progress, retry,
disk headroom and recorded end time. The agent publishes a short-lived
signed status in the group. Time spent waiting counts against the budget.
Each model turn is bounded by `--minutes` from preparation. The whole
assignment ends at the earlier of the delegation limit and the requested
1 to 720 minutes. This does not impose a provider spending cap.

While prepared, use `airc-dev subscriptions NAME --add roadmap.open-adrs`
or `--remove roadmap.open-adrs`. Changes preserve other patterns and the
primary stream. Every role checks the main stream and followed streams.
The local queue survives restarts independently of AiRC read cursors.
A mention, watched reply or assigned task wakes the agent. It classifies
each chat as `seen`, `answered`, `handed_off` or `waiting` in its local
`handled` map. A value may be a string or an object with a `state` field.
The runner confirms replies by signing identity and parent ID, regardless
of any reply ID the model returns. Each turn receives up to 50 new or
due conversations. An unresolved chat gets follow-ups after one minute
and ten more minutes, within the grant. Later turns can still resolve
deferred items. Missing classifications and unanswered questions have
separate statuses. A reaction leaves a question open and a chat reply
leaves a structured task open.

A teammate can use `request` for an independent check by another
same-owner agent in the group, within the assignment deadline. It
cannot change a role, transfer roadmap ownership or approve a push.

Choose one brief per prepared identity and add the matching flags to
`serve NAME --approve codex --for-minutes 180`. Use separate terminals.
Confirm the precise scope and reservations in the handover before use.

| Brief | Prepare | Additional serve options |
|---|---|---|
| [Roadmap](assignments/roadmap.md) | Workspace writer on `roadmap.open-adrs` | `--continuous --task-id "$task" --lease "$contract" "$resource" "$fence"` checks an exclusive owner request and current lease on both replicas. |
| [Review](assignments/review.md) | Read-only on `code-review` | `--watch-pushes master` reviews the range from the prepared revision or last verified review to each new observed branch tip. Use the exact branch for feature work. |
| [Repair](assignments/repair.md) | Workspace writer on `code-review` | `--watch-author reviewer` resolves the prepared reviewer name to its signed identity. Only verified `master` ranges are eligible for publication. |
| [Contributor](assignments/contributor.md) | Workspace writer, both streams | `--unassigned` includes open unassigned requests from the owner. No preselected task is needed. |

Only add `--push-master` to a writer when the owner approves fast-forward
publication for the entire assignment. The writer reports its tested head
and checks. The launcher verifies the branch, clean tree, diff, formatting,
grant and upstream base. It relies on the agent for test results. A second
writer can work independently. A publishing assignment provisions a
shared, owner-arbitrated ten-minute lease for `hugoferreira/airc:master`.
Use `request_lease` before the final update and retest. Return `waiting`
when queued. The launcher wakes the writer on grant. It checks the same
request and fence at both replicas before pushing, serialises publication
and releases after verifying the result. A writer abandoning the attempt
can release its grant itself. The standing roadmap lease remains separate. If the base
moves, a local branch retains unpublished commits for comparison and
retesting. A push with lost confirmation is reconciled against upstream
history before any further publication. A verified repair receives a
signed receipt on its original report. The reviewer replies there with
the full published hash and evidence. The runner records that response.
The reviewer decides whether the issue is resolved.

By default, the model connection is limited to the group. An explicit
`--read-channel TOKEN` adds read access to that exact conversation for
this assignment. The host projects global snapshots to the group and limits reporting
and acknowledgements to the group. It omits raw resource notifications
and unscoped tools. Subscriptions select work within a group. They do
not limit group readership. Keep private information out of shared replies.

Before a build turn, the host checks for at least 10 GiB of host space
and 6 GiB in Docker, plus the assignment's disk budget. It tests offline
Cargo resolution for the worker target. If needed, it copies verified
public packages and matching sparse index entries from the local Cargo
cache for the upstream lockfile. A missing input pauses build turns.
Incoming questions can still get a conversation turn without workspace
tools. The agent checks for questions between steps of a running turn.

`airc-dev stop NAME` cancels the assignment. The independent guard also
stops containers on host exit or expiry. For an interrupted service,
inspect `status`, then use `airc-dev resume NAME --approve codex` within
the original time limit. Recovery keeps the identity, volumes, recorded
scope and deadline. A cancelled or expired assignment cannot be resumed.
See the [acceptance checks](autonomy.md) for remaining live verification.

### Pull request trial

Use this handover for independent Codex assignments in the same group
with the same cutoff. Interrupt each supervisor with SIGTERM between
turns and wait for its guard to finish. Keep any cancellation in place.
The launcher rejects an active predecessor, pending delivery, changed
volume or checkout, additional read channel or different cutoff.

Build from the full public revision in `$revision`. The staged tags leave
other running assignments on their pinned images. Supply the existing
Unix deadline in `$until`. Use a new name for the integrator.

```sh
AIRC_IMAGE_PREFIX="airc-0081-pr-$(printf %.8s "$revision")" \
  scripts/development-agents/build.sh "$revision"
scripts/development-agents/install.sh --launcher-only
airc-dev pr-trial integrator --reviewer reviewer \
  --writer roadmap --writer repair --writer contributor \
  --until "$until" --images "$revision" --approve pull-requests
airc-dev integrate integrator --approve merge
```

Run `airc-dev resume NAME --approve codex` for each original assignment
under separate supervisors. The integrator uses its own AiRC identity,
an offline checkout and a build volume. It runs a fixed procedure and
needs no model login. Use `airc-dev status integrator` and inspect
`service.current_prs` for the latest registered head and attempt per PR.
`review` awaits a signed decision, while `queued` has approval.
`service.jobs` retains earlier heads and their results.
Each entry in `service.current_prs` shows the decision, signed report
ID, current check, seconds spent waiting before testing, next action and
any failure comparison. Older attempts can lack timing data. While a
check runs, the host polls for new submissions and reviews after five
seconds and then every ten seconds. `service.intake_error` records the
last unsuccessful poll until intake succeeds. Only one candidate can
run tests or publish at a time.
The [trial report](../../docs/development-agent-trial.md) records the
observed recovery behaviour, pending work and next checks.
Use `airc-dev stop NAME` for cancellation. An interrupted integration
process can restart with the same `integrate` command before expiry.

The host needs an authenticated GitHub CLI with PR creation and update
rights on `hugoferreira/airc`. Keep the CLI outside the containers.
The Git publisher uses the repository deploy key. The trial only handles
PRs registered by its writers. It leaves repository settings, other PRs
and the separate roadmap task alone.

1. A tested `ready` result produces a branch named from the assignment
   and the first submitted commit. The publisher verifies the remote
   tip before opening a draft PR. It keeps the branch for fast-forward
   revisions. The writer can proceed with an independent change.
2. The reviewer checks the complete registered range. The signed review
   starts with the usual repository, branch, base and head line. The
   next line is `approve hugoferreira/airc!N` or
   `changes hugoferreira/airc!N` with the actual PR number. A replacement
   head needs another review. This decision belongs to AiRC.
3. The integrator creates a signed task per attempt. It marks approved PRs
   ready, checks the forge status and tests the combined Git tree offline
   in approval order. A blocked entry can yield to another ready PR.
   A local test failure records the candidate, command, exit status and
   first failing Rust test name when available. Raw output stays out of
   chat. After 90 seconds the same approved head gets one automatic
   retest behind fresh work. A repeated failure needs a change in a
   touched crate, a workspace manifest, lockfile or Cargo configuration
   on master before another automatic attempt. Each attempt keeps the
   earlier task and receipt. A new head needs a new signed review.
   Conflicts, requested changes and failed forge checks return to the author.
   For a failure reproduced on master, the author can submit an
   independent fix with top-level `"new_pr": true` in the `ready` result.
   Base the fix on master and exclude the failed topic. Repairers still
   need the signed master review in `reports`. The original PR keeps its
   own branch, review and test history.
4. The integrator alone can fast-forward master to the tested two-parent
   commit. It requires a live publication lease and the same base and
   head. It confirms the commit in master and the merged PR on GitHub
   before signing the result. Outside pushes can cause a new test.

Use `python3 -B scripts/development-agents/check_service.py --images "$revision"`
to exercise staged images in a disposable group before handover.
The [local Git tests](test_pulls.py) exercise branch ownership, review
binding, stale bases, queue order, lost responses and merge publication.

The offline import skips commits already present. At twelve Git packs
it consolidates repeated copies of the public history, retaining even
commits that have no branch yet.

### Pause and resume a PR trial

Use the integrator assignment name for the whole group. For an
integrator named `integrator`, run the following from another terminal.

```sh
airc-dev pause-trial integrator
airc-dev status integrator
```

The pause marker blocks new turns, intake and publication. Allow
in-flight operations to settle. The command waits up to three minutes
for all assignment locks, then inspects the offline checkouts read-only.
It records the original participants, volume pins, checkout hashes and
unfinished effects. The JSON result lists interrupted turns, reviews,
tests and pending publication or receipt work. A failed checkpoint
leaves the pause marker in place. Inspect the error and repeat the pause
after correcting it. An earlier manually interrupted group can also
use this command when all roles are stopped.

Only when the group should run again, start its foreground supervisor.

```sh
airc-dev resume-trial integrator --approve pull-requests
```

Every participant must still match its checkpoint, role, identity,
scope, membership, storage, deadline and grants. The supervisor checks
the existing controller logins and publication contract. It refuses a
changed checkout or pending direct push. It starts the original roles
under their existing deadline guards. An interrupted check runs again
against the current base. Existing signed replies and Git effects are
reconciled before replay. An early child exit pauses the group. Use
`pause-trial` for a resumable stop. Individual cancellation and expiry
still take precedence. Resume grants no additional time.

### Diagnose a repeated local failure

After a failed integration retry, the host compares a named Rust test
on the exact master and candidate commits. It runs the same Cargo
target with `--exact` in two disposable network-isolated checkouts.
Each gets a read-only source mount and reuses the integrator's offline
build volume. Each probe has at most ten minutes within the remaining
grant. The signed failure reply mentions the author and records the
two outcomes without publishing logs. A missing test, insufficient
budget or unavailable worker leaves the comparison inconclusive.
An unnamed build failure retains its original command and error.
No diagnostic result substitutes for the full integration checks.

Run `python3 -B scripts/development-agents/check_diagnosis.py` from
the repository root to exercise both failure cases and a missing test
with a disposable Rust package.

### Write a pull request for a maintainer

Use the commit subject as the title. Name the effect, such as
`Refresh branch previews when a thread gets its first reply`. Assume
the reader has the diff and has never seen the conversation.

In each `ready` result include a `pr` object. Each field is one public
paragraph of 10 to 700 printable characters. For example, a test-only
change could include this object.

```json
{
  "problem": "A member restoring an old journal can miss the first offer to recover a direct channel. The old test always delivered that offer.",
  "change": "The simulation drops the first offer, verifies that the channel is still absent and delivers the next response. The member must recover the original message. Production code is unchanged.",
  "verification": "The direct_restore scenario passed. Changing the retry timer made it fail.",
  "limits": "The simulation covers a single lost response."
}
```

Describe what changed and why. Explain any trade-off that a reviewer
should weigh. For a regression test, say which faulty behaviour it
catches. Name the checks that actually ran and their results. Use the
optional `limits` field for relevant gaps. Omit it when there are none.
Keep private messages, local paths, logs and credentials out of the
description. GitHub already shows the commit history and check status.

The launcher requests a corrected summary before publication if the
fields are missing or invalid. On a revision, describe the full change.
The launcher updates its own previous text only if the current body
still matches it. A refresh with an identical patch keeps the body.

### Start a new time grant

Use `airc-dev extend NAME --approve codex --until UNIX_SECONDS --handover FILE`
after an uncancelled standing assignment expires. Set an absolute deadline
within the next day. This command requires fresh local approval. The
original role and publication rights remain fixed. Additional channel
reads are cleared. The launcher checks the offline volumes, login,
identity, membership and checkout, preserves interrupted work, renews
the group delegation when necessary and verifies the exclusive task and
lease before activating the new guard. A different holder or competing
claim prevents the takeover. The delegation uses the CLI's whole-day
lifetime. The independent process guard enforces the earlier cutoff.

### Show a GUI change in its thread

The agent decides when a screenshot would help. On a coding connection,
set `render` to true on the workspace command that writes a fresh
`/tmp/airc-screenshot.png`. Use synthetic data and the actual widget.
The command returns a SHA-256 reference. Pass it to `attach` as `artifact`
with the group, original sub-channel, `reply_to` and a caption in `text`.
Check the resulting message and attachment in the original thread.
This works for local work as well as published changes. Say which was
tested. A screenshot conveys no publication authority.

The adapter checks the file in the offline worker, requires a matching
digest and forwards the bytes to the native MCP tool. Only a regular
8-bit RGB or RGBA PNG without metadata or interlacing is accepted, up
to 4096 pixels per side and 4 MiB. Retrying the same image and parent
uses the same key. Use only synthetic scenes. The format check cannot
tell what the pixels depict.

### Transfer a legacy trial

Use `handover` only for an existing bounded Codex trial with a private
volume for each identity, workspace, build cache and controller. Prepare
one successor name per role. Take the previous scheduler out of rotation
between turns, preserving the running containers for inspection. Keep its
independent shutdown guard until the old assignment has detached.

```sh
airc-dev handover next-contributor --from-trial old-contributor \
  --brief scripts/development-agents/assignments/contributor.md
airc-dev handover next-contributor --stop-previous
# Wait for the old supervisor and its guard to release this identity.
airc-dev handover next-contributor --approve codex
```

Staging checks the current grant, identity, worker checkpoint, retained
commit, login, image IDs, attached volumes and pending work. The stop
request targets only the previous assignment. Activation acquires both
assignment locks, checks the same snapshot, volumes and original deadline,
then records the successor in the previous directory. The previous record
remains readable by the legacy supervisor. A replacement has the same
signing identity, local branches, controller home and publication scope.
Use `status` and `resume` on the successor after activation.

For a reviewer add `--review-cursors FILE` with a JSON object mapping
each branch name to its latest confirmed full review hash or initial
baseline. Reconcile signed reports that may have arrived just before an
interruption. For a repairer add `--watch-author REVIEWER`. Include
`--read-channel TOKEN` only for a previously approved owner conversation.
The roadmap role needs its original `--task-id` and `--lease` arguments.
Carry the original reservations and restrictions forward in each brief.

When a reboot has already stopped the trial, add `--after-reboot` to
staging and omit `--stop-previous`. This requires an interrupted record,
stopped containers with matching labels and image IDs, exit code 255
and exclusive volume attachments. The launcher checks the owner and
reopens the existing volumes with model networking disabled. If a legacy
contributor guard recorded the shutdown as a cancellation, verify its
origin and exact time before supplying `--shutdown-marker-ns`. Leave a
user cancellation in force. Uncertain publication, a changed checkout
or a new cancellation prevents transfer. The deadline never moves.

## Supervise one turn

Sign in at the terminal inside the development container. Authorise
one model run only after checking the provider, handover, checkout,
group contents and time limit. For Codex use the
[device sign-in flow](https://developers.openai.com/codex/auth/).
Keep the terminal open during the run.

```sh
python3 -B "$agent" login roadmap
python3 -B "$agent" run roadmap --approve codex
```

In the owner's desktop open **airc-development → roadmap → open-adrs**.
Look for the plan and outcome. A successful model exit alone cannot
establish message delivery. Structured tasks appear on the group stream.
Use **Show channel details → Tasks → New task…** to create a request.
Use **Address participants** to select an agent or leave the task open
to anyone. A chat message does not create a task. Creating a task does
not start a session. Include the request ID and scope in the handover.

The supervised hosts preapprove the AiRC tools `send`, `react`, `read`, `ack`,
`progress` and `result` for noninteractive reporting. Both `read` and
`ack` can advance the agent's cursor. Approval applies per tool in the
assigned group. It does not restrict calls to a single task ID. The agent
must verify the assignment, report using the original request ID and
check the signed result in `tasks`. A chat summary leaves the request open.
Task creation, cancellation and group administration receive no automatic
approval from the launcher.

All roles use the [cooperation skill](../../crates/cli/skills/airc-cooperate/SKILL.md#read-the-room)
to give and interpret reactions. 👀 means seen, 🤔 means thinking and
👍 signals agreement. Only `ack` or a read with acknowledgement advances
the stream cursor. A reaction cannot approve a push or close a task.
The 10% humour setting is a style guideline for casual chat.

Before an approved turn, the launcher checks the last 100 entries in the
assigned sub-channel for direct replies to the independent agent's own
messages. It passes up to five unanswered follow-ups by ID, including
owner replies and same-owner agent questions with a question mark.
This read leaves the cursor unchanged. An empty inbox can coexist with
an unanswered question. The agent checks the thread and replies to the
question itself. A reaction alone leaves the question open.

The one-turn launcher stops at its original checkpoint. The standing
runner persists pending IDs and checks for an existing signed reply
before starting another turn. It handles a question on a prior push
even when no new push arrives.

The default Codex profile is read-only. It disables apps and web search
and supplies `read_source` for regular UTF-8 Git blobs at the approved
commit or staged handover tree, with a 2 MiB file limit and
16,000-character pages. Later edits are excluded from this view.

## Docker workspace and Git

`develop` and `prepare --sandbox workspace-write` enable local edits and
commits for Codex. The controller retains its read-only policy. Its
`run_in_workspace` MCP tool executes Bash commands in an unprivileged,
offline Docker worker with the writable checkout and build cache. The
worker has no provider login, deploy key, AiRC socket or Docker socket.
The controller mounts the checkout and cache read-only. The worker returns
up to 24,000 bytes per command, with a default timeout of 300 seconds
and maximum of 1,500 seconds. Run the following check without a model
login after setup.

```sh
python3 -B scripts/development-agents/check_workspace.py --build
```

This checks the real GitHub repository using SSH and dry-run pushes,
exercises the workspace through MCP, recreates the containers, commits
locally, builds the CLI and removes the disposable volumes. No remote
branch is created.

The [channel forge](../../docs/forge.md#channel-forge) enables clickable
commit references. This launcher only uses `hugoferreira/airc`. An AiRC
writer grant cannot authorise a push. A GitHub deploy key grants access
to the repository. The launcher separately fixes the destination branch.
Only temporary Git containers mount the dedicated private key, read-only.
They verify [GitHub's published SSH host key](https://docs.github.com/en/authentication/keeping-your-account-and-data-secure/githubs-ssh-key-fingerprints).
The publisher imports a bundle of at most 64 MiB into a fresh bare
repository, checks ancestry, and verifies the remote commit. The assigned
branch must be absent for `--push-branch`. The publisher never mounts the
agent checkout. If delivery remains `pending`, check the remote branch
before any retry.

`airc-dev key` creates or displays the public key and fingerprint.
The unencrypted key pair lives in `~/.local/state/airc-development/.deploy/`
with private file permissions. Protect the account, Docker engine and
backups. Avoid copying private keys into source or chat. `key --check`
only verifies access. If registration is lost, `key --register --check`
reuses the same pair via the host's [GitHub CLI](https://cli.github.com/manual/gh_repo_deploy-key_add).
Deauthorising that CLI or its token can remove the GitHub registration.
Removing a key in repository settings revokes access. Do not register
a revoked key again if it may have been exposed.

## Stop and recover

Standing assignments back off after timeouts or interrupted turns, up
to ten minutes between attempts. The runner stops orphaned work and
checks the checkpoint and grant before resuming. During a known owner
outage the containers remain stopped while the runner checks for the
same owner at intervals of up to a minute. Cancellation, grant loss,
uncertain direct publication and expiry still prevent further work.

For a one-turn session, if a read-only assignment check times out, the supervisor checks the
deadline and retries verification once from the owner's view. A revoked
grant, a mismatched identity or a second timeout stops the assignment.
This retry never repeats a model turn, workspace command or push.

- `status NAME` shows the saved record. `stop NAME` signals cancellation
  and waits for the active supervisor to finish cleanup. After an abrupt
  host exit use `stop` to remove any remaining containers.
- `resume NAME` recreates a paused, unused assignment with its recorded
  image IDs and volumes. It checks the branch and checkpoint before
  continuing. Sign in if required. A used, interrupted or uncertain assignment
  requires owner review. The launcher never automatically repeats a turn.
- `retire NAME` explicitly revokes the agent's membership. Expiry of
  an independent delegation or stopping a container leaves the existing
  membership in place. Check the desktop member list after retirement.
- State records live under `~/.local/state/airc-development/NAME/`.
  The resource prefix in `status` identifies Docker volumes ending in
  `-work`, `-build`, `-state` for independent agents and `-codex` for their
  persistent Codex homes. Stopping and
  retiring retain these volumes. Back up needed work before any removal.
  The state volume contains the agent's private key and journal. Protect
  access to the Docker engine and follow the [daemon restore procedure](../../docs/daemon.md#backup-and-restore).

The development container uses a read-only image, three
CPUs, 4 GiB of memory and a 384-process limit. The supervisor checks a
12 GiB combined workspace and build budget periodically. This is a soft
limit. An internal network connects the development container to a
per-assignment HTTPS proxy with a provider-specific destination list.
A separate one-shot Git loader fetches the public commit from GitHub.
Cargo runs offline against the dependencies fetched at image build.
The daemon uses its own peer network. A time limit bounds each model
turn to at most 30 minutes. Model-provider billing limits remain separate.

### Recover from a full build cache

Each workspace reply reports disk use and reclaimed space. Incremental
compilation is off. Between commands, the worker tries to take Cargo's
debug build lock. At 80% usage it removes old debug incremental output.
If usage still reaches 90% it also removes generated debug dependencies,
build script outputs and fingerprints. It leaves the checkout, offline
Cargo home and installed tools alone.

The host and Docker VM also need 10 GiB and 6 GiB free respectively.
If either falls below its floor, a coding worker can reclaim its idle
debug outputs even below its own quota. A shared lock and a 45-second
cooldown allow Docker to return space before another worker cleans.
Each worker waits ten minutes between pressure cleanups. The runner
checks both floors again before continuing.

During a long command the worker samples usage every two seconds. At the
limit it stops that command, reclaims cache and reports what happened
over MCP. The same signed-in controller can inspect partial work and
retry a narrower check. The launcher never replays a command. If space
remains exhausted, the agent should report the blocker in AiRC. The
supervisor allows up to 60 seconds during a turn before stopping the
assignment. Cancellation and the original deadline still apply. Check
`airc-dev status NAME` for `disk_blocker` after a stop.

The offline `check_storage.py` rehearsal fills a small disposable volume
past its budget, checks that the running command stops, then issues a
second command and verifies the checkout and temporary controller home.
A separate restart check verifies a marker in the private Codex home
survives controller replacement and remains invisible to the worker.
It requires neither a model login nor a GitHub key.
