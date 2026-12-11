# Daemon step catalog

Steps are grouped by the operation or observation they express. The
keywords show where a step can be used. Matchers are listed as registered,
with a link to the Rust binding for each runner.

## Start and stop daemons and contact endpoints

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `a former owner, an active owner, and an agent with separate identities` | [Delegation adoption](../owner_contacts/adoption.rs#L147) |
| Given | `the agent starts` | [Delegation adoption](../owner_contacts/adoption.rs#L208) |
| When | `the agent stops` | [Delegation adoption](../owner_contacts/adoption.rs#L213) |
| When | `the agent restarts` | [Delegation adoption](../owner_contacts/adoption.rs#L218) |
| Given | `a provider and watcher with separate daemon identities` | [Owner contact sockets](../owner_contacts/behaviour.rs#L154) |
| Given, When | `^the (provider\|watcher) starts$` | [Owner contact sockets](../owner_contacts/behaviour.rs#L169) |
| Given | `the watcher announces its endpoint before the pairing is installed` | [Owner contact sockets](../owner_contacts/behaviour.rs#L175) |
| When | `the operator attempts to start the watcher` | [Owner contact sockets](../owner_contacts/behaviour.rs#L246) |
| When | `^the (provider\|watcher) stops$` | [Owner contact sockets](../owner_contacts/behaviour.rs#L317) |
| When | `both daemons stop` | [Owner contact sockets](../owner_contacts/behaviour.rs#L369) |
| Given | `a watcher with an owner-only route to a contact` | [Owner contact sockets](../owner_contacts/behaviour.rs#L386) |
| Given | `the watcher starts with ordinary peer discovery enabled` | [Owner contact sockets](../owner_contacts/behaviour.rs#L415) |
| When | `the provider starts as an ordinary peer` | [Owner contact sockets](../owner_contacts/behaviour.rs#L519) |
| When | `the watcher and all test peers stop` | [Owner contact sockets](../owner_contacts/behaviour.rs#L554) |

## Read and validate owner contact settings

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^a version (\d+) owner contact file$` | [Owner contact reader](../../src/owner_contacts/behaviour.rs#L93) |
| Given | `owner-contacts.yaml contains` | [Owner contact reader](../../src/owner_contacts/behaviour.rs#L102) |
| Given | `^its (watch\|share) list contains a bare address$` | [Owner contact reader](../../src/owner_contacts/behaviour.rs#L112) |
| Given | `^its (watch\|share) list contains an address mapping (with\|without) a pin$` | [Owner contact reader](../../src/owner_contacts/behaviour.rs#L117) |
| Given | `^its (watch\|share) list contains this route$` | [Owner contact reader](../../src/owner_contacts/behaviour.rs#L127) |
| When | `the daemon reads the owner contact file` | [Owner contact reader](../../src/owner_contacts/behaviour.rs#L136) |
| When | `the daemon checks the owner contact file` | [Owner contact reader](../../src/owner_contacts/behaviour.rs#L141) |
| Then | `^it reads (\d+) (watch\|share) routes? for the configured owner$` | [Owner contact reader](../../src/owner_contacts/behaviour.rs#L146) |
| Then | `the route supplies no peer authentication pin` | [Owner contact reader](../../src/owner_contacts/behaviour.rs#L164) |
| Then | `the daemon reads exactly the mapped endpoint's peer authentication pin` | [Owner contact reader](../../src/owner_contacts/behaviour.rs#L169) |
| Then | `it refuses the file because an address mapping requires version 2` | [Owner contact reader](../../src/owner_contacts/behaviour.rs#L177) |
| Then | `^it reports a settings error containing "([^"]+)"$` | [Owner contact reader](../../src/owner_contacts/behaviour.rs#L187) |
| Then | `^it reports version (\d+) as newer than this build$` | [Owner contact reader](../../src/owner_contacts/behaviour.rs#L197) |
| Then | `the owner contact file stays byte for byte unchanged` | [Owner contact reader](../../src/owner_contacts/behaviour.rs#L207) |
| Given, When | `^the (provider\|watcher) configures owner contacts with (the full history\|the enrollment\|the journal pin):$` | [Owner contact sockets](../owner_contacts/behaviour.rs#L181) |
| When | `the operator checks the watcher's owner contact file` | [Owner contact sockets](../owner_contacts/behaviour.rs#L213) |
| Given | `the watcher is configured with that history and a malformed watch address` | [Owner contact sockets](../owner_contacts/behaviour.rs#L218) |
| Then | `the offline check reports an invalid address in the first owner entry` | [Owner contact sockets](../owner_contacts/behaviour.rs#L230) |
| Then | `the owner contact file passes the offline check` | [Owner contact sockets](../owner_contacts/behaviour.rs#L241) |
| When | `the watcher keeps the signed history and removes the share route` | [Owner contact sockets](../owner_contacts/behaviour.rs#L288) |

## Pin and exchange verified owner history

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `the provider has the owner's signed enrollment and recovery` | [Owner contact sockets](../owner_contacts/behaviour.rs#L164) |
| Then | `the watcher refuses to serve because it holds no local owner signing key` | [Owner contact sockets](../owner_contacts/behaviour.rs#L261) |
| Then | `its journal has no pin for that owner` | [Owner contact sockets](../owner_contacts/behaviour.rs#L272) |
| Then | `the watcher's journal holds the full owner history` | [Owner contact sockets](../owner_contacts/behaviour.rs#L294) |
| Then | `both daemons have no joined channels` | [Owner contact sockets](../owner_contacts/behaviour.rs#L299) |
| Then | `the watcher's journal receives the full owner history` | [Owner contact sockets](../owner_contacts/behaviour.rs#L305) |
| Then | `the watcher's journal still holds the full owner history in one record` | [Owner contact sockets](../owner_contacts/behaviour.rs#L375) |
| Then | `the watcher's journal holds the enrollment followed by the full owner history` | [Owner contact sockets](../owner_contacts/behaviour.rs#L380) |

## Check peer routes, discovery, and sync

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `the watcher saves the provider as an ordinary peer without route hints` | [Owner contact sockets](../owner_contacts/behaviour.rs#L322) |
| Then | `the saved peer entry has the provider's endpoint and no route hints` | [Owner contact sockets](../owner_contacts/behaviour.rs#L329) |
| Then | `the watcher's only listed peer has the provider's configured address` | [Owner contact sockets](../owner_contacts/behaviour.rs#L342) |
| Then | `the watcher reconnects to the provider with hybrid key exchange` | [Owner contact sockets](../owner_contacts/behaviour.rs#L351) |
| When | `an unrelated peer requests the watcher's discovery addresses` | [Owner contact sockets](../owner_contacts/behaviour.rs#L426) |
| Then | `the watcher returns no discovery addresses` | [Owner contact sockets](../owner_contacts/behaviour.rs#L438) |
| When | `the contact sends a channel sync request to the watcher` | [Owner contact sockets](../owner_contacts/behaviour.rs#L444) |
| Then | `the next two datagrams to the contact are owner history requests` | [Owner contact sockets](../owner_contacts/behaviour.rs#L460) |
| Then | `the watcher has observed no channel sync from the contact` | [Owner contact sockets](../owner_contacts/behaviour.rs#L488) |
| Then | `the contact receives a channel sync reply from the watcher` | [Owner contact sockets](../owner_contacts/behaviour.rs#L493) |
| Then | `the watcher has observed channel sync from the contact` | [Owner contact sockets](../owner_contacts/behaviour.rs#L514) |
| When | `^the watcher adds the (provider\|contact) as an ordinary peer$` | [Owner contact sockets](../owner_contacts/behaviour.rs#L525) |
| Then | `the watcher returns only the ordinary peer's endpoint` | [Owner contact sockets](../owner_contacts/behaviour.rs#L537) |

## Issue and adopt delegations

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^the (former\|active) owner issues a delegation to the agent$` | [Delegation adoption](../owner_contacts/adoption.rs#L154) |
| Given | `the former owner records the signed recovery in its configuration` | [Delegation adoption](../owner_contacts/adoption.rs#L163) |
| Given | `^the agent knows the former owner's recovery from (its configuration\|its journal tail\|its checkpoint)$` | [Delegation adoption](../owner_contacts/adoption.rs#L169) |
| When | `^the agent asks to adopt the (former\|active) owner's delegation (over the local socket\|while stopped)$` | [Delegation adoption](../owner_contacts/adoption.rs#L224) |
| Then | `the agent serves the active owner's delegation` | [Delegation adoption](../owner_contacts/adoption.rs#L244) |
| Then | `adoption is refused because the signer is retired` | [Delegation adoption](../owner_contacts/adoption.rs#L260) |
| Then | `the agent's active delegation file and contact stay unchanged` | [Delegation adoption](../owner_contacts/adoption.rs#L274) |
| Then | `the agent leaves no delegation file` | [Delegation adoption](../owner_contacts/adoption.rs#L284) |
| Then | `the agent's journal data stays unchanged` | [Delegation adoption](../owner_contacts/adoption.rs#L289) |
| When | `the former owner tries to issue a new delegation to the agent` | [Delegation adoption](../owner_contacts/adoption.rs#L305) |
| Then | `issuance is refused because the signer is retired` | [Delegation adoption](../owner_contacts/adoption.rs#L310) |

## Load, validate, and upgrade saved state

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `the unversioned saved state from an earlier daemon` | [Saved state](../../src/state/saved/behaviour.rs#L110) |
| Given | `state.json contains` | [Saved state](../../src/state/saved/behaviour.rs#L115) |
| Given | `a newer saved state with an unfamiliar cursor representation` | [Saved state](../../src/state/saved/behaviour.rs#L125) |
| Given | `^state.json has version (\d+) and a malformed cursor map$` | [Saved state](../../src/state/saved/behaviour.rs#L133) |
| Given | `the daemon has no state directory` | [Saved state](../../src/state/saved/behaviour.rs#L142) |
| When | `the daemon reads the saved state` | [Saved state](../../src/state/saved/behaviour.rs#L147) |
| When | `^the daemon upgrades the saved state(?: again)?$` | [Saved state](../../src/state/saved/behaviour.rs#L152) |
| Then | `it returns the original values with empty defaults` | [Saved state](../../src/state/saved/behaviour.rs#L157) |
| Then | `the upgraded file contains the original values in the current version` | [Saved state](../../src/state/saved/behaviour.rs#L168) |
| Then | `the daemon reports a malformed state file` | [Saved state](../../src/state/saved/behaviour.rs#L253) |
| Then | `the daemon reports the newer version and its supported version` | [Saved state](../../src/state/saved/behaviour.rs#L262) |
| Then | `it returns empty saved state and leaves the directory absent` | [Saved state](../../src/state/saved/behaviour.rs#L272) |
| Then | `the state file contains empty saved state in the current version` | [Saved state](../../src/state/saved/behaviour.rs#L284) |

## Preserve saved-state files and upgrade backups

| Keyword | Step or matcher | Binding |
|---|---|---|
| Then | `the original state file remains without a backup` | [Saved state](../../src/state/saved/behaviour.rs#L162) |
| Then | `^the version (\d+) backup contains the original bytes$` | [Saved state](../../src/state/saved/behaviour.rs#L173) |
| Then | `the state file and backup are regular files with private modes on Unix` | [Saved state](../../src/state/saved/behaviour.rs#L181) |
| Then | `the upgraded state file and its backup are unchanged` | [Saved state](../../src/state/saved/behaviour.rs#L203) |
| Given | `^the version (\d+) backup already holds a private copy of that state$` | [Saved state](../../src/state/saved/behaviour.rs#L214) |
| Then | `the existing backup keeps its modification time` | [Saved state](../../src/state/saved/behaviour.rs#L224) |
| Given | `^the version (\d+) backup already contains different data$` | [Saved state](../../src/state/saved/behaviour.rs#L230) |
| Then | `^the upgrade is refused because the version (\d+) backup is in use$` | [Saved state](../../src/state/saved/behaviour.rs#L237) |
| Then | `the original state file and conflicting backup are unchanged` | [Saved state](../../src/state/saved/behaviour.rs#L247) |
| Then | `no upgrade backup exists` | [Saved state](../../src/state/saved/behaviour.rs#L289) |

## Store and reopen local read positions and peer state

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `the directory is created and the daemon stores that empty state` | [Saved state](../../src/state/saved/behaviour.rs#L278) |
| When | `^the daemon records helper "([^"]+)" at position (\d+) in "([^"]+)" and position (\d+) in sub-channel "([^"]+)"$` | [Saved state](../../src/state/saved/behaviour.rs#L313) |
| When | `^records seen notice "([^"]+)" at position (\d+) in "([^"]+)" for helper "([^"]+)"$` | [Saved state](../../src/state/saved/behaviour.rs#L333) |
| When | `stores the saved state` | [Saved state](../../src/state/saved/behaviour.rs#L345) |
| When | `^the daemon stores that peer "([^"]+)" was added at (\d+) and last connected at (\d+)$` | [Saved state](../../src/state/saved/behaviour.rs#L350) |
| When | `^the daemon stores authentication pin "([^"]+)" for peer "([^"]+)"$` | [Saved state](../../src/state/saved/behaviour.rs#L365) |
| Then | `reopening the current state shows these values` | [Saved state](../../src/state/saved/behaviour.rs#L372) |

## Copy and verify daemon backups

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `an initialized daemon` | [Backup](../backup.rs#L68) |
| Given | `an initialized daemon with saved state, settings, and history archives` | [Backup](../backup.rs#L73) |
| Given | `the source has no keys` | [Backup](../backup.rs#L86) |
| Given | `the backup destination is an absent path` | [Backup](../backup.rs#L91) |
| Then | `the backup destination is absent` | [Backup](../backup.rs#L92) |
| Given | `the backup destination is an empty directory` | [Backup](../backup.rs#L97) |
| Given | `the backup destination is a file` | [Backup](../backup.rs#L104) |
| Given | `the backup destination is a non-empty directory` | [Backup](../backup.rs#L110) |
| When | `the operator backs up the state directory` | [Backup](../backup.rs#L118) |
| Then | `the backup reports and contains exactly these files in the reported order` | [Backup](../backup.rs#L123) |
| Then | `those files match their originals` | [Backup](../backup.rs#L160) |
| Then | `the backup reports no journal version` | [Backup](../backup.rs#L176) |
| Then | `the backup directories and files are private on Unix` | [Backup](../backup.rs#L184) |
| Then | `the backup is refused as an invalid destination` | [Backup](../backup.rs#L218) |
| Then | `the destination still holds only its original data` | [Backup](../backup.rs#L228) |
| Then | `the backup is refused because the source is not initialized` | [Backup](../backup.rs#L237) |
| Given | `the source journal holds a checkpoint and a committed message in its write-ahead log` | [Backup](../backup.rs#L243) |
| Then | `the backup reports the version of the copied journal` | [Backup](../backup.rs#L298) |
| When | `the source journal commits another message` | [Backup](../backup.rs#L308) |
| Then | `the backed-up journal holds the checkpoint and the first message` | [Backup](../backup.rs#L325) |

## Open and compact a migration authority journal

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given, When | `the operator opens the offline authority` | [Migration authority](../migration.rs#L83) |
| When | `the operator closes the offline authority` | [Migration authority](../migration.rs#L93) |
| When | `the operator reopens the offline authority` | [Migration authority](../migration.rs#L98) |
| When | `another operator tries to open the same authority` | [Migration authority](../migration.rs#L104) |
| Then | `opening is refused because the state directory is in use` | [Migration authority](../migration.rs#L109) |
| Then | `the journal tail holds only the policy pin and first vote lock` | [Migration authority](../migration.rs#L212) |
| When | `the operator checkpoints and compacts the journal` | [Migration authority](../migration.rs#L231) |
| Then | `compaction truncates the write-ahead log` | [Migration authority](../migration.rs#L254) |
| Then | `the journal has a checkpoint and an empty tail` | [Migration authority](../migration.rs#L264) |
| When | `the operator replaces the journal with a copy` | [Migration authority](../migration.rs#L271) |
| Then | `the authority refuses the vote because signing is held` | [Migration authority](../migration.rs#L282) |

## Pin policies, vote, and abandon proposals

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given, When | `the operator pins the authenticated policy` | [Migration authority](../migration.rs#L118) |
| When | `the operator offers the policy with a different expected digest` | [Migration authority](../migration.rs#L130) |
| Then | `the authority refuses to pin the policy because the digest differs` | [Migration authority](../migration.rs#L143) |
| When | `^the authority tries to endorse the (original\|competing) proposal$` | [Migration authority](../migration.rs#L151) |
| Then | `the authority refuses the vote because the policy is not pinned` | [Migration authority](../migration.rs#L166) |
| Then | `the authority refuses the vote because it already chose a proposal` | [Migration authority](../migration.rs#L175) |
| Then | `the authority signs its first vote` | [Migration authority](../migration.rs#L191) |
| Then | `the authority returns the same vote` | [Migration authority](../migration.rs#L206) |
| When | `the authority tries to abandon both proposals` | [Migration authority](../migration.rs#L292) |
| Then | `the authority refuses the abandonment because the policy is not pinned` | [Migration authority](../migration.rs#L303) |
| Then | `the authority signs the abandonment of both proposals` | [Migration authority](../migration.rs#L311) |
| Then | `the authority refuses the vote because the proposal was abandoned` | [Migration authority](../migration.rs#L331) |
| Then | `the journal tail holds the abandonment of both proposals` | [Migration authority](../migration.rs#L337) |
| Then | `the authority returns the same abandonment and signature` | [Migration authority](../migration.rs#L355) |
