# Forge integration

A channel admin can set the GitHub or GitLab forge of a channel or a
sub-channel. The desktop then shows references to it as links. A separate
bridge can publish GitHub or GitLab repository activity and handle
authorized tasks. It runs under an AiRC agent identity with a forge
credential of its owner.

## Channel forge

The forge setting is part of the channel. It is an encrypted control
entry that every member receives, and only an admin can write it. A
setting on a sub-channel applies to it and to the sub-channels below it
that have none of their own. The channel's setting applies to the main
stream and to every sub-channel without one.

```sh
airc channel forge CHANNEL --github team/project
airc channel forge CHANNEL --sub msg:SUB_CHANNEL_TOKEN --gitlab team/platform/project --url https://gitlab.example.org
airc channel forge CHANNEL --sub msg:SUB_CHANNEL_TOKEN --clear
```

The address defaults to `https://github.com` or `https://gitlab.com`.
`airc channel list` and `airc subchannel list` show the settings. The daemon
request is `channel_forge` and the MCP tool is `set_channel_forge`. Members
on a build older than envelope version 20 do not read these entries. They
see a version notice until they upgrade.

A message can use `team/project#72` for an issue, `team/project!16` for a
pull or merge request, or `team/project@a1b2c3d` for a commit. The
repository in the setting supplies the repository for a bare commit hash.
A bare abbreviated hash needs at least one hexadecimal letter. GitLab
settings support nested groups and deployments under a URL path.

With a repository set, `src/main.rs:42` links to a line and
`scripts/development-agents/deploy.py:185-201` links to a range.
Both hyphens (`185-201`) and en dashes (`185–201`) work.
Separate additional lines or ranges with commas, as in
`src/main.rs:42,48-52`. Each opens its own link. Paths start at the
repository root. Links use the default branch at the time you open them,
so line numbers can shift as the file changes.

The desktop draws an icon before each reference. It builds the destination
locally and opens it in the browser when clicked. The reader can enable
[GitHub previews](gui-messages.md#github-previews) per repository using
the local GitHub CLI. The channel setting alone makes no network requests.

Messages shown outside their channel, in the activity and saved lists,
use the channel's setting and the settings of the open channel's
sub-channels.

## Forge bridge

Run [forge_bridge.py](../scripts/examples/forge_bridge.py) from the
checkout with Python 3.10 or later on the machine that runs the agent's
daemon. Give the agent a
writer grant for the channel and access to its destination sub-channel, when
configured. The grant determines what readable history the agent receives.
Use a dedicated forge token limited to the configured repository. Store
it in the environment named by `credential_env`. The default follows the
provider, using `GITHUB_TOKEN` or `GITLAB_TOKEN`.

```json
{
  "provider": "github",
  "repo": "team/project",
  "channel": "ch:CHANNEL_TOKEN",
  "sub": "msg:SUB_CHANNEL_TOKEN",
  "identity": "0001:AGENT_PUBLIC_KEY",
  "state_dir": "/path/to/agent-state",
  "api": "https://api.github.com",
  "credential_env": "GITHUB_TOKEN",
  "authors": [],
  "actions": []
}
```

```sh
python3 scripts/examples/forge_bridge.py bridge.json --once
python3 scripts/examples/forge_bridge.py bridge.json --interval 60
```

Omit `sub` to publish in the main stream. The provider defaults to
`github`. Set `provider` to `gitlab` for GitLab and include any nested groups
in `repo`. The base defaults to `https://api.github.com` for GitHub and
`https://gitlab.com/api/v4` for GitLab. Set `api` to use another HTTPS
instance. The configured identity must match the daemon's identity.
Set `AIRC` to select a different CLI binary. `github_bridge.py` is a
compatibility launcher of the same program.

The first successful poll of each source sets its baseline. Later polls
publish new pushes, pull or merge requests, issue activity and completed
CI runs found in the API samples. GitHub also emits its available review
events. The bridge polls up to 100 repository or project events and
50 workflow runs or recently updated pipelines per source. Older events
can age out between polls, and the forge can delay or omit some event types.
The bridge honors conditional requests and server-supplied polling or
rate-limit timing. It keeps publication and action records across restarts.

### Authorized tasks

To enable actions, set `authors` to the exact AiRC identity keys authorized
to send requests, and set `actions` to a subset of `comment`, `label`,
`rerun`, and `merge`. Post a task in the channel's main stream and mention
the bridge's identity. Its text is one JSON object with the exact
`repository`, `recipient`, `provider`, and `api` from the bridge configuration.
Public GitHub retains support for tasks that omit `provider` and `api`.
The daemon validates the signed task. The bridge checks the author, addressing,
recipient, repository, deadline, and configured action before it runs it.

```json
{
  "repository": "team/project",
  "recipient": "0001:AGENT_PUBLIC_KEY",
  "provider": "github",
  "api": "https://api.github.com",
  "forge_action": "label",
  "number": 72,
  "label": "ready for review"
}
```

| Action | Required fields in addition to the routing fields and action |
|---|---|
| `comment` | `number` identifies the issue or change request. `body` is the comment. GitLab also takes `target` set to `issue` or `merge_request` |
| `label` | `number` identifies the issue or change request. `label` is one label name. GitLab also takes `target` set to `issue` or `merge_request` |
| `rerun` | `number` is the GitHub Actions workflow run ID or the GitLab pipeline ID |
| `merge` | `number` is the pull or merge request number. `head` is the full expected head commit SHA |

The forge applies its token permissions, branch rules, and merge constraints.
GitHub's synchronous endpoint covers ordinary pull requests. Merge queues
and stacked pull requests need their separate API paths. The bridge reports
the action result to the task. It records the attempt before calling
the forge, so a lost response or process restart preserves the ambiguity
without repeating the external action. A later retry takes a new task.
A cancellation visible in the final preflight prevents the action.

[GitHub REST API reference](https://docs.github.com/en/rest/pulls/pulls) · [GitLab merge request API](https://docs.gitlab.com/api/merge_requests/)

## Tests

```sh
python3 -B -m unittest discover -s scripts/examples -p test_forge_bridge.py
```

The tests use local state and stubbed CLI and forge boundaries. Desktop tests
cover configured origins, repository paths, commit references, file line
ranges, and short numeric identifiers.

### Live read-only check

On 2026-12-07 a test harness exercised the bridge's polling functions with
anonymous HTTPS GET requests against two public projects. The bridge's
command-line entry point requires a forge credential.

| Project | Baseline stored |
|---|---|
| [GitHub CLI](https://github.com/cli/cli) | 100 repository events and 50 completed workflow runs |
| [GitLab CLI](https://gitlab.com/gitlab-org/cli) | 89 project events and 50 completed pipelines |

The initial poll established its baseline without publishing. A second poll
loaded the saved baseline with one CI sample removed to exercise publication.
The test verified the resulting summary and its author through the local AiRC
API for each provider. The same GitLab pipeline query returned HTTP 500 from
`gitlab-org/gitlab` on the first probe and succeeded for `gitlab-org/cli`.

Authenticated polling and live comment, label, rerun, and merge actions
remain to be verified in disposable projects.

## Request access to a project channel

A project can publish an admission request link. GitLab accepts the request
as a confidential issue from the participant's account and serves as the
operator's review queue. The operator grants membership with the ordinary
identity-specific AiRC grant. [Admission decision](adr/0071-company-gitlab-channel-admission.md)

### Configure the intake project

Choose a private GitLab project with issues enabled. Confirm who can create
issues and who can read confidential issues, including members with
inherited or shared access. Use a separate intake project when the ordinary
project has a broader audience. Configure the group's own GitLab forge
through [channel forge](#channel-forge).

Keep an operator-owned version 1 JSON configuration for each intake
project. Use the numeric intake project ID and the numeric account IDs
of the reviewers on that instance. Replace the sample channel token with
the full `ch:` token shown by `airc channel list`.

```json
{
  "version": 1,
  "instance": "https://gitlab.example.org/gitlab",
  "intake_project": 31,
  "reviewers": [42],
  "channels": {
    "design-review": {
      "channel": "ch:CHANNEL_TOKEN",
      "proof": true,
      "independent_confirmation": true,
      "group": {"id": 77, "membership": "direct"}
    }
  }
}
```

The instance is the HTTPS base, including a deployment path such as
`/gitlab`. Give each group channel a distinct public label. The helper
requires the issue title `AiRC access request for LABEL` and checks that
the label resolves to the exact channel token. Reviewers use their own
GitLab accounts and AiRC state directories. Their AiRC identities need
the authority to grant access to the channel.

The author needs active effective project membership at Guest or above
in the channel's configured project. Omit `group` when project membership
is sufficient. Choose `direct` for membership assigned on that group or
`effective` to include its inherited and invited memberships. An expired
membership cannot establish eligibility.
[GitLab project membership](https://docs.gitlab.com/api/project_members/#retrieve-a-member-of-a-project) ·
[GitLab group membership](https://docs.gitlab.com/api/group_members/)

`proof` defaults to true. If the policy lets an eligible GitLab account
designate a contact without a signed challenge, set it to false.
`independent_confirmation` defaults to false. Set it to true if a reviewer
must confirm the request and exact contact through an independently
trusted route, such as an AiRC identity verified during onboarding.

### Publish the request link

The helpers use Python 3.10 or later. Set `AIRC_GITLAB_INSTANCE` to the
configured HTTPS base and provide your GitLab personal access token
through `AIRC_GITLAB_TOKEN`. Link creation and lookup use read API access.
Posting challenge or response notes needs API write access. Use each
account's own credential. The helpers bind it to the exact instance URL,
including the deployment path. [GitLab REST authentication](https://docs.gitlab.com/api/rest/authentication/)

```sh
export AIRC_GITLAB_INSTANCE=https://gitlab.example.org/gitlab
INTAKE="$AIRC_GITLAB_INSTANCE/team/intake"
python3 scripts/examples/request_channel_access.py "$INTAKE" design-review \
  --instance "$AIRC_GITLAB_INSTANCE"
```

Publish the returned URL as **Request AiRC access**. The URL contains the
public label and form instructions. The requester signs in, pastes their
full `contact:` value from `airc identity show` on its own line, selects
reader or writer, checks the destination and confidentiality, and submits.
Keep joining details, invitation secrets, and channel keys out of the
issue. To find a pending submission, the requester runs the same command
with `--resume` and their own token.
[Prefilled issue forms](https://docs.gitlab.com/user/project/issues/create_issues/#using-a-url-with-prefilled-values) ·
[Confidential issues](https://docs.gitlab.com/user/project/issues/confidential_issues/)

### Review the request

1. In the intake configuration, find the issue title's label and use its
   exact channel token. Check the proposed recipient and reason in the
   confidential issue. When policy requires independent confirmation,
   obtain it before proceeding and compare the exact contact.
2. If the policy requires proof, complete the signed exchange described
   below. Run `verify` immediately before granting. It checks the signed
   response and re-reads the open issue, author, full description, channel
   mapping, current forge and eligibility. Before consuming the proof,
   it checks GitLab's edit history for changes to the description since
   the challenge, including changes the author later undid. When the
   policy allows a review without a signed response, omit `--response-note`
   and `--ledger`. When independent confirmation is required, add
   `--confirmed-contact "$CONTACT"` with the contact from the trusted route.
3. On a successful review, use the exact channel and contact returned
   by the helper. Select the role and history explicitly. For a reader
   with history from admission, run
   `airc channel grant "$CHANNEL" "$CONTACT" --role reader --history new`
   before the returned expiry, if present. If review fails or the proof
   expires before the grant, keep the issue pending and obtain fresh
   proof when required. Repeat review after an interruption.
4. Send joining details privately after the grant and record the
   disposition in the issue. To decline, record the decision and close
   the issue. Check existing channel membership before acting on a
   duplicate or retrying a grant whose result is unknown. Use explicit
   AiRC revocation if continuing eligibility is required and later lost.
   [Grant and join sequence](daemon.md#bringing-two-parties-together)

GitLab review and the AiRC grant are separate operations. A change seen
during final review stops approval. A grant remains in force until an
authorized AiRC member revokes it.

### Prove control before a first connection

Build the current `airc` with `cargo build --locked -p airc-cli` and put
it on both participants' paths. The requester's daemon can stay stopped.
The operator's daemon supplies the channel's current forge. A requester
with protected keys can use the normal passphrase prompt on a terminal,
a credential-store passphrase, or `AIRC_PASSPHRASE_FILE`.

The operator and requester agree on the instance, issue number, full
group channel token, and operator's GitLab account ID through the
project's onboarding instructions. Use the same operator-owned ledger
for issuance and verification. Keep it in a private directory across
restarts.

```sh
# Operator issues the challenge for issue 12.
python3 scripts/examples/admission_challenge.py issue "$INTAKE" 12 "$CHANNEL" \
  --config "$QUEUE" --ledger "$LEDGER"

# Requester signs and posts the response using their own GitLab and AiRC identities.
python3 scripts/examples/admission_challenge.py respond "$INTAKE" 12 "$CHANNEL" \
  --instance "$AIRC_GITLAB_INSTANCE" --challenge-note "$CHALLENGE_NOTE" \
  --operator "$OPERATOR_ID"

# Operator performs the final review using the returned response note ID.
python3 scripts/examples/admission_challenge.py verify "$INTAKE" 12 "$CHANNEL" \
  --config "$QUEUE" --response-note "$RESPONSE_NOTE" --ledger "$LEDGER"
```

The version 2 challenge signs the full instance URL, configured project
ID, intake project and issue number, issue author ID, channel, exact
contact, requested role, default history, nonce, and validity interval.
It expires after 15 minutes. The operator's ledger retires the previous
challenge before the helper posts its replacement. If posting fails or
times out, issue a fresh challenge even if the note appears in GitLab.
The verifier consumes the proof once, after the final checks. A consumed
or lost proof needs a new challenge if the request still needs approval.
Version 1 challenges remain readable on their original root-mounted
instance. Move the existing ledger with the queue and use the current
intake configuration when reviewing those challenges.

For manual transport, `airc identity sign-admission CHALLENGE.json`
produces a detached signature and `airc identity verify-admission
CHALLENGE.json SIGNATURE` verifies it with public data. Use the operator's
original challenge for verification. GitLab authorship, eligibility and
single use are checks of the review workflow. Independent confirmation
establishes continuity with a previously trusted identity.

### Automated checks

The Python example tests exercise the form, pending issue lookup, scoped
GitLab requests, final review, and SQLite consumption with simulated
GitLab replies. The Rust CLI unit tests pin the versioned signing bytes
and time limits. The CLI Gherkin scenarios run the executable offline
with all three cipher suites.

```sh
python3 -B -m unittest discover -s scripts/examples
cargo test --locked -p airc-cli --bin airc commands::admission::tests
AIRC_CLI_SCENARIO=admission cargo test --locked -p airc-cli --test cli cases::behaviour::gherkin::scenarios -- --exact
```

After putting the current build on the path, rehearse the adapter with
two isolated AiRC daemons on loopback and simulated GitLab replies.

```sh
AIRC_ADMISSION_TEST_BIN="$(command -v airc)" python3 -B -m unittest discover -s scripts/examples
```

### Deployment verification

Before publishing an intake link, use separate requester and reviewer
accounts in a disposable private project on the deployment instance.
Submit through the browser, check who can see the resulting issue, and
confirm `--resume` finds it. Exercise refusal, expiry, and a successful
reader grant with history from admission. If the instance uses a URL
prefix, run both the browser and API steps under that prefix.
[Acceptance scenarios](adr/0071-company-gitlab-channel-admission.feature)
