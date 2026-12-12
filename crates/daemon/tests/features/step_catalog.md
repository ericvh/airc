# Daemon step catalog

Steps are grouped by the operation or observation they express. The
keywords show where a step can be used. Matchers are listed as registered,
with a link to the Rust binding for each runner.

The [writer helper wait](local-requests/wait.feature) uses the helper role
and ordinary message from the [forwarding examples](local-requests/helper-authority.feature).
Both runners use the same [admission and send operations](../local_requests.rs).
A wait also reads back the ordinary message before it checks the pending request.

## Start and stop daemons and contact endpoints

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given, When | `the agent starts` | [Delegation adoption](../owner_contacts/adoption.rs#L155) |
| When | `the agent stops` | [Delegation adoption](../owner_contacts/adoption.rs#L161) |
| Given, When | `^the (provider\|watcher) starts( with ordinary peer discovery enabled)?$` | [Owner contact sockets](../owner_contacts/behaviour.rs#L145) |
| Given, When | `^the (provider\|watcher) stops$` | [Owner contact sockets](../owner_contacts/behaviour.rs#L151) |
| When | `the operator attempts to start the watcher` | [Owner contact sockets](../owner_contacts/behaviour.rs#L223) |
| Given | `a watcher with an owner-only route to a contact` | [Owner contact sockets](../owner_contacts/behaviour.rs#L343) |
| When | `the contact and the unrelated peer stop` | [Owner contact sockets](../owner_contacts/behaviour.rs#L491) |

## Read and validate owner contact settings

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^a version (\d+) owner contact file$` | [Owner contact reader](../../src/owner_contacts/behaviour.rs#L83) |
| Given | `owner-contacts.yaml contains` | [Owner contact reader](../../src/owner_contacts/behaviour.rs#L92) |
| Given | `^its (watch\|share) list contains (a bare address\|an address mapping with(?:out)? a pin\|this route)$` | [Owner contact reader](../../src/owner_contacts/behaviour.rs#L102) |
| When | `^the daemon (reads\|checks) the owner contact file$` | [Owner contact reader](../../src/owner_contacts/behaviour.rs#L121) |
| Then | `^it reads (\d+) (watch\|share) routes? for the configured owner with (no pin\|only the mapped endpoint's pin)$` | [Owner contact reader](../../src/owner_contacts/behaviour.rs#L130) |
| Then | `^it reports a settings error (containing\|equal to) "([^"]+)"$` | [Owner contact reader](../../src/owner_contacts/behaviour.rs#L159) |
| Then | `the daemon reports the newer file version and the highest supported version` | [Owner contact reader](../../src/owner_contacts/behaviour.rs#L176) |
| Then | `the original file stays byte for byte unchanged` | [Owner contact reader](../../src/owner_contacts/behaviour.rs#L181) |
| Given, When | `^the (provider\|watcher) configures owner contacts with (the full history\|the enrollment\|the journal pin) and (these routes\|no routes)$` | [Owner contact sockets](../owner_contacts/behaviour.rs#L157) |
| When | `the operator checks the watcher's owner contact file` | [Owner contact sockets](../owner_contacts/behaviour.rs#L200) |
| Then | `^the offline check (accepts the owner contact file\|reports an invalid address in the first owner entry)$` | [Owner contact sockets](../owner_contacts/behaviour.rs#L205) |

## Pin and exchange verified owner history

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `the voter's enrolled owner is in the authority's configuration` | [Migration authority](../migration.rs#L269) |
| When | `the operator records the owner's recovery in the configuration` | [Migration authority](../migration.rs#L282) |
| When | `the operator removes the owner contact configuration` | [Migration authority](../migration.rs#L289) |
| Given | `the provider has the owner's signed enrollment and recovery` | [Owner contact sockets](../owner_contacts/behaviour.rs#L140) |
| Then | `the watcher refuses to serve because it holds no local owner signing key` | [Owner contact sockets](../owner_contacts/behaviour.rs#L238) |
| Then | `its journal has no pin for that owner` | [Owner contact sockets](../owner_contacts/behaviour.rs#L249) |
| Then | `both daemons have no joined channels` | [Owner contact sockets](../owner_contacts/behaviour.rs#L260) |
| Then | `the watcher's journal receives the full owner history` | [Owner contact sockets](../owner_contacts/behaviour.rs#L266) |
| Then | `^the watcher's journal holds (the full owner history(?: in one record)?\|the enrollment followed by the full owner history)$` | [Owner contact sockets](../owner_contacts/behaviour.rs#L325) |

## Check peer routes, discovery, and sync

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `the watcher saves the provider as an ordinary peer without route hints` | [Owner contact sockets](../owner_contacts/behaviour.rs#L278) |
| Then | `the saved peer entry has the provider's endpoint and no route hints` | [Owner contact sockets](../owner_contacts/behaviour.rs#L285) |
| Then | `the watcher's only listed peer has the provider's configured address` | [Owner contact sockets](../owner_contacts/behaviour.rs#L298) |
| Then | `the watcher reconnects to the provider with hybrid key exchange` | [Owner contact sockets](../owner_contacts/behaviour.rs#L307) |
| When | `an unrelated peer requests the watcher's discovery addresses` | [Owner contact sockets](../owner_contacts/behaviour.rs#L371) |
| When | `the contact sends a channel sync request to the watcher` | [Owner contact sockets](../owner_contacts/behaviour.rs#L383) |
| Then | `the next two datagrams to the contact are owner history requests` | [Owner contact sockets](../owner_contacts/behaviour.rs#L399) |
| Then | `the contact receives a channel sync reply from the watcher` | [Owner contact sockets](../owner_contacts/behaviour.rs#L427) |
| Then | `^the watcher has observed (no )?channel sync from the contact$` | [Owner contact sockets](../owner_contacts/behaviour.rs#L448) |
| When | `^the watcher adds the (provider\|contact) as an ordinary peer$` | [Owner contact sockets](../owner_contacts/behaviour.rs#L457) |
| Then | `^the watcher returns (no discovery addresses\|only the ordinary peer's endpoint)$` | [Owner contact sockets](../owner_contacts/behaviour.rs#L469) |

## Issue and adopt delegations

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^the (former\|active) owner issues a delegation to the agent$` | [Delegation adoption](../owner_contacts/adoption.rs#L112) |
| Given | `^the (agent\|former owner) has the signed recovery in (its configuration\|its journal tail\|its checkpoint)$` | [Delegation adoption](../owner_contacts/adoption.rs#L118) |
| When | `^the agent asks to adopt the (former\|active) owner's delegation (over the local socket\|while stopped)$` | [Delegation adoption](../owner_contacts/adoption.rs#L166) |
| Then | `the agent serves the active owner's delegation` | [Delegation adoption](../owner_contacts/adoption.rs#L186) |
| Then | `^(adoption\|issuance) is refused because the signer is retired$` | [Delegation adoption](../owner_contacts/adoption.rs#L202) |
| Then | `the agent's active delegation file and contact stay unchanged` | [Delegation adoption](../owner_contacts/adoption.rs#L220) |
| Then | `the agent leaves no delegation file` | [Delegation adoption](../owner_contacts/adoption.rs#L230) |
| Then | `the agent's journal data stays unchanged` | [Delegation adoption](../owner_contacts/adoption.rs#L235) |
| When | `the former owner tries to issue a new delegation to the agent` | [Delegation adoption](../owner_contacts/adoption.rs#L251) |

## Load, validate, and upgrade saved state

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `the unversioned saved state from an earlier daemon` | [Saved state](../../src/state/saved/behaviour.rs#L117) |
| Given | `state.json contains` | [Saved state](../../src/state/saved/behaviour.rs#L122) |
| Given | `^state.json has (version \d+\|a newer version) and an unfamiliar cursor map$` | [Saved state](../../src/state/saved/behaviour.rs#L132) |
| Given, Then | `the daemon has no state directory` | [Saved state](../../src/state/saved/behaviour.rs#L148) |
| When | `the daemon reads the saved state` | [Saved state](../../src/state/saved/behaviour.rs#L154) |
| When | `^the daemon upgrades the saved state(?: again)?$` | [Saved state](../../src/state/saved/behaviour.rs#L159) |
| Then | `^it returns (empty saved state\|the original values with empty defaults)$` | [Saved state](../../src/state/saved/behaviour.rs#L164) |
| Then | `the daemon reports a malformed state file` | [Saved state](../../src/state/saved/behaviour.rs#L244) |
| Then | `the daemon reports the newer file version and the highest supported version` | [Saved state](../../src/state/saved/behaviour.rs#L253) |

## Preserve saved-state files and upgrade backups

| Keyword | Step or matcher | Binding |
|---|---|---|
| Then | `the original file stays byte for byte unchanged` | [Saved state](../../src/state/saved/behaviour.rs#L173) |
| Then | `^the version (\d+) backup contains the original bytes$` | [Saved state](../../src/state/saved/behaviour.rs#L178) |
| Then | `the state file and backup are regular files with private modes on Unix` | [Saved state](../../src/state/saved/behaviour.rs#L186) |
| Then | `the state file and backup keep their bytes` | [Saved state](../../src/state/saved/behaviour.rs#L193) |
| Given | `^the version (\d+) backup already holds (a private copy of that state\|different data)$` | [Saved state](../../src/state/saved/behaviour.rs#L207) |
| Then | `the existing backup keeps its modification time` | [Saved state](../../src/state/saved/behaviour.rs#L228) |
| Then | `^the upgrade is refused because the version (\d+) backup is in use$` | [Saved state](../../src/state/saved/behaviour.rs#L234) |
| Then | `no upgrade backup exists` | [Saved state](../../src/state/saved/behaviour.rs#L259) |

## Store and reopen local read positions and peer state

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `^the daemon records these positions for helper "([^"]+)" in "([^"]+)"$` | [Saved state](../../src/state/saved/behaviour.rs#L279) |
| When | `^the daemon records these details for peer "([^"]+)"$` | [Saved state](../../src/state/saved/behaviour.rs#L304) |
| When | `the daemon stores the saved state` | [Saved state](../../src/state/saved/behaviour.rs#L326) |
| Then | `^the current state file contains (the original values\|empty saved state\|these values)$` | [Saved state](../../src/state/saved/behaviour.rs#L332) |

## Copy and verify daemon backups

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^the source has (no keys\|keys\|keys, saved state, settings, and history archives)$` | [Backup](../backup.rs#L67) |
| Given | `^the backup destination is (an absent path\|an empty directory\|a file\|a non-empty directory)$` | [Backup](../backup.rs#L89) |
| When | `the operator backs up the state directory` | [Backup](../backup.rs#L113) |
| Then | `the backup lists these files in order and contains only these files with private Unix permissions` | [Backup](../backup.rs#L118) |
| Then | `^the backup is refused because (the destination is invalid\|the source is not initialized)$` | [Backup](../backup.rs#L172) |
| Then | `the backup destination stays unchanged` | [Backup](../backup.rs#L188) |
| Given | `the source journal holds a checkpoint and a committed message in its write-ahead log` | [Backup](../backup.rs#L200) |
| Then | `^the backup reports (no journal version\|the version of the copied journal)$` | [Backup](../backup.rs#L263) |
| When | `the source journal commits another message` | [Backup](../backup.rs#L280) |
| Then | `the backed-up journal holds the checkpoint and the first message` | [Backup](../backup.rs#L285) |

## Prepare and submit lifecycle decisions

| Keyword | Matcher | Binding |
|---|---|---|
| Given | `^the primary identity creates the lifecycle group (\w+)$` | [Lifecycle requests](../local_requests/lifecycle.rs#L61) |
| When | `^the primary identity prepares (an archive\|a deletion)$` | [Lifecycle requests](../local_requests/lifecycle.rs#L68) |
| Then | `the draft identifies the exact group and held boundary` | [Lifecycle requests](../local_requests/lifecycle.rs#L139) |
| When | `the primary identity uploads and repeats the first proof part` | [Lifecycle requests](../local_requests/lifecycle.rs#L152) |
| When | `the primary identity completes the proof upload` | [Lifecycle requests](../local_requests/lifecycle.rs#L164) |
| Then | `^the local lifecycle reports (open\|archived\|deleted)$` | [Lifecycle requests](../local_requests/lifecycle.rs#L182) |
| When | `the lifecycle daemon restarts` | [Lifecycle requests](../local_requests/lifecycle.rs#L190) |
| Then | `the journal and managed state finish local purge` | [Lifecycle requests](../local_requests/lifecycle.rs#L198) |
| Then | `^group writes fail with (\w+)$` | [Lifecycle requests](../local_requests/lifecycle.rs#L215) |
| When | `a helper attempts to submit the proof` | [Lifecycle requests](../local_requests/lifecycle.rs#L228) |
| When | `^the primary identity submits the proof (with a different digest\|to a different group)$` | [Lifecycle requests](../local_requests/lifecycle.rs#L242) |
| Then | `^the lifecycle request fails with (\w+)$` | [Lifecycle requests](../local_requests/lifecycle.rs#L266) |
| When | `the primary identity prepares a competing archive after another message` | [Lifecycle requests](../local_requests/lifecycle.rs#L271) |
| When | `the primary identity switches to the competing proof` | [Lifecycle requests](../local_requests/lifecycle.rs#L287) |
| Then | `^the upload reports the proof as (selected\|superseded)$` | [Lifecycle requests](../local_requests/lifecycle.rs#L293) |
| Given | `a helper has reader access to the group` | [Lifecycle requests](../local_requests/lifecycle.rs#L395) |
| When | `the primary identity opens a sub-channel` | [Lifecycle requests](../local_requests/lifecycle.rs#L400) |
| When | `clients wait for new messages in the group and sub-channel` | [Lifecycle requests](../local_requests/lifecycle.rs#L413) |
| Then | `^the message waits end with (\w+)$` | [Lifecycle requests](../local_requests/lifecycle.rs#L440) |
| Given | `the primary identity holds a group with a history gap` | [Lifecycle requests](../local_requests/lifecycle.rs#L304) |
| When | `^the primary identity previews the group (and accepts\|without accepting) partial history$` | [Lifecycle requests](../local_requests/lifecycle.rs#L353) |
| Then | `^the preview reports a gap and (includes\|withholds) the statement$` | [Lifecycle requests](../local_requests/lifecycle.rs#L369) |

## Prepare and check signing journals

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^the journal holds position (\d+) in the (first\|second) channel$` | [Signing marker](../../src/state/signing/behaviour.rs#L149) |
| Given | `the operator saves a copy of the journal` | [Signing marker](../../src/state/signing/behaviour.rs#L167) |
| Given | `^the daemon sends a message in the (first\|second) channel$` | [Signing marker](../../src/state/signing/behaviour.rs#L173) |
| Given | `the daemon records its current signing marker` | [Signing marker](../../src/state/signing/behaviour.rs#L178) |
| Given | `^the journal on disk is (the unchanged journal\|the saved journal in the same file\|a new copy of the (?:marked\|saved) journal\|the marked inode on a changed device)$` | [Signing marker](../../src/state/signing/behaviour.rs#L185) |
| When | `^the (daemon\|offline migration authority) checks the journal(?: again)?$` | [Signing marker](../../src/state/signing/behaviour.rs#L235) |

## Observe and release signing holds

| Keyword | Step or matcher | Binding |
|---|---|---|
| Then | `^signing has (no hold\|a hold for an older journal\|a hold for a moved file)$` | [Signing marker](../../src/state/signing/behaviour.rs#L245) |
| Then | `^the signing (hold\|marker) records position (\d+) for the (first\|second) channel$` | [Signing marker](../../src/state/signing/behaviour.rs#L257) |
| Then | `^the check adds (a\|no) hold record to the journal$` | [Signing marker](../../src/state/signing/behaviour.rs#L271) |
| When | `^the daemon sends a message in the (first\|second) channel$` | [Signing marker](../../src/state/signing/behaviour.rs#L291) |
| Then | `the message is refused because signing is held` | [Signing marker](../../src/state/signing/behaviour.rs#L296) |
| Then | `^the message advances the journal to position (\d+) in the first channel$` | [Signing marker](../../src/state/signing/behaviour.rs#L301) |
| When | `^the owner releases signing for the (first channel\|whole journal)$` | [Signing marker](../../src/state/signing/behaviour.rs#L307) |
| When | `a signing hold is recorded in the journal` | [Migration authority](../migration.rs#L436) |
| When | `the owner releases the whole signing hold through the daemon` | [Migration authority](../migration.rs#L445) |
| Then | `the daemon reports that the whole hold ended` | [Migration authority](../migration.rs#L461) |

## Record and validate signing markers

| Keyword | Step or matcher | Binding |
|---|---|---|
| Then | `the marker identifies the current journal file` | [Signing marker](../../src/state/signing/behaviour.rs#L283) |
| Given, When | `^the daemon records positions for (its tracked channels\|no tracked channels)$` | [Signing marker](../../src/state/signing/behaviour.rs#L316) |
| Then | `the signing marker records no positions` | [Signing marker](../../src/state/signing/behaviour.rs#L329) |
| Given | `the signing marker was written by a newer build` | [Signing marker](../../src/state/signing/behaviour.rs#L334) |
| Then | `the daemon reports the newer file version and the highest supported version` | [Signing marker](../../src/state/signing/behaviour.rs#L342) |
| Then | `the original file stays byte for byte unchanged` | [Signing marker](../../src/state/signing/behaviour.rs#L348) |

## Observe program file changes

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^the daemon starts with its executable (present\|missing)$` | [Program replacement](../../src/program/behaviour.rs#L45) |
| When | `the daemon checks these files in order` | [Program replacement](../../src/program/behaviour.rs#L70) |
| Then | `the program checks report these outcomes in order` | [Program replacement](../../src/program/behaviour.rs#L90) |
| Given | `the executable path is a symbolic link to the running file` | [Program replacement](../../src/program/behaviour/process.rs#L306) |
| When | `only the executable target's modification time changes` | [Program replacement](../../src/program/behaviour/process.rs#L314) |

## Validate replacement versions and journal compatibility

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^the running version is "([^"]+)"$` | [Program replacement](../../src/program/behaviour.rs#L113) |
| When | `^the replacement prints this output for (--version\|daemon check)$` | [Program replacement](../../src/program/behaviour.rs#L118) |
| Then | `^the check (accepts\|refuses) (the journal\|"[^"]+")$` | [Program replacement](../../src/program/behaviour.rs#L128) |
| Given | `a replacement whose compatibility check prints success and exits with status 5` | [Program replacement](../../src/program/behaviour/process.rs#L103) |
| Given | `^a replacement that waits during its (version check\|compatibility check after opening a journal rehearsal)$` | [Program replacement](../../src/program/behaviour/process.rs#L115) |
| When | `^the daemon validates the replacement(?: with a short (compatibility\|version) limit)?$` | [Program replacement](../../src/program/behaviour/process.rs#L139) |
| Then | `^validation reports that the (compatibility\|version) check (timed out\|exited with status 5)$` | [Program replacement](../../src/program/behaviour/process.rs#L164) |
| Then | `the compatibility check never started` | [Program replacement](../../src/program/behaviour/process.rs#L185) |
| Then | `the rehearsal copy has been removed` | [Program replacement](../../src/program/behaviour/process.rs#L192) |
| Then | `the compatibility process has exited` | [Program replacement](../../src/program/behaviour/process.rs#L202) |

## Publish and clear restart notices for replacement executables

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `the daemon follows its original executable` | [Program replacement](../../src/program/behaviour/process.rs#L220) |
| When | `^a replacement puts another executable in its place during its (version\|compatibility) check$` | [Program replacement](../../src/program/behaviour/process.rs#L234) |
| Then | `no restart notice has been published` | [Program replacement](../../src/program/behaviour/process.rs#L261) |
| When | `the new executable completes its version check` | [Program replacement](../../src/program/behaviour/process.rs#L272) |
| Then | `^the daemon reports a restart for version "([^"]+)"$` | [Program replacement](../../src/program/behaviour/process.rs#L277) |
| When | `the operator restores the original executable` | [Program replacement](../../src/program/behaviour/process.rs#L289) |
| Then | `the restart notice clears` | [Program replacement](../../src/program/behaviour/process.rs#L295) |

## Persist and remove helper keys

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^the key store holds the keys for (.+)$` | [Helper keys](../../src/state/subs/behaviour.rs#L62) |
| When | `a directory blocks replacement of the helper key file` | [Helper keys](../../src/state/subs/behaviour.rs#L95) |
| When | `^the daemon removes ([[:alnum:]]+)'s keys$` | [Helper keys](../../src/state/subs/behaviour.rs#L103) |
| Then | `^the key store reports (success\|a file replacement failure)$` | [Helper keys](../../src/state/subs/behaviour.rs#L109) |
| Then | `^(the live key store\|a reopened key store) holds only the keys for (.+)$` | [Helper keys](../../src/state/subs/behaviour.rs#L122) |
| When | `the original helper key file is restored` | [Helper keys](../../src/state/subs/behaviour.rs#L153) |
| When | `the live key store retries its pending removals` | [Helper keys](../../src/state/subs/behaviour.rs#L164) |

## Publish and read profile status

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^a status with text "([^"]*)", emoji "([^"]*)", and expiry (none\|\d+)$` | [Profile status clock](../../src/server/profile/behaviour.rs#L14) |
| When | `^the reader checks it at Unix millisecond (\d+)$` | [Profile status clock](../../src/server/profile/behaviour.rs#L23) |
| Then | `^the status is (current\|not current)$` | [Profile status clock](../../src/server/profile/behaviour.rs#L28) |
| Given | `^the primary identity belongs to the groups (\w+) and (\w+)$` | [Profile status socket](../local_requests/profile.rs#L61) |
| When | `^the participant sets the profile status to "([^"]*)" (without an expiry\|with an expiry)$` | [Profile status socket](../local_requests/profile.rs#L72) |
| When | `the daemon's clock reaches or passes the status expiry` | [Profile status socket](../local_requests/profile.rs#L93) |
| When | `the daemon restarts` | [Profile status socket](../local_requests/profile.rs#L109) |
| Then | `^the profile and both channels show (that\|no) status$` | [Profile status socket](../local_requests/profile.rs#L117) |

## Bind a helper and check its scope on the local socket

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^the primary identity belongs to the groups (\w+) and (\w+)$` | [Helper authority socket](../local_requests/authority.rs#L37) |
| Given | `^(\w+) is a (reader\|writer) helper in (\w+)$` | [Helper authority socket](../local_requests/authority.rs#L45) |
| Given | `^the launcher binds the local connection to (\w+)$` | [Helper authority socket](../local_requests/authority.rs#L54) |
| When | `the bound client lists its channels` | [Helper authority socket](../local_requests/authority.rs#L62) |
| Then | `^the list contains only (\w+)$` | [Helper authority socket](../local_requests/authority.rs#L67) |
| Given | `^the primary identity creates another group named (\w+)$` | [Helper authority socket](../local_requests/authority.rs#L77) |
| When | `^the (bound client\|primary identity) asks for (\w+)'s members by (name\|token)$` | [Helper authority socket](../local_requests/authority.rs#L84) |
| Then | `the members include the helper` | [Helper authority socket](../local_requests/authority.rs#L105) |
| Given | `^the primary identity writes "([^"]+)" in (\w+)$` | [Helper authority socket](../local_requests/authority.rs#L112) |
| When | `^the bound client forwards that message from (\w+) to (\w+)$` | [Helper authority socket](../local_requests/authority.rs#L117) |
| Then | `^(\w+) contains (the helper's forward\|no forward)$` | [Helper authority socket](../local_requests/authority.rs#L130) |
| When | `^the bound client asks for (the daemon's peers\|the daemon's profile\|the daemon-wide changes)$` | [Helper authority socket](../local_requests/authority.rs#L157) |
| Then | `^the daemon refuses with "([^"]+)"$` | [Helper authority socket](../local_requests/authority.rs#L170) |
| When | `^the bound client asks for its status( as the primary identity)?$` | [Helper authority socket](../local_requests/authority.rs#L175) |
| Then | `the status names the helper` | [Helper authority socket](../local_requests/authority.rs#L184) |

## Read from and wait for channel streams

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `the daemon is running` | [Local socket waits](../local_requests/wait.rs#L103) |
| Given | `^the group (\w+) exists$` | [Local socket waits](../local_requests/wait.rs#L108) |
| Given | `^(\w+) has a sub-channel named (\w+)$` | [Local socket waits](../local_requests/wait.rs#L114) |
| Given | `^the reader has read an existing message in (\w+)$` | [Local socket waits](../local_requests/wait.rs#L129) |
| When | `^the reader waits for the next message in (\w+)$` | [Local socket waits](../local_requests/wait.rs#L142) |
| Then | `the request is still waiting` | [Local socket waits](../local_requests/wait.rs#L160) |
| When | `^the primary identity writes "([^"]+)" in (\w+)$` | [Local socket waits](../local_requests/wait.rs#L165) |
| Then | `^the read returns the new message from (\w+)$` | [Local socket waits](../local_requests/wait.rs#L178) |

## Wait for addressed inbox changes

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^(\w+) is a (reader\|writer) helper in (\w+)$` | [Local socket waits](../local_requests/wait.rs#L193) |
| When | `^(the primary identity\|\w+) (briefly )?waits for inbox changes$` | [Local socket waits](../local_requests/wait.rs#L205) |
| When | `^the primary identity addresses a message to (\w+) in (\w+)$` | [Local socket waits](../local_requests/wait.rs#L225) |
| Then | `^(\w+)'s inbox shows the new message$` | [Local socket waits](../local_requests/wait.rs#L231) |
| Then | `^(the primary identity\|\w+)'s inbox wait reports (a new revision\|the original revision at timeout)$` | [Local socket waits](../local_requests/wait.rs#L254) |
| When | `^the primary identity revokes (\w+)'s admission to (\w+)$` | [Local socket waits](../local_requests/wait.rs#L277) |
| Then | `the bound connection closes without a reply` | [Local socket waits](../local_requests/wait.rs#L291) |

## Admit and release waiting connections

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `waiting clients fill the ordinary connection budget` | [Local socket waits](../local_requests/wait.rs#L296) |
| Then | `a reserved connection reports status and refuses an ordinary request` | [Local socket waits](../local_requests/wait.rs#L318) |
| When | `one waiting client disconnects` | [Local socket waits](../local_requests/wait.rs#L329) |
| Then | `a new ordinary request is admitted while the other clients are still waiting` | [Local socket waits](../local_requests/wait.rs#L334) |

## Open and compact a migration authority journal

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given, When | `the operator opens the offline authority` | [Migration authority](../migration.rs#L135) |
| When | `the operator closes the offline authority` | [Migration authority](../migration.rs#L142) |
| When | `another operator tries to open the same authority` | [Migration authority](../migration.rs#L147) |
| Then | `opening is refused because the state directory is in use` | [Migration authority](../migration.rs#L152) |
| Then | `^the journal tail contains exactly these (records\|vote locks) in order$` | [Migration authority](../migration.rs#L373) |
| When | `the operator checkpoints and compacts the journal` | [Migration authority](../migration.rs#L391) |
| Then | `compaction truncates the write-ahead log` | [Migration authority](../migration.rs#L408) |
| Then | `the journal has a checkpoint and an empty tail` | [Migration authority](../migration.rs#L418) |
| When | `the operator replaces the journal with a copy at the same path` | [Migration authority](../migration.rs#L425) |

## Pin authenticated policies and keep bootstrap approvals

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^the operator pins (the authenticated original policy\|an authenticated policy for a second source)$` | [Migration authority](../migration.rs#L161) |
| When | `^the operator tries to pin (the authenticated original policy\|the original policy with a different expected digest\|a different authenticated policy for the same source)$` | [Migration authority](../migration.rs#L180) |
| Then | `the authority holds the original policy` | [Migration authority](../migration.rs#L203) |
| Given | `the source replica has committed a bootstrap approval lock for the original policy` | [Migration authority](../migration.rs#L218) |
| When | `the replica reopens its journal` | [Migration authority](../migration.rs#L225) |
| Then | `the original bootstrap policy can still be approved` | [Migration authority](../migration.rs#L231) |
| Then | `the replica refuses the replacement because it locks the original bootstrap policy` | [Migration authority](../migration.rs#L253) |

## Vote and abandon proposals

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `^the authority tries to endorse the (original\|competing\|second source's) proposal$` | [Migration authority](../migration.rs#L295) |
| Then | `^the authority refuses the (pin\|vote\|abandonment) because (.+)$` | [Migration authority](../migration.rs#L313) |
| Then | `^the authority returns (its first\|the same) signed vote$` | [Migration authority](../migration.rs#L356) |
| When | `the authority tries to abandon both proposals` | [Migration authority](../migration.rs#L466) |
| Then | `^the authority returns (its first\|the same) signed abandonment of both proposals$` | [Migration authority](../migration.rs#L477) |
| Then | `the journal tail holds the abandonment of both proposals` | [Migration authority](../migration.rs#L522) |
