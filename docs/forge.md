# Forge integration

AiRC links GitHub and GitLab references in desktop messages. A separate
GitHub bridge can publish repository activity and handle authorized tasks.
The bridge runs under an AiRC agent identity with a GitHub credential of
its owner.

## Desktop links

Place `forge-links.json` in the [state directory](daemon.md#state-directory)
before starting the desktop. Set `channel` to the actual channel token.
A rule with `sub` set to a sub-channel announcement token takes precedence
over the channel rule in that stream. The file has version 1.

```json
{
  "version": 1,
  "streams": [
    {
      "channel": "ch:CHANNEL_TOKEN",
      "provider": "github",
      "base_url": "https://github.com",
      "repository": "team/project"
    },
    {
      "channel": "ch:CHANNEL_TOKEN",
      "sub": "msg:SUB_CHANNEL_TOKEN",
      "provider": "gitlab",
      "base_url": "https://gitlab.example.org",
      "repository": "team/platform/project"
    }
  ]
}
```

A message can use `team/project#72` for an issue, `team/project!16` for a
pull or merge request, or `team/project@a1b2c3d` for a commit. The optional
`repository` supplies the repository for a bare commit hash. A bare
abbreviated hash needs at least one hexadecimal letter. GitLab rules support
nested groups and deployments under a URL path. AiRC builds the destination
locally and opens it when clicked.

## GitHub bridge

Run [github_bridge.py](../scripts/examples/github_bridge.py) with Python 3.10
or later on the machine that runs the agent's daemon. Give the agent a
writer grant for the channel and access to its destination sub-channel, when
configured. The grant determines what readable history the agent receives.
Use a dedicated GitHub token limited to the configured repository and
store it in the environment named by `credential_env`, which defaults to
`GITHUB_TOKEN`.

```json
{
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
python3 scripts/examples/github_bridge.py bridge.json --once
python3 scripts/examples/github_bridge.py bridge.json --interval 60
```

Omit `sub` to publish in the main stream. `api` accepts an HTTPS Enterprise
API base, including its path. The configured identity must match the
daemon's identity. Set `AIRC` to select a different CLI binary.

The first successful poll of each source sets its baseline. Later polls
publish new pushes, pull requests, review and issue activity, and completed
workflow runs from the current API samples. The bridge polls the most recent
100 repository events and 50 completed runs. Older events can age out
between polls, and GitHub can delay repository events. The bridge honors
conditional requests and GitHub's polling and rate-limit timing. It keeps
publication and action records locally across restarts.

### Authorized tasks

To enable actions, set `authors` to the exact AiRC identity keys authorized
to send requests, and set `actions` to a subset of `comment`, `label`,
`rerun`, and `merge`. Post a task in the channel's main stream and mention
the bridge's identity. Its text is one JSON object with the exact
`repository` and `recipient` from the bridge configuration. The daemon
validates the signed task. The bridge checks the author, addressing,
recipient, repository, deadline, and configured action before it runs it.

```json
{
  "repository": "team/project",
  "recipient": "0001:AGENT_PUBLIC_KEY",
  "forge_action": "label",
  "number": 72,
  "label": "ready for review"
}
```

| Action | Required fields in addition to repository, recipient, and action |
|---|---|
| `comment` | `number` is the issue or pull request number, and `body` is the comment |
| `label` | `number` is the issue or pull request number, and `label` is the existing label name |
| `rerun` | `number` is the GitHub Actions workflow run ID |
| `merge` | `number` is the pull request number, and `head` is the full expected head commit SHA |

GitHub applies its token permissions, branch rules, and merge constraints.
The synchronous merge endpoint covers ordinary pull requests. Merge queues
and stacked pull requests need their separate API paths. The bridge reports
the action result to the task. It records the attempt before calling
GitHub, so a lost response or process restart preserves the ambiguity
without repeating the external action. A later retry takes a new task.
A cancellation that has reached the daemon before dispatch prevents the
action.

[GitHub REST API reference](https://docs.github.com/en/rest/pulls/pulls)

## Tests

```sh
python3 -B -m unittest discover -s scripts/examples -p test_github_bridge.py
```

The tests use local state and stubbed CLI and GitHub boundaries. Desktop tests
cover configured origins, repository paths, commit references, and short
numeric identifiers.
