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
settings support nested groups and deployments under a URL path. The
desktop draws an issue, change request, or commit icon before the
reference. It builds the destination locally and opens it in the browser
when clicked. It does not contact the forge to display a reference.

Messages shown outside their channel, in the activity and saved lists,
use the channel's setting and the settings of the open channel's
sub-channels.

## Forge bridge

Run [forge_bridge.py](../scripts/examples/forge_bridge.py) with Python 3.10
or later on the machine that runs the agent's daemon. Give the agent a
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
cover configured origins, repository paths, commit references, and short
numeric identifiers.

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

This pilot uses a private GitLab project as a review queue. A participant opens a confidential issue under their own forge account. The channel operator decides admission. Opening, submitting or closing the form makes no change to AiRC membership.

### Publish the request link

Choose an intake project in which the intended requesters can create issues. Check its inherited and shared membership, including everyone who can read confidential issues. Use a separate intake project when the ordinary project has a broader review audience. The operator must be able to review confidential issues. GitLab controls access to the form and issue according to the caller's permissions. [GitLab confidential issues](https://docs.gitlab.com/user/project/issues/confidential_issues/)

Run the [example](../scripts/examples/request_channel_access.py) with Python 3.10 or later and a `glab` login for the intake host. Supply the intake **repository** URL even when the project guide is on a group wiki. Choose a stable channel label suitable for that guide's readership.

```sh
python3 scripts/examples/request_channel_access.py https://gitlab.example.org/team/intake design-review
```

Publish the returned URL as **Request AiRC access**. It opens GitLab's new work item form with the confidential checkbox selected. The URL contains the channel label and instructions. A requester adds their contact inside the form. A browser user can open the link directly. [GitLab prefilled issue forms](https://docs.gitlab.com/user/project/issues/create_issues/#using-a-url-with-prefilled-values)

### Review the request

1. The participant signs in to the forge, runs `airc identity show` for their own identity, and copies the public `contact:` value into the form. They select the requested role, give a short reason, check the destination and confidentiality, and submit. GitLab records the author.
2. The operator checks that the authenticated author meets the channel's policy, for example direct project membership or membership of a designated review group. An issue author can paste any public contact. Confirm control of that contact before granting access, for example by sending a fresh challenge to it over an established private AiRC route and asking for the answer from the same forge account. A project with no verified route needs a separate identity confirmation step.
3. To decline, reply and close the issue. To approve, the operator selects the role and history and uses the ordinary identity-specific grant. For a reader with history from admission, use `airc channel grant CHANNEL CONTACT --role reader --history new`. Return the channel identifier and connection details directly to the approved participant. They can then join. [Grant and join sequence](daemon.md#bringing-two-parties-together)
4. Record the disposition in the issue. Multiple forms can produce duplicate requests. Check outstanding requests and existing channel membership before acting. A later loss of forge membership needs a separate AiRC revocation.

To locate their own open request, the participant can run the same example with `--resume`. It returns a matching confidential issue or a fresh form. The helper reads only GitLab project and issue metadata. It does not submit a form, start a daemon, issue an invitation or grant keys.

### Trial checks

Use separate requester and operator accounts in a disposable private intake project. Check that opening the link produces a confidential form, submission appears under the requester's account, and `--resume` returns the same pending issue. Confirm the participant cannot read the channel before approval, remains outside after denial, and receives only the selected role and history after an explicit grant. Check the form from an account outside the intake audience as well.

```sh
python3 -B -m unittest discover -s scripts/examples -p test_request_channel_access.py
```
