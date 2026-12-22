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
| Given, When | `the agent starts` | [Delegation adoption](../owner_contacts/adoption.rs) |
| When | `the agent stops` | [Delegation adoption](../owner_contacts/adoption.rs) |
| Given, When | `^the (provider\|watcher) starts( with ordinary peer discovery enabled)?$` | [Owner contact sockets](../owner_contacts/behaviour.rs) |
| Given, When | `^the (provider\|watcher) stops$` | [Owner contact sockets](../owner_contacts/behaviour.rs) |
| When | `the operator attempts to start the watcher` | [Owner contact sockets](../owner_contacts/behaviour.rs) |
| Given | `a watcher with an owner-only route to a contact` | [Owner contact sockets](../owner_contacts/behaviour.rs) |
| When | `the contact and the unrelated peer stop` | [Owner contact sockets](../owner_contacts/behaviour.rs) |

## Read and validate owner contact settings

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^a version (\d+) owner contact file$` | [Owner contact reader](../../src/owner_contacts/behaviour.rs) |
| Given | `owner-contacts.yaml contains` | [Owner contact reader](../../src/owner_contacts/behaviour.rs) |
| Given | `^its (watch\|share) list contains (a bare address\|an address mapping with(?:out)? a pin\|this route)$` | [Owner contact reader](../../src/owner_contacts/behaviour.rs) |
| When | `^the daemon (reads\|checks) the owner contact file$` | [Owner contact reader](../../src/owner_contacts/behaviour.rs) |
| Then | `^it reads (\d+) (watch\|share) routes? for the configured owner with (no pin\|only the mapped endpoint's pin)$` | [Owner contact reader](../../src/owner_contacts/behaviour.rs) |
| Then | `^it reports a settings error (containing\|equal to) "([^"]+)"$` | [Owner contact reader](../../src/owner_contacts/behaviour.rs) |
| Then | `the daemon reports the newer file version and the highest supported version` | [Owner contact reader](../../src/owner_contacts/behaviour.rs) |
| Then | `the original file stays byte for byte unchanged` | [Owner contact reader](../../src/owner_contacts/behaviour.rs) |
| Given, When | `^the (provider\|watcher) configures owner contacts with (the full history\|the enrollment\|the journal pin) and (these routes\|no routes)$` | [Owner contact sockets](../owner_contacts/behaviour.rs) |
| When | `the operator checks the watcher's owner contact file` | [Owner contact sockets](../owner_contacts/behaviour.rs) |
| Then | `^the offline check (accepts the owner contact file\|reports an invalid address in the first owner entry)$` | [Owner contact sockets](../owner_contacts/behaviour.rs) |

## Pin and exchange verified owner history

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `the voter's enrolled owner is in the authority's configuration` | [Migration authority](../migration.rs) |
| When | `the operator records the owner's recovery in the configuration` | [Migration authority](../migration.rs) |
| When | `the operator removes the owner contact configuration` | [Migration authority](../migration.rs) |
| Given | `the provider has the owner's signed enrollment and recovery` | [Owner contact sockets](../owner_contacts/behaviour.rs) |
| Then | `the watcher refuses to serve because it holds no local owner signing key` | [Owner contact sockets](../owner_contacts/behaviour.rs) |
| Then | `its journal has no pin for that owner` | [Owner contact sockets](../owner_contacts/behaviour.rs) |
| Then | `both daemons have no joined channels` | [Owner contact sockets](../owner_contacts/behaviour.rs) |
| Then | `the watcher's journal receives the full owner history` | [Owner contact sockets](../owner_contacts/behaviour.rs) |
| Then | `^the watcher's journal holds (the full owner history(?: in one record)?\|the enrollment followed by the full owner history)$` | [Owner contact sockets](../owner_contacts/behaviour.rs) |

## Check peer routes, discovery, and sync

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `the watcher saves the provider as an ordinary peer without route hints` | [Owner contact sockets](../owner_contacts/behaviour.rs) |
| Then | `the saved peer entry has the provider's endpoint and no route hints` | [Owner contact sockets](../owner_contacts/behaviour.rs) |
| Then | `the watcher's only listed peer has the provider's configured address` | [Owner contact sockets](../owner_contacts/behaviour.rs) |
| Then | `the watcher reconnects to the provider with hybrid key exchange` | [Owner contact sockets](../owner_contacts/behaviour.rs) |
| When | `an unrelated peer requests the watcher's discovery addresses` | [Owner contact sockets](../owner_contacts/behaviour.rs) |
| When | `the contact sends a channel sync request to the watcher` | [Owner contact sockets](../owner_contacts/behaviour.rs) |
| Then | `the next two datagrams to the contact are owner history requests` | [Owner contact sockets](../owner_contacts/behaviour.rs) |
| Then | `the contact receives channel sync from the watcher` | [Owner contact sockets](../owner_contacts/behaviour.rs) |
| Then | `^the watcher has observed (no )?channel sync from the contact$` | [Owner contact sockets](../owner_contacts/behaviour.rs) |
| When | `^the watcher adds the (provider\|contact) as an ordinary peer$` | [Owner contact sockets](../owner_contacts/behaviour.rs) |
| Then | `^the watcher returns (no discovery addresses\|only the ordinary peer's endpoint)$` | [Owner contact sockets](../owner_contacts/behaviour.rs) |

## Issue and adopt delegations

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^the (former\|active) owner issues a delegation to the agent$` | [Delegation adoption](../owner_contacts/adoption.rs) |
| Given | `^the (agent\|former owner) has the signed recovery in (its configuration\|its journal tail\|its checkpoint)$` | [Delegation adoption](../owner_contacts/adoption.rs) |
| When | `^the agent asks to adopt the (former\|active) owner's delegation (over the local socket\|while stopped)$` | [Delegation adoption](../owner_contacts/adoption.rs) |
| Then | `the agent serves the active owner's delegation` | [Delegation adoption](../owner_contacts/adoption.rs) |
| Then | `^(adoption\|issuance) is refused because the signer is retired$` | [Delegation adoption](../owner_contacts/adoption.rs) |
| Then | `the agent's active delegation file and contact stay unchanged` | [Delegation adoption](../owner_contacts/adoption.rs) |
| Then | `the agent leaves no delegation file` | [Delegation adoption](../owner_contacts/adoption.rs) |
| Then | `the agent's journal data stays unchanged` | [Delegation adoption](../owner_contacts/adoption.rs) |
| When | `the former owner tries to issue a new delegation to the agent` | [Delegation adoption](../owner_contacts/adoption.rs) |

## Load, validate, and upgrade saved state

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `the unversioned saved state from an earlier daemon` | [Saved state](../../src/state/saved/behaviour.rs) |
| Given | `state.json contains` | [Saved state](../../src/state/saved/behaviour.rs) |
| Given | `^state.json has (version \d+\|a newer version) and an unfamiliar cursor map$` | [Saved state](../../src/state/saved/behaviour.rs) |
| Given, Then | `the daemon has no state directory` | [Saved state](../../src/state/saved/behaviour.rs) |
| When | `the daemon reads the saved state` | [Saved state](../../src/state/saved/behaviour.rs) |
| When | `^the daemon upgrades the saved state(?: again)?$` | [Saved state](../../src/state/saved/behaviour.rs) |
| Then | `^it returns (empty saved state\|the original values with empty defaults)$` | [Saved state](../../src/state/saved/behaviour.rs) |
| Then | `the daemon reports a malformed state file` | [Saved state](../../src/state/saved/behaviour.rs) |
| Then | `the daemon reports the newer file version and the highest supported version` | [Saved state](../../src/state/saved/behaviour.rs) |

## Preserve saved-state files and upgrade backups

| Keyword | Step or matcher | Binding |
|---|---|---|
| Then | `the original file stays byte for byte unchanged` | [Saved state](../../src/state/saved/behaviour.rs) |
| Then | `^the version (\d+) backup contains the original bytes$` | [Saved state](../../src/state/saved/behaviour.rs) |
| Then | `the state file and backup are regular files with private modes on Unix` | [Saved state](../../src/state/saved/behaviour.rs) |
| Then | `the state file and backup keep their bytes` | [Saved state](../../src/state/saved/behaviour.rs) |
| Given | `^the version (\d+) backup already holds (a private copy of that state\|different data)$` | [Saved state](../../src/state/saved/behaviour.rs) |
| Then | `the existing backup keeps its modification time` | [Saved state](../../src/state/saved/behaviour.rs) |
| Then | `^the upgrade is refused because the version (\d+) backup is in use$` | [Saved state](../../src/state/saved/behaviour.rs) |
| Then | `no upgrade backup exists` | [Saved state](../../src/state/saved/behaviour.rs) |

## Store and reopen local read positions and peer state

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `^the daemon records these positions for helper "([^"]+)" in "([^"]+)"$` | [Saved state](../../src/state/saved/behaviour.rs) |
| When | `^the daemon records these details for peer "([^"]+)"$` | [Saved state](../../src/state/saved/behaviour.rs) |
| When | `the daemon stores the saved state` | [Saved state](../../src/state/saved/behaviour.rs) |
| Then | `^the current state file contains (the original values\|empty saved state\|these values)$` | [Saved state](../../src/state/saved/behaviour.rs) |

## Copy and verify daemon backups

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^the source has (no keys\|keys\|keys, saved state, settings, and history archives)$` | [Backup](../backup.rs) |
| Given | `^the backup destination is (an absent path\|an empty directory\|a file\|a non-empty directory)$` | [Backup](../backup.rs) |
| When | `the operator backs up the state directory` | [Backup](../backup.rs) |
| Then | `the backup lists these files in order and contains only these files with private Unix permissions` | [Backup](../backup.rs) |
| Then | `^the backup is refused because (the destination is invalid\|the source is not initialized)$` | [Backup](../backup.rs) |
| Then | `the backup destination stays unchanged` | [Backup](../backup.rs) |
| Given | `the source journal holds a checkpoint and a committed message in its write-ahead log` | [Backup](../backup.rs) |
| Then | `^the backup reports (no journal version\|the version of the copied journal)$` | [Backup](../backup.rs) |
| When | `the source journal commits another message` | [Backup](../backup.rs) |
| Then | `the backed-up journal holds the checkpoint and the first message` | [Backup](../backup.rs) |

## Prepare and submit lifecycle decisions

| Keyword | Matcher | Binding |
|---|---|---|
| Given | `^the primary identity creates the lifecycle group (\w+)$` | [Lifecycle requests](../local_requests/lifecycle.rs) |
| When | `^the primary identity prepares (an archive\|a deletion)$` | [Lifecycle requests](../local_requests/lifecycle.rs) |
| Then | `the draft identifies the exact group and held boundary` | [Lifecycle requests](../local_requests/lifecycle.rs) |
| When | `the primary identity uploads and repeats the first proof part` | [Lifecycle requests](../local_requests/lifecycle.rs) |
| When | `the primary identity completes the proof upload` | [Lifecycle requests](../local_requests/lifecycle.rs) |
| Then | `^the local lifecycle reports (open\|archived\|deleted)$` | [Lifecycle requests](../local_requests/lifecycle.rs) |
| When | `the lifecycle daemon restarts` | [Lifecycle requests](../local_requests/lifecycle.rs) |
| Then | `the journal and managed state finish local purge` | [Lifecycle requests](../local_requests/lifecycle.rs) |
| Then | `^group writes fail with (\w+)$` | [Lifecycle requests](../local_requests/lifecycle.rs) |
| When | `a helper attempts to submit the proof` | [Lifecycle requests](../local_requests/lifecycle.rs) |
| When | `^the primary identity submits the proof (with a different digest\|to a different group)$` | [Lifecycle requests](../local_requests/lifecycle.rs) |
| Then | `^the lifecycle request fails with (\w+)$` | [Lifecycle requests](../local_requests/lifecycle.rs) |
| When | `the primary identity prepares a competing archive after another message` | [Lifecycle requests](../local_requests/lifecycle.rs) |
| When | `the primary identity switches to the competing proof` | [Lifecycle requests](../local_requests/lifecycle.rs) |
| Then | `^the upload reports the proof as (selected\|superseded)$` | [Lifecycle requests](../local_requests/lifecycle.rs) |
| Given | `a helper has reader access to the group` | [Lifecycle requests](../local_requests/lifecycle.rs) |
| When | `the primary identity opens a sub-channel` | [Lifecycle requests](../local_requests/lifecycle.rs) |
| When | `clients wait for new messages in the group and sub-channel` | [Lifecycle requests](../local_requests/lifecycle.rs) |
| Then | `^the message waits end with (\w+)$` | [Lifecycle requests](../local_requests/lifecycle.rs) |
| Given | `the primary identity holds a group with a history gap` | [Lifecycle requests](../local_requests/lifecycle.rs) |
| When | `^the primary identity previews the group (and accepts\|without accepting) partial history$` | [Lifecycle requests](../local_requests/lifecycle.rs) |
| Then | `^the preview reports a gap and (includes\|withholds) the statement$` | [Lifecycle requests](../local_requests/lifecycle.rs) |
| Given | `a member backs up the group with a message and a countdown and goes offline` | [Lifecycle requests](../local_requests/lifecycle.rs) |
| When | `the owner restores a backup taken after purge` | [Lifecycle requests](../local_requests/lifecycle.rs) |
| Then | `the restored daemon holds the signed deletion and refuses group reads` | [Lifecycle requests](../local_requests/lifecycle.rs) |
| When | `the member restores the older backup offline` | [Lifecycle requests](../local_requests/lifecycle.rs) |
| Then | `the member can read the message and the countdown remains` | [Lifecycle requests](../local_requests/lifecycle.rs) |
| When | `the member reconnects to the restored owner with desktop cleanup blocked` | [Lifecycle requests](../local_requests/lifecycle.rs) |
| Then | `^the owner sees the member's proof receipt (alone\|and signed deletion claim)$` | [Lifecycle requests](../local_requests/lifecycle.rs) |
| When | `the member releases the desktop settings lock` | [Lifecycle requests](../local_requests/lifecycle.rs) |
| Then | `the member's countdown is gone` | [Lifecycle requests](../local_requests/lifecycle.rs) |
| Given | `^the issuer has given the invitee an unused (full\|compact) invitation$` | [Invitation lifecycle](../local_requests/invitation.rs) |
| Given | `another member holds the signed deletion while the issuer is offline` | [Invitation lifecycle](../local_requests/invitation.rs) |
| When | `the invitee tries to join and exchanges messages with the holder in another group` | [Invitation lifecycle](../local_requests/invitation.rs) |
| Then | `the invitation remains pending without membership or a deletion proof` | [Invitation lifecycle](../local_requests/invitation.rs) |
| When | `the invitee starts another join after the other holder goes offline` | [Invitation lifecycle](../local_requests/invitation.rs) |
| When | `the issuer returns and the invitee reconnects` | [Invitation lifecycle](../local_requests/invitation.rs) |
| Then | `the invitee receives the signed deletion and cannot read the group` | [Invitation lifecycle](../local_requests/invitation.rs) |
| Then | `the channel list omits the deleted group and shows the other join as pending` | [Invitation lifecycle](../local_requests/invitation.rs) |
| When | `the stopped invitee has a stale join record from before deletion` | [Invitation lifecycle](../local_requests/invitation.rs) |
| Then | `backup refuses to copy the stale join record` | [Invitation lifecycle](../local_requests/invitation.rs) |
| When | `the invitee starts again` | [Invitation lifecycle](../local_requests/invitation.rs) |
| Then | `the invitee can back up the journal` | [Invitation lifecycle](../local_requests/invitation.rs) |
| Given | `the issuer gives the invitee two compact invitations with different expiry times` | [Invitation lifecycle](../local_requests/invitation.rs) |
| Then | `the issuer keeps both verifiers until the first invitation expires` | [Invitation lifecycle](../local_requests/invitation.rs) |
| Then | `the issuer removes only the first verifier` | [Invitation lifecycle](../local_requests/invitation.rs) |
| When | `the invitee tries the expired invitation` | [Invitation lifecycle](../local_requests/invitation.rs) |
| Then | `the join fails with invitation_expired without a deletion proof` | [Invitation lifecycle](../local_requests/invitation.rs) |
| When | `the invitee uses the other invitation` | [Invitation lifecycle](../local_requests/invitation.rs) |
| When | `the invitee tries the first invitation` | [Invitation lifecycle](../local_requests/invitation.rs) |
| Then | `the join reports archived_channel` | [Invitation lifecycle](../local_requests/invitation.rs) |
| Then | `the invitee awaits history for the signed archive without membership` | [Invitation lifecycle](../local_requests/invitation.rs) |
| When | `the issuer goes offline` | [Invitation lifecycle](../local_requests/invitation.rs) |
| Then | `the join stays pending with its retry token until the first invitation expires` | [Invitation lifecycle](../local_requests/invitation.rs) |
| Then | `the invitee discards the retry token and lists the join as expired` | [Invitation lifecycle](../local_requests/invitation.rs) |
| Then | `the invitee lists the expired join and cannot resume it` | [Invitation lifecycle](../local_requests/invitation.rs) |
| When | `the issuer returns and deletes the group` | [Invitation lifecycle](../local_requests/invitation.rs) |

## Prepare and check signing journals

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^the journal holds position (\d+) in the (first\|second) channel$` | [Signing marker](../../src/state/signing/behaviour.rs) |
| Given | `the operator saves a copy of the journal` | [Signing marker](../../src/state/signing/behaviour.rs) |
| Given | `^the daemon sends a message in the (first\|second) channel$` | [Signing marker](../../src/state/signing/behaviour.rs) |
| Given | `the daemon records its current signing marker` | [Signing marker](../../src/state/signing/behaviour.rs) |
| Given | `^the journal on disk is (the unchanged journal\|the saved journal in the same file\|a new copy of the (?:marked\|saved) journal\|the marked inode on a changed device)$` | [Signing marker](../../src/state/signing/behaviour.rs) |
| When | `^the (daemon\|offline migration authority) checks the journal(?: again)?$` | [Signing marker](../../src/state/signing/behaviour.rs) |

## Observe and release signing holds

| Keyword | Step or matcher | Binding |
|---|---|---|
| Then | `^signing has (no hold\|a hold for an older journal\|a hold for a moved file)$` | [Signing marker](../../src/state/signing/behaviour.rs) |
| Then | `^the signing (hold\|marker) records position (\d+) for the (first\|second) channel$` | [Signing marker](../../src/state/signing/behaviour.rs) |
| Then | `^the check adds (a\|no) hold record to the journal$` | [Signing marker](../../src/state/signing/behaviour.rs) |
| When | `^the daemon sends a message in the (first\|second) channel$` | [Signing marker](../../src/state/signing/behaviour.rs) |
| Then | `the message is refused because signing is held` | [Signing marker](../../src/state/signing/behaviour.rs) |
| Then | `^the message advances the journal to position (\d+) in the first channel$` | [Signing marker](../../src/state/signing/behaviour.rs) |
| When | `^the owner releases signing for the (first channel\|whole journal)$` | [Signing marker](../../src/state/signing/behaviour.rs) |
| When | `a signing hold is recorded in the journal` | [Migration authority](../migration.rs) |
| When | `the owner releases the whole signing hold through the daemon` | [Migration authority](../migration.rs) |
| Then | `the daemon reports that the whole hold ended` | [Migration authority](../migration.rs) |

## Record and validate signing markers

| Keyword | Step or matcher | Binding |
|---|---|---|
| Then | `the marker identifies the current journal file` | [Signing marker](../../src/state/signing/behaviour.rs) |
| Given, When | `^the daemon records positions for (its tracked channels\|no tracked channels)$` | [Signing marker](../../src/state/signing/behaviour.rs) |
| Then | `the signing marker records no positions` | [Signing marker](../../src/state/signing/behaviour.rs) |
| Given | `the signing marker was written by a newer build` | [Signing marker](../../src/state/signing/behaviour.rs) |
| Given | `the signing marker has version 0` | [Signing marker](../../src/state/signing/behaviour.rs) |
| Then | `the daemon reports the newer file version and the highest supported version` | [Signing marker](../../src/state/signing/behaviour.rs) |
| Then | `the daemon reports the signing marker as malformed` | [Signing marker](../../src/state/signing/behaviour.rs) |
| Then | `the original file stays byte for byte unchanged` | [Signing marker](../../src/state/signing/behaviour.rs) |

## Observe program file changes

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^the daemon starts with its executable (present\|missing)$` | [Program replacement](../../src/program/behaviour.rs) |
| When | `the daemon checks these files in order` | [Program replacement](../../src/program/behaviour.rs) |
| Then | `the program checks report these outcomes in order` | [Program replacement](../../src/program/behaviour.rs) |
| Given | `the executable path is a symbolic link to the running file` | [Program replacement](../../src/program/behaviour/process.rs) |
| When | `only the executable target's modification time changes` | [Program replacement](../../src/program/behaviour/process.rs) |

## Validate replacement versions and journal compatibility

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^the running version is "([^"]+)"$` | [Program replacement](../../src/program/behaviour.rs) |
| When | `^the replacement prints this output for (--version\|daemon check)$` | [Program replacement](../../src/program/behaviour.rs) |
| Then | `^the check (accepts\|refuses) (the journal\|"[^"]+")$` | [Program replacement](../../src/program/behaviour.rs) |
| Given | `a replacement whose compatibility check prints success and exits with status 5` | [Program replacement](../../src/program/behaviour/process.rs) |
| Given | `^a replacement that waits during its (version check\|compatibility check after opening a journal rehearsal)$` | [Program replacement](../../src/program/behaviour/process.rs) |
| When | `^the daemon validates the replacement(?: with a short (compatibility\|version) limit)?$` | [Program replacement](../../src/program/behaviour/process.rs) |
| Then | `^validation reports that the (compatibility\|version) check (timed out\|exited with status 5)$` | [Program replacement](../../src/program/behaviour/process.rs) |
| Then | `the compatibility check never started` | [Program replacement](../../src/program/behaviour/process.rs) |
| Then | `the rehearsal copy has been removed` | [Program replacement](../../src/program/behaviour/process.rs) |
| Then | `the compatibility process has exited` | [Program replacement](../../src/program/behaviour/process.rs) |

## Publish and clear restart notices for replacement executables

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `the daemon follows its original executable` | [Program replacement](../../src/program/behaviour/process.rs) |
| When | `^a replacement puts another executable in its place during its (version\|compatibility) check$` | [Program replacement](../../src/program/behaviour/process.rs) |
| Then | `no restart notice has been published` | [Program replacement](../../src/program/behaviour/process.rs) |
| When | `the new executable completes its version check` | [Program replacement](../../src/program/behaviour/process.rs) |
| Then | `^the daemon reports a restart for version "([^"]+)"$` | [Program replacement](../../src/program/behaviour/process.rs) |
| When | `the operator restores the original executable` | [Program replacement](../../src/program/behaviour/process.rs) |
| Then | `the restart notice clears` | [Program replacement](../../src/program/behaviour/process.rs) |

## Persist and remove helper keys

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^the key store holds the keys for (.+)$` | [Helper keys](../../src/state/subs/behaviour.rs) |
| When | `a directory blocks replacement of the helper key file` | [Helper keys](../../src/state/subs/behaviour.rs) |
| When | `^the daemon removes ([[:alnum:]]+)'s keys$` | [Helper keys](../../src/state/subs/behaviour.rs) |
| Then | `^the key store reports (success\|a file replacement failure)$` | [Helper keys](../../src/state/subs/behaviour.rs) |
| Then | `^(the live key store\|a reopened key store) holds only the keys for (.+)$` | [Helper keys](../../src/state/subs/behaviour.rs) |
| When | `the original helper key file is restored` | [Helper keys](../../src/state/subs/behaviour.rs) |
| When | `the live key store retries its pending removals` | [Helper keys](../../src/state/subs/behaviour.rs) |

## Publish and read profile status

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^a status with text "([^"]*)", emoji "([^"]*)", and expiry (none\|\d+)$` | [Profile status clock](../../src/server/profile/behaviour.rs) |
| When | `^the reader checks it at Unix millisecond (\d+)$` | [Profile status clock](../../src/server/profile/behaviour.rs) |
| Then | `^the status is (current\|not current)$` | [Profile status clock](../../src/server/profile/behaviour.rs) |
| Given | `^the primary identity belongs to the groups (\w+) and (\w+)$` | [Profile status socket](../local_requests/profile.rs) |
| When | `^the participant sets the profile status to "([^"]*)" (without an expiry\|with an expiry)$` | [Profile status socket](../local_requests/profile.rs) |
| When | `the daemon's clock reaches or passes the status expiry` | [Profile status socket](../local_requests/profile.rs) |
| When | `the daemon restarts` | [Profile status socket](../local_requests/profile.rs) |
| Then | `^the profile and both channels show (that\|no) status$` | [Profile status socket](../local_requests/profile.rs) |

## Bind a helper and check its scope on the local socket

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^the primary identity belongs to the groups (\w+) and (\w+)$` | [Helper authority socket](../local_requests/authority.rs) |
| Given | `^(\w+) is a (reader\|writer) helper in (\w+)$` | [Helper authority socket](../local_requests/authority.rs) |
| Given | `^the launcher binds the local connection to (\w+)$` | [Helper authority socket](../local_requests/authority.rs) |
| When | `the bound client lists its channels` | [Helper authority socket](../local_requests/authority.rs) |
| Then | `^the list contains only (\w+)$` | [Helper authority socket](../local_requests/authority.rs) |
| Given | `^the primary identity creates another group named (\w+)$` | [Helper authority socket](../local_requests/authority.rs) |
| When | `^the (bound client\|primary identity) asks for (\w+)'s members by (name\|token)$` | [Helper authority socket](../local_requests/authority.rs) |
| Then | `the members include the helper` | [Helper authority socket](../local_requests/authority.rs) |
| Given | `^the primary identity writes "([^"]+)" in (\w+)$` | [Helper authority socket](../local_requests/authority.rs) |
| When | `^the bound client forwards that message from (\w+) to (\w+)$` | [Helper authority socket](../local_requests/authority.rs) |
| Then | `^(\w+) contains (the helper's forward\|no forward)$` | [Helper authority socket](../local_requests/authority.rs) |
| When | `^the bound client asks for (the daemon's peers\|the daemon's profile\|the daemon-wide changes)$` | [Helper authority socket](../local_requests/authority.rs) |
| Then | `^the daemon refuses with "([^"]+)"$` | [Helper authority socket](../local_requests/authority.rs) |
| When | `^the bound client asks for its status( as the primary identity)?$` | [Helper authority socket](../local_requests/authority.rs) |
| Then | `the status names the helper` | [Helper authority socket](../local_requests/authority.rs) |

## Read from and wait for channel streams

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `the daemon is running` | [Local socket waits](../local_requests/wait.rs) |
| Given | `^the group (\w+) exists$` | [Local socket waits](../local_requests/wait.rs) |
| Given | `^(\w+) has a sub-channel named (\w+)$` | [Local socket waits](../local_requests/wait.rs) |
| Given | `^the reader has read an existing message in (\w+)$` | [Local socket waits](../local_requests/wait.rs) |
| When | `^the reader waits for the next message in (\w+)$` | [Local socket waits](../local_requests/wait.rs) |
| Then | `the request is still waiting` | [Local socket waits](../local_requests/wait.rs) |
| When | `^the primary identity writes "([^"]+)" in (\w+)$` | [Local socket waits](../local_requests/wait.rs) |
| Then | `^the read returns the new message from (\w+)$` | [Local socket waits](../local_requests/wait.rs) |
| Then | `^the history of (\w+) records the message's arrival during the write$` | [Local socket waits](../local_requests/wait.rs) |

## Wait for addressed inbox changes

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^(\w+) is a (reader\|writer) helper in (\w+)$` | [Local socket waits](../local_requests/wait.rs) |
| When | `^(the primary identity\|\w+) (briefly )?waits for inbox changes$` | [Local socket waits](../local_requests/wait.rs) |
| When | `^the primary identity addresses a message to (\w+) in (\w+)$` | [Local socket waits](../local_requests/wait.rs) |
| Then | `^(\w+)'s inbox shows the new message$` | [Local socket waits](../local_requests/wait.rs) |
| Then | `^(the primary identity\|\w+)'s inbox wait reports (a new revision\|the original revision at timeout)$` | [Local socket waits](../local_requests/wait.rs) |
| When | `^the primary identity revokes (\w+)'s admission to (\w+)$` | [Local socket waits](../local_requests/wait.rs) |
| Then | `the bound connection closes without a reply` | [Local socket waits](../local_requests/wait.rs) |

## Admit and release waiting connections

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `waiting clients fill the ordinary connection budget` | [Local socket waits](../local_requests/wait.rs) |
| Then | `a reserved connection reports status and refuses an ordinary request` | [Local socket waits](../local_requests/wait.rs) |
| When | `one waiting client disconnects` | [Local socket waits](../local_requests/wait.rs) |
| Then | `a new ordinary request is admitted while the other clients are still waiting` | [Local socket waits](../local_requests/wait.rs) |

## Open and compact a migration authority journal

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given, When | `the operator opens the offline authority` | [Migration authority](../migration.rs) |
| When | `the operator closes the offline authority` | [Migration authority](../migration.rs) |
| When | `another operator tries to open the same authority` | [Migration authority](../migration.rs) |
| Then | `opening is refused because the state directory is in use` | [Migration authority](../migration.rs) |
| Then | `^the journal tail contains exactly these (records\|vote locks) in order$` | [Migration authority](../migration.rs) |
| When | `the operator checkpoints and compacts the journal` | [Migration authority](../migration.rs) |
| Then | `compaction truncates the write-ahead log` | [Migration authority](../migration.rs) |
| Then | `the journal has a checkpoint and an empty tail` | [Migration authority](../migration.rs) |
| When | `the operator replaces the journal with a copy at the same path` | [Migration authority](../migration.rs) |

## Pin authenticated policies and keep bootstrap approvals

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^the operator pins (the authenticated original policy\|an authenticated policy for a second source)$` | [Migration authority](../migration.rs) |
| When | `^the operator tries to pin (the authenticated original policy\|the original policy with a different expected digest\|a different authenticated policy for the same source)$` | [Migration authority](../migration.rs) |
| Then | `the authority holds the original policy` | [Migration authority](../migration.rs) |
| Given | `the source replica has committed a bootstrap approval lock for the original policy` | [Migration authority](../migration.rs) |
| When | `the replica reopens its journal` | [Migration authority](../migration.rs) |
| Then | `the original bootstrap policy can still be approved` | [Migration authority](../migration.rs) |
| Then | `the replica refuses the replacement because it locks the original bootstrap policy` | [Migration authority](../migration.rs) |

## Vote and abandon proposals

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `^the authority tries to endorse the (original\|competing\|second source's) proposal$` | [Migration authority](../migration.rs) |
| Then | `^the authority refuses the (pin\|vote\|abandonment) because (.+)$` | [Migration authority](../migration.rs) |
| Then | `^the authority returns (its first\|the same) signed vote$` | [Migration authority](../migration.rs) |
| When | `the authority tries to abandon both proposals` | [Migration authority](../migration.rs) |
| Then | `^the authority returns (its first\|the same) signed abandonment of both proposals$` | [Migration authority](../migration.rs) |
| Then | `the journal tail holds the abandonment of both proposals` | [Migration authority](../migration.rs) |

## Provision and hand off a private identity

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `Alice has asked Charlie about an introduction to Bob` | [Private identity](../introduction.rs) |
| When | `Charlie prepares the private identity Cedar` | [Private identity](../introduction.rs) |
| Then | `Cedar has independent protected keys and a blank profile` | [Private identity](../introduction.rs) |
| Then | `the request still needs Charlie's explicit trust` | [Private identity](../introduction.rs) |
| Then | `reopening after restart selects only Cedar` | [Private identity](../introduction.rs) |
| Then | `Cedar's daemon lock is held until the private choice is dropped` | [Private identity](../introduction.rs) |
| When | `^Cedar's pending directory acquires (a held journal\|the primary profile\|a copied delegation\|an existing contact list)$` | [Private identity](../introduction.rs) |
| Then | `Charlie cannot reopen Cedar for approval` | [Private identity](../introduction.rs) |
| When | `Cedar's directory becomes unavailable` | [Private identity](../introduction.rs) |
| Then | `reloading the request creates no replacement identity` | [Private identity](../introduction.rs) |
| When | `Charlie tries to prepare Cedar under a root too long for a Unix socket` | [Private identity](../introduction.rs) |
| When | `Charlie blocks the introducer before preparing a private identity` | [Private identity](../introduction.rs) |
| Then | `the private identity root stays empty` | [Private identity](../introduction.rs) |
| When | `both participants trust Alice for this request and exchange their chosen contacts` | [Private identity](../introduction.rs) |
| When | `Charlie restarts without the request selector and recovers the private handoff` | [Private identity](../introduction.rs) |
| Then | `expiry prevents the first installation even after clock reversal` | [Private identity](../introduction.rs) |
| Then | `installing the contact leaves the unrelated journal untouched` | [Private identity](../introduction.rs) |
| When | `Cedar starts and stops before anyone retrieves the peer contact` | [Private identity](../introduction.rs) |
| Then | `Bob and Cedar exchange direct messages over loopback and recover them after restart` | [Private identity](../introduction.rs) |
| Then | `neither Alice nor Charlie has the new direct channel` | [Private identity](../introduction.rs) |

## Route hints of introduced contacts

A relay list is `the public relays`, `no relays`, or `the relays` and a
quoted list. Route hints are `none` or a quoted list.

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^the daemon uses (the public relays\|no relays\|the relays .+)$` | [Route hints](../route_hints.rs) |
| Given | `the daemon uses one relay more than a contact can carry` | [Route hints](../route_hints.rs) |
| Then | `^a consenting participant shares (none\|.+)$` | [Route hints](../route_hints.rs) |
| Given, When | `^(Charlie\|Bob) advertises (nothing\|capability [12]\|capabilities 2 then 1\|capabilities 1 then 2)$` | [Route hints](../route_hints.rs) |
| When | `an earlier build at Charlie's endpoint renews his route with capability 1 until his capability 2 has ended` | [Route hints](../route_hints.rs) |
| Given, When | `Charlie advertises capability 1 from another endpoint` | [Route hints](../route_hints.rs) |
| Then | `^Alice issues requests of version (1\|2) to Charlie and Bob$` | [Route hints](../route_hints.rs) |
| When | `Alice starts introducing Charlie and Bob` | [Route hints](../route_hints.rs) |
| When | `^the wait for route-hint support (has almost ended\|ends)$` | [Route hints](../route_hints.rs) |
| Given | `^a wait for route-hint support (has passed\|has almost passed)$` | [Route hints](../route_hints.rs) |
| Then | `^Alice waits for route-hint support( for a millisecond)?$` | [Route hints](../route_hints.rs) |
| Given | `^an introduced contact carries the route hints (.+)$` | [Route hints](../route_hints.rs) |
| Given | `^its endpoint claim is (current\|expired)$` | [Route hints](../route_hints.rs) |
| Given | `^the daemon knows (no address\|an address) for its endpoint$` | [Route hints](../route_hints.rs) |
| When | `^the daemon receives the contact(?: again)?$` | [Route hints](../route_hints.rs) |
| When | `its endpoint claim ends` | [Route hints](../route_hints.rs) |
| When | `^the daemon restarts( after the endpoint claim ends)?$` | [Route hints](../route_hints.rs) |
| Then | `^the daemon dials the contact through (no route\|the relays .+)$` | [Route hints](../route_hints.rs) |
| Then | `^the contact is (a\|not a) sync target$` | [Route hints](../route_hints.rs) |
