# State step catalog

Steps are grouped by the operation or observation they express. The
keywords show where a step can be used. Matchers are listed as registered,
with a link to the Rust binding for each runner.

## Create state files without overwriting existing entries

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `the operator created a state file with a binary record` | [File creation](../behaviour/creation.rs#L37) |
| When | `the operator creates a state file with a binary record` | [File creation](../behaviour/creation.rs#L38) |
| When | `the operator tries to create the file with different contents` | [File creation](../behaviour/creation.rs#L43) |
| Then | `the state file contains the complete record` | [File creation](../behaviour/creation.rs#L48) |
| Then | `creation is refused because the path is in use` | [File creation](../behaviour/creation.rs#L54) |
| Given | `the state file path is a symbolic link to an absent file` | [File creation](../behaviour/creation.rs#L63) |
| Then | `the link remains and its target is still absent` | [File creation](../behaviour/creation.rs#L70) |

## Upgrade files and preserve private backups

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `a state file of version {int}` | [Upgrade backups](../behaviour/backups.rs#L97) |
| Given | `^the backup path holds (.+)$` | [Upgrade backups](../behaviour/backups.rs#L104) |
| When | `the operator upgrades the state file` | [Upgrade backups](../behaviour/backups.rs#L144) |
| Then | `the state file contains the upgraded bytes` | [Upgrade backups](../behaviour/backups.rs#L159) |
| Then | `a private backup of version {int} contains the original bytes` | [Upgrade backups](../behaviour/backups.rs#L168) |
| Then | `the upgrade is refused because the backup path is in use` | [Upgrade backups](../behaviour/backups.rs#L180) |
| Then | `the state file still contains the original bytes` | [Upgrade backups](../behaviour/backups.rs#L191) |
| Then | `the existing backup stays unchanged` | [Upgrade backups](../behaviour/backups.rs#L196) |

## Move state directories and preserve occupied locations

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `the earlier state directory holds an identity` | [Relocation](../../src/paths/behaviour.rs#L93) |
| Given | `^the earlier location is (absent\|empty)$` | [Relocation](../../src/paths/behaviour.rs#L98) |
| Given | `^the new location is (absent\|empty)$` | [Relocation](../../src/paths/behaviour.rs#L108) |
| Given | `the new location holds a different identity` | [Relocation](../../src/paths/behaviour.rs#L113) |
| Given | `the new location contains an unrelated file` | [Relocation](../../src/paths/behaviour.rs#L120) |
| When | `the operator relocates the state directory` | [Relocation](../../src/paths/behaviour.rs#L135) |
| When | `the operator uses that directory as the new location` | [Relocation](../../src/paths/behaviour.rs#L140) |
| Then | `the new location holds the identity and its saved state` | [Relocation](../../src/paths/behaviour.rs#L150) |
| Then | `the earlier directory is gone` | [Relocation](../../src/paths/behaviour.rs#L156) |
| Then | `both locations keep their own identities and saved state` | [Relocation](../../src/paths/behaviour.rs#L161) |
| Then | `the relocation succeeds` | [Relocation](../../src/paths/behaviour.rs#L168) |
| Then | `the new location keeps the unrelated file` | [Relocation](../../src/paths/behaviour.rs#L173) |
| Then | `the earlier location stays unchanged` | [Relocation](../../src/paths/behaviour.rs#L182) |
| Then | `the new location stays absent` | [Relocation](../../src/paths/behaviour.rs#L191) |

## Stop a daemon before moving its directory

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `a daemon serves the earlier state directory` | [Relocation](../../src/paths/behaviour.rs#L126) |
| When | `the daemon stops` | [Relocation](../../src/paths/behaviour.rs#L145) |
| Then | `relocation is refused while the daemon is running` | [Relocation](../../src/paths/behaviour.rs#L196) |

## Read, set, and inspect daemon settings

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `the daemon settings file contains:` | [Daemon settings](../behaviour/settings.rs#L103) |
| Given | `the settings file uses CRLF line endings` | [Daemon settings](../behaviour/settings.rs#L108) |
| Given, When | `the operator sets these daemon settings:` | [Daemon settings](../behaviour/settings.rs#L114) |
| When | `^the operator (reads\|opens\|saves) the daemon settings$` | [Daemon settings](../behaviour/settings.rs#L122) |
| Then | `the daemon settings have their default values` | [Daemon settings](../behaviour/settings.rs#L139) |
| Then | `the daemon settings are:` | [Daemon settings](../behaviour/settings.rs#L145) |
| Then | `the settings directory stays absent` | [Daemon settings](../behaviour/settings.rs#L155) |
| Then | `^the settings refusal (is\|contains\|starts with) "([^"]+)"$` | [Daemon settings](../behaviour/settings.rs#L172) |
| Then | `the saved settings document contains:` | [Daemon settings](../behaviour/settings.rs#L188) |
| Then | `the saved settings document starts with:` | [Daemon settings](../behaviour/settings.rs#L199) |
| Then | `the settings document keeps its original bytes` | [Daemon settings](../behaviour/settings.rs#L210) |
| Then | `the original settings document is the only file in the directory` | [Daemon settings](../behaviour/settings.rs#L218) |

## Upgrade or refuse settings files by version

| Keyword | Step or matcher | Binding |
|---|---|---|
| Then | `the backup for version {int} contains the original settings document` | [Daemon settings](../behaviour/settings.rs#L230) |
| Then | `there is no settings backup for version {int}` | [Daemon settings](../behaviour/settings.rs#L238) |
| Then | `the daemon refuses version {int} and reports that it supports version {int}` | [Daemon settings](../behaviour/settings.rs#L248) |

## Configure and check routing options

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `the operator saves direct-only daemon settings` | [Daemon settings](../behaviour/settings.rs#L133) |
| Then | `the daemon reports these unusual relay addresses:` | [Daemon settings](../behaviour/settings.rs#L163) |
| When | `the operator applies these relay flags:` | [Daemon settings](../behaviour/settings.rs#L258) |
| Then | `^"([^"]+)" is (valid\|invalid) as a relay URL$` | [Daemon settings](../behaviour/settings.rs#L273) |
