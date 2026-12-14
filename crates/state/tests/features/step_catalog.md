# State step catalog

Steps are grouped by the operation or observation they express. The
keywords show where a step can be used. Matchers are listed as registered,
with a link to the Rust binding for each runner.

## Create state files without overwriting existing entries

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `the operator created a state file with a binary record` | [File creation](../behaviour/creation.rs) |
| When | `the operator creates a state file with a binary record` | [File creation](../behaviour/creation.rs) |
| When | `the operator tries to create the file with different contents` | [File creation](../behaviour/creation.rs) |
| Then | `the state file contains the complete record` | [File creation](../behaviour/creation.rs) |
| Then | `creation is refused because the path is in use` | [File creation](../behaviour/creation.rs) |
| Given | `the state file path is a symbolic link to an absent file` | [File creation](../behaviour/creation.rs) |
| Then | `the link remains and its target is still absent` | [File creation](../behaviour/creation.rs) |

## Upgrade files and preserve private backups

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `a state file of version {int}` | [Upgrade backups](../behaviour/backups.rs) |
| Given | `^the backup path holds (.+)$` | [Upgrade backups](../behaviour/backups.rs) |
| When | `the operator upgrades the state file` | [Upgrade backups](../behaviour/backups.rs) |
| Then | `the state file contains the upgraded bytes` | [Upgrade backups](../behaviour/backups.rs) |
| Then | `a private backup of version {int} contains the original bytes` | [Upgrade backups](../behaviour/backups.rs) |
| Then | `the upgrade is refused because the backup path is in use` | [Upgrade backups](../behaviour/backups.rs) |
| Then | `the state file still contains the original bytes` | [Upgrade backups](../behaviour/backups.rs) |
| Then | `the existing backup stays unchanged` | [Upgrade backups](../behaviour/backups.rs) |

## Move state directories and preserve occupied locations

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `the earlier state directory holds an identity` | [Relocation](../../src/paths/behaviour.rs) |
| Given | `^the earlier location is (absent\|empty)$` | [Relocation](../../src/paths/behaviour.rs) |
| Given | `^the new location is (absent\|empty)$` | [Relocation](../../src/paths/behaviour.rs) |
| Given | `the new location holds a different identity` | [Relocation](../../src/paths/behaviour.rs) |
| Given | `the new location contains an unrelated file` | [Relocation](../../src/paths/behaviour.rs) |
| When | `the operator relocates the state directory` | [Relocation](../../src/paths/behaviour.rs) |
| When | `the operator uses that directory as the new location` | [Relocation](../../src/paths/behaviour.rs) |
| Then | `the new location holds the identity and its saved state` | [Relocation](../../src/paths/behaviour.rs) |
| Then | `the earlier directory is gone` | [Relocation](../../src/paths/behaviour.rs) |
| Then | `both locations keep their own identities and saved state` | [Relocation](../../src/paths/behaviour.rs) |
| Then | `the relocation succeeds` | [Relocation](../../src/paths/behaviour.rs) |
| Then | `the new location keeps the unrelated file` | [Relocation](../../src/paths/behaviour.rs) |
| Then | `the earlier location stays unchanged` | [Relocation](../../src/paths/behaviour.rs) |
| Then | `the new location stays absent` | [Relocation](../../src/paths/behaviour.rs) |

## Stop a daemon before moving its directory

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `a daemon serves the earlier state directory` | [Relocation](../../src/paths/behaviour.rs) |
| When | `the daemon stops` | [Relocation](../../src/paths/behaviour.rs) |
| Then | `relocation is refused while the daemon is running` | [Relocation](../../src/paths/behaviour.rs) |

## Read, set, and inspect daemon settings

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `the daemon settings file contains:` | [Daemon settings](../behaviour/settings.rs) |
| Given | `the settings file uses CRLF line endings` | [Daemon settings](../behaviour/settings.rs) |
| Given, When | `the operator sets these daemon settings:` | [Daemon settings](../behaviour/settings.rs) |
| When | `^the operator (reads\|opens\|saves) the daemon settings$` | [Daemon settings](../behaviour/settings.rs) |
| Then | `the daemon settings have their default values` | [Daemon settings](../behaviour/settings.rs) |
| Then | `the daemon settings are:` | [Daemon settings](../behaviour/settings.rs) |
| Then | `the settings directory stays absent` | [Daemon settings](../behaviour/settings.rs) |
| Then | `^the settings refusal (is\|contains\|starts with) "([^"]+)"$` | [Daemon settings](../behaviour/settings.rs) |
| Then | `the saved settings document contains:` | [Daemon settings](../behaviour/settings.rs) |
| Then | `the saved settings document starts with:` | [Daemon settings](../behaviour/settings.rs) |
| Then | `the settings document keeps its original bytes` | [Daemon settings](../behaviour/settings.rs) |
| Then | `the original settings document is the only file in the directory` | [Daemon settings](../behaviour/settings.rs) |

## Upgrade or refuse settings files by version

| Keyword | Step or matcher | Binding |
|---|---|---|
| Then | `the backup for version {int} contains the original settings document` | [Daemon settings](../behaviour/settings.rs) |
| Then | `there is no settings backup for version {int}` | [Daemon settings](../behaviour/settings.rs) |
| Then | `the daemon refuses version {int} and reports that it supports version {int}` | [Daemon settings](../behaviour/settings.rs) |

## Configure and check routing options

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `the operator saves direct-only daemon settings` | [Daemon settings](../behaviour/settings.rs) |
| Then | `the daemon reports these unusual relay addresses:` | [Daemon settings](../behaviour/settings.rs) |
| When | `the operator applies these relay flags:` | [Daemon settings](../behaviour/settings.rs) |
| Then | `^"([^"]+)" is (valid\|invalid) as a relay URL$` | [Daemon settings](../behaviour/settings.rs) |
