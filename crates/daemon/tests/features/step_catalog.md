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
| Given | `the voter's enrolled owner is in the authority's configuration` | [Migration authority](../migration.rs#L319) |
| When | `the operator records the owner's recovery in the configuration` | [Migration authority](../migration.rs#L332) |
| When | `the operator removes the owner contact configuration` | [Migration authority](../migration.rs#L339) |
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

## Prepare and check signing journals

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^the journal holds position (\d+) in a tracked channel$` | [Signing marker](../../src/state/signing/behaviour.rs#L150) |
| Given | `the operator saves a copy of the journal` | [Signing marker](../../src/state/signing/behaviour.rs#L157) |
| Given | `the journal also tracks a second channel` | [Signing marker](../../src/state/signing/behaviour.rs#L163) |
| Given, When | `^the daemon journals another message in the (first\|second) channel$` | [Signing marker](../../src/state/signing/behaviour.rs#L176) |
| Given | `the daemon records its current signing marker` | [Signing marker](../../src/state/signing/behaviour.rs#L182) |
| Given | `^the journal on disk is (the unchanged journal\|the saved journal in the same file\|a new copy of the (?:marked\|saved) journal\|the marked inode on a changed device)$` | [Signing marker](../../src/state/signing/behaviour.rs#L189) |
| When | `^the (daemon\|offline migration authority) checks the journal(?: again)?$` | [Signing marker](../../src/state/signing/behaviour.rs#L239) |

## Observe and release signing holds

| Keyword | Step or matcher | Binding |
|---|---|---|
| Then | `^signing has (no hold\|a hold for an older journal\|a hold for a moved file)$` | [Signing marker](../../src/state/signing/behaviour.rs#L249) |
| Then | `^the signing hold records position (\d+) for the (first\|second) channel$` | [Signing marker](../../src/state/signing/behaviour.rs#L261) |
| Then | `^the check adds (a\|no) hold record to the journal$` | [Signing marker](../../src/state/signing/behaviour.rs#L277) |
| When | `^the daemon tries to send a message in the (first\|second) channel$` | [Signing marker](../../src/state/signing/behaviour.rs#L297) |
| Then | `the message is refused because signing is held` | [Signing marker](../../src/state/signing/behaviour.rs#L302) |
| Then | `^the message advances the journal to position (\d+) in the first channel$` | [Signing marker](../../src/state/signing/behaviour.rs#L307) |
| When | `^the owner releases signing for the (first channel\|whole journal)$` | [Signing marker](../../src/state/signing/behaviour.rs#L313) |
| When | `a signing hold is recorded in the journal` | [Migration authority](../migration.rs#L489) |
| Then | `the authority refuses the vote because signing is held` | [Migration authority](../migration.rs#L498) |
| Then | `the authority refuses to replace its recorded vote` | [Migration authority](../migration.rs#L508) |
| When | `the owner releases the whole signing hold through the daemon` | [Migration authority](../migration.rs#L517) |
| Then | `the daemon reports that the whole hold ended` | [Migration authority](../migration.rs#L536) |

## Record and validate signing markers

| Keyword | Step or matcher | Binding |
|---|---|---|
| Then | `^the signing marker records position (\d+) for the (first\|second) channel$` | [Signing marker](../../src/state/signing/behaviour.rs#L269) |
| Then | `the marker identifies the current journal file` | [Signing marker](../../src/state/signing/behaviour.rs#L289) |
| Given, When | `the daemon records its current positions` | [Signing marker](../../src/state/signing/behaviour.rs#L322) |
| When | `the daemon records positions without the channel` | [Signing marker](../../src/state/signing/behaviour.rs#L328) |
| Then | `the signing marker records no positions` | [Signing marker](../../src/state/signing/behaviour.rs#L334) |
| Given | `the signing marker was written by a newer build` | [Signing marker](../../src/state/signing/behaviour.rs#L339) |
| Then | `the daemon refuses the newer signing marker` | [Signing marker](../../src/state/signing/behaviour.rs#L347) |
| Then | `the signing marker file stays unchanged` | [Signing marker](../../src/state/signing/behaviour.rs#L357) |

## Observe program file changes

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^the daemon starts with its executable (present\|missing)$` | [Program replacement](../../src/program/behaviour.rs#L40) |
| When | `the daemon checks these files in order` | [Program replacement](../../src/program/behaviour.rs#L65) |
| Then | `the program checks report these outcomes in order` | [Program replacement](../../src/program/behaviour.rs#L87) |
| Given | `the executable path is a symbolic link to the running file` | [Program replacement](../../src/program/behaviour/process.rs#L322) |
| When | `only the executable target's modification time changes` | [Program replacement](../../src/program/behaviour/process.rs#L330) |
| Then | `the linked executable goes from unchanged to a new candidate` | [Program replacement](../../src/program/behaviour/process.rs#L356) |

## Validate replacement versions and journal compatibility

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^the running version is "([^"]+)"$` | [Program replacement](../../src/program/behaviour.rs#L110) |
| When | `^the replacement prints "([^"]*)" for --version$` | [Program replacement](../../src/program/behaviour.rs#L115) |
| Then | `^the version check (accepts\|refuses) "([^"]+)"$` | [Program replacement](../../src/program/behaviour.rs#L120) |
| When | `the replacement prints this result for daemon check` | [Program replacement](../../src/program/behaviour.rs#L130) |
| Then | `the journal check accepts the journal` | [Program replacement](../../src/program/behaviour.rs#L136) |
| Then | `^the journal check refuses "([^"]+)"$` | [Program replacement](../../src/program/behaviour.rs#L141) |
| Given | `a replacement whose compatibility check prints success and exits with status 5` | [Program replacement](../../src/program/behaviour/process.rs#L109) |
| When | `the daemon validates the replacement` | [Program replacement](../../src/program/behaviour/process.rs#L122) |
| Then | `the replacement is refused because the compatibility check exited unsuccessfully` | [Program replacement](../../src/program/behaviour/process.rs#L128) |
| Given | `a replacement that opens a journal rehearsal and waits during its compatibility check` | [Program replacement](../../src/program/behaviour/process.rs#L137) |
| Given | `a replacement that waits during its version check` | [Program replacement](../../src/program/behaviour/process.rs#L154) |
| When | `^the daemon validates the replacement with a short (compatibility\|version) limit$` | [Program replacement](../../src/program/behaviour/process.rs#L167) |
| Then | `^validation reports that the (compatibility\|version) check timed out$` | [Program replacement](../../src/program/behaviour/process.rs#L183) |
| Then | `the compatibility check never started` | [Program replacement](../../src/program/behaviour/process.rs#L200) |
| Then | `the rehearsal copy has been removed` | [Program replacement](../../src/program/behaviour/process.rs#L207) |
| Then | `the compatibility process has exited` | [Program replacement](../../src/program/behaviour/process.rs#L217) |

## Publish and clear restart notices for replacement executables

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `the daemon follows its original executable` | [Program replacement](../../src/program/behaviour/process.rs#L235) |
| When | `^a replacement puts another executable in its place during its (version\|compatibility) check$` | [Program replacement](../../src/program/behaviour/process.rs#L250) |
| Then | `no restart notice has been published` | [Program replacement](../../src/program/behaviour/process.rs#L277) |
| When | `the new executable completes its version check` | [Program replacement](../../src/program/behaviour/process.rs#L288) |
| Then | `^the daemon reports a restart for version "([^"]+)"$` | [Program replacement](../../src/program/behaviour/process.rs#L293) |
| When | `the operator restores the original executable` | [Program replacement](../../src/program/behaviour/process.rs#L305) |
| Then | `the restart notice clears` | [Program replacement](../../src/program/behaviour/process.rs#L311) |

## Persist and remove helper keys

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^the key store holds the keys for (.+)$` | [Helper keys](../../src/state/subs/behaviour.rs#L62) |
| When | `a directory blocks replacement of the helper key file` | [Helper keys](../../src/state/subs/behaviour.rs#L99) |
| When | `^the daemon removes ([[:alnum:]]+)'s keys$` | [Helper keys](../../src/state/subs/behaviour.rs#L107) |
| Then | `the removal reports a file replacement failure` | [Helper keys](../../src/state/subs/behaviour.rs#L113) |
| Then | `^(the live key store\|a reopened key store) holds only the keys for (.+)$` | [Helper keys](../../src/state/subs/behaviour.rs#L122) |
| When | `the original helper key file is restored` | [Helper keys](../../src/state/subs/behaviour.rs#L153) |
| When | `the live key store retries its pending removals` | [Helper keys](../../src/state/subs/behaviour.rs#L164) |
| Then | `the retry succeeds` | [Helper keys](../../src/state/subs/behaviour.rs#L169) |

## Publish and read profile status

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^a status with text "([^"]*)", emoji "([^"]*)", and expiry (none\|\d+)$` | [Profile status clock](../../src/server/profile/behaviour.rs#L14) |
| When | `^the reader checks it at Unix millisecond (\d+)$` | [Profile status clock](../../src/server/profile/behaviour.rs#L23) |
| Then | `^the status is (current\|not current)$` | [Profile status clock](../../src/server/profile/behaviour.rs#L28) |
| Given | `the daemon belongs to two channels` | [Profile status socket](../local_requests/profile.rs#L95) |
| When | `^the participant sets the profile status to "([^"]+)" (without an expiry\|with an expiry)$` | [Profile status socket](../local_requests/profile.rs#L107) |
| When | `the participant clears the profile status` | [Profile status socket](../local_requests/profile.rs#L125) |
| When | `the daemon's clock reaches or passes the status expiry` | [Profile status socket](../local_requests/profile.rs#L135) |
| When | `the daemon restarts` | [Profile status socket](../local_requests/profile.rs#L151) |
| Then | `the profile and both channels show that status` | [Profile status socket](../local_requests/profile.rs#L157) |
| Then | `the profile and both channels show no status` | [Profile status socket](../local_requests/profile.rs#L162) |

## Bind a helper and check its scope on the local socket

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^the primary identity belongs to the groups (\w+) and (\w+)$` | [Helper authority socket](../local_requests/authority.rs#L74) |
| Given | `^the daemon admits a helper to (\w+)$` | [Helper authority socket](../local_requests/authority.rs#L88) |
| Given | `the launcher binds the local connection to that helper` | [Helper authority socket](../local_requests/authority.rs#L103) |
| When | `the bound client lists its channels` | [Helper authority socket](../local_requests/authority.rs#L115) |
| Then | `^the list contains only (\w+)$` | [Helper authority socket](../local_requests/authority.rs#L120) |
| Given | `^the primary identity creates another group named (\w+)$` | [Helper authority socket](../local_requests/authority.rs#L130) |
| When | `^the (bound client\|primary identity) asks for (\w+)'s members by (name\|token)$` | [Helper authority socket](../local_requests/authority.rs#L137) |
| Then | `the members include the helper` | [Helper authority socket](../local_requests/authority.rs#L158) |
| Given | `^the primary identity writes a message in (\w+)$` | [Helper authority socket](../local_requests/authority.rs#L165) |
| When | `^the bound client forwards that message from (\w+) to (\w+)$` | [Helper authority socket](../local_requests/authority.rs#L177) |
| Then | `^the daemon writes a forward in (\w+)$` | [Helper authority socket](../local_requests/authority.rs#L190) |
| Then | `neither group contains a forward` | [Helper authority socket](../local_requests/authority.rs#L208) |
| When | `^the bound client asks for (the daemon's peers\|the daemon's profile\|the daemon-wide changes)$` | [Helper authority socket](../local_requests/authority.rs#L225) |
| Then | `^the daemon refuses with "([^"]+)"$` | [Helper authority socket](../local_requests/authority.rs#L238) |
| When | `the bound client selects the primary identity in a status request` | [Helper authority socket](../local_requests/authority.rs#L243) |
| When | `the bound client asks for its status` | [Helper authority socket](../local_requests/authority.rs#L248) |
| Then | `the status names the helper` | [Helper authority socket](../local_requests/authority.rs#L253) |

## Read from and wait for channel streams

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `the daemon is running` | [Local socket waits](../local_requests/wait.rs#L170) |
| Given | `^the group (\w+) exists$` | [Local socket waits](../local_requests/wait.rs#L175) |
| Given | `^(\w+) has a sub-channel named (\w+)$` | [Local socket waits](../local_requests/wait.rs#L191) |
| Given | `^the reader has read an existing message in (\w+)$` | [Local socket waits](../local_requests/wait.rs#L215) |
| When | `^the reader waits for the next message in (\w+)$` | [Local socket waits](../local_requests/wait.rs#L228) |
| Then | `the request is still waiting` | [Local socket waits](../local_requests/wait.rs#L246) |
| When | `^the primary identity writes "([^"]+)" in (\w+)$` | [Local socket waits](../local_requests/wait.rs#L251) |
| Then | `^the read returns the new message from (\w+)$` | [Local socket waits](../local_requests/wait.rs#L264) |

## Wait for addressed inbox changes

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^(\w+) is a helper in (\w+)$` | [Local socket waits](../local_requests/wait.rs#L279) |
| When | `^(\w+) waits for changes to their inbox$` | [Local socket waits](../local_requests/wait.rs#L299) |
| When | `^the primary identity addresses a message to (\w+) in (\w+)$` | [Local socket waits](../local_requests/wait.rs#L304) |
| Then | `^(\w+)'s inbox shows the new message$` | [Local socket waits](../local_requests/wait.rs#L310) |
| Then | `^(\w+)'s inbox wait reports a new revision$` | [Local socket waits](../local_requests/wait.rs#L333) |
| When | `a local client briefly waits on its current inbox revision` | [Local socket waits](../local_requests/wait.rs#L342) |
| Then | `the timeout reports the original inbox revision unchanged` | [Local socket waits](../local_requests/wait.rs#L348) |
| When | `^the primary identity revokes (\w+)'s admission to (\w+)$` | [Local socket waits](../local_requests/wait.rs#L360) |
| Then | `the bound connection closes without a reply` | [Local socket waits](../local_requests/wait.rs#L373) |

## Admit and release waiting connections

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `waiting clients fill the ordinary connection budget` | [Local socket waits](../local_requests/wait.rs#L378) |
| Then | `a reserved connection reports status and refuses an ordinary request` | [Local socket waits](../local_requests/wait.rs#L400) |
| When | `one waiting client disconnects` | [Local socket waits](../local_requests/wait.rs#L411) |
| Then | `a new ordinary request is admitted while the other clients are still waiting` | [Local socket waits](../local_requests/wait.rs#L416) |

## Open and compact a migration authority journal

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given, When | `the operator opens the offline authority` | [Migration authority](../migration.rs#L134) |
| When | `the operator closes the offline authority` | [Migration authority](../migration.rs#L144) |
| When | `the operator reopens the offline authority` | [Migration authority](../migration.rs#L149) |
| When | `another operator tries to open the same authority` | [Migration authority](../migration.rs#L155) |
| Then | `opening is refused because the state directory is in use` | [Migration authority](../migration.rs#L160) |
| Then | `the journal tail holds only the policy pin and first vote lock` | [Migration authority](../migration.rs#L419) |
| Then | `the journal tail holds just the original vote lock` | [Migration authority](../migration.rs#L433) |
| When | `the operator checkpoints and compacts the journal` | [Migration authority](../migration.rs#L444) |
| Then | `compaction truncates the write-ahead log` | [Migration authority](../migration.rs#L461) |
| Then | `the journal has a checkpoint and an empty tail` | [Migration authority](../migration.rs#L471) |
| When | `the operator replaces the journal with a copy at the same path` | [Migration authority](../migration.rs#L478) |

## Pin authenticated policies and keep bootstrap approvals

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given, When | `the operator pins the authenticated original policy` | [Migration authority](../migration.rs#L169) |
| When | `the operator tries to pin the authenticated original policy` | [Migration authority](../migration.rs#L176) |
| Given | `the operator pins an authenticated policy for a second source` | [Migration authority](../migration.rs#L188) |
| When | `the operator offers the policy with a different expected digest` | [Migration authority](../migration.rs#L200) |
| Then | `the authority refuses to pin the policy because the digest differs` | [Migration authority](../migration.rs#L213) |
| When | `the operator tries to pin a different authenticated policy for the same source` | [Migration authority](../migration.rs#L221) |
| Then | `the authority refuses to replace the pinned policy` | [Migration authority](../migration.rs#L236) |
| Then | `the authority holds the original policy` | [Migration authority](../migration.rs#L244) |
| Given | `the source replica has committed a bootstrap approval lock for the original policy` | [Migration authority](../migration.rs#L260) |
| When | `the replica reopens its journal` | [Migration authority](../migration.rs#L267) |
| Then | `the original bootstrap policy can still be approved` | [Migration authority](../migration.rs#L273) |
| Then | `the replica refuses the replacement because it locks the original bootstrap policy` | [Migration authority](../migration.rs#L295) |
| Then | `the authority refuses a policy that conflicts with the bootstrap lock` | [Migration authority](../migration.rs#L311) |

## Vote and abandon proposals

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `^the authority tries to endorse the (original\|competing\|second source's) proposal$` | [Migration authority](../migration.rs#L345) |
| Then | `the authority refuses the vote because the policy is not pinned` | [Migration authority](../migration.rs#L363) |
| Then | `the authority refuses the retired voting key` | [Migration authority](../migration.rs#L372) |
| Then | `the authority refuses the vote because it already chose a proposal` | [Migration authority](../migration.rs#L382) |
| Then | `the authority signs its first vote` | [Migration authority](../migration.rs#L398) |
| Then | `the authority returns the same vote` | [Migration authority](../migration.rs#L413) |
| When | `the authority tries to abandon both proposals` | [Migration authority](../migration.rs#L541) |
| Then | `the authority refuses the abandonment because the policy is not pinned` | [Migration authority](../migration.rs#L552) |
| Then | `the authority signs the abandonment of both proposals` | [Migration authority](../migration.rs#L560) |
| Then | `the authority refuses the vote because the proposal was abandoned` | [Migration authority](../migration.rs#L599) |
| Then | `the journal tail holds the abandonment of both proposals` | [Migration authority](../migration.rs#L605) |
| Then | `the authority returns the same abandonment and signature` | [Migration authority](../migration.rs#L623) |
