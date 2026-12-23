# Node step catalog

Steps are grouped by the operation or observation they express. The
keywords show where a step can be used. Matchers are listed as registered,
with a link to the Rust binding for each runner.

## Node sub-channel steps

The [simulator bindings](../sim/behaviour/gherkin/subchannels.rs) use the
channel and participants established in the scenario.

- `Given Ben creates the sub-channel "web"` saves the new sub-channel ID
  under its path. Add `under "parent"` to name a parent created earlier.
  The child then has the path `parent.web`.
- `Given Ben subscribes to "web"` sets up a subscription. Use
  `When Ben subscribes to "web"` to exercise the subscription itself.

See [forge links](sim/subchannels/forge.feature) and
[subscriptions](sim/subchannels/subscriptions.feature). Synchronization
remains a separate step.

## Set up connectivity, replicas, and restarts

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^(.+) uses? the relay$` | [Relay](../iroh.rs) |
| Given | `^(.+) knows? (\w+)'s relay address$` | [Relay](../iroh.rs) |
| Given, When | `^the replicas synchronize(?: at (\d+) seconds? after setup)?$` | [Simulator](../sim/behaviour/gherkin.rs) |
| Then | `the replicas exchange summaries without sending envelopes` | [Simulator](../sim/behaviour/gherkin.rs) |
| When | `^(.+) loses? contact with the other replicas$` | [Simulator](../sim/behaviour/gherkin.rs) |
| When | `the network reconnects` | [Simulator](../sim/behaviour/gherkin.rs) |
| When | `the upgrade replicas synchronize` | [Simulator](../sim/behaviour/gherkin/cutover.rs) |
| When | `the older replica restarts with Hybrid support` | [Simulator](../sim/behaviour/gherkin/cutover.rs) |
| When | `^(\w+) goes offline$` | [Simulator](../sim/behaviour/gherkin/delivery.rs) |
| When | `^(\w+) comes online$` | [Simulator](../sim/behaviour/gherkin/delivery.rs) |
| When | `^(\w+) comes online at a new endpoint from the checkpoint$` | [Simulator](../sim/behaviour/gherkin/delivery.rs) |
| When | `the mailbox restarts from the checkpoint` | [Simulator](../sim/behaviour/gherkin/delivery.rs) |
| When | `^(\w+) restarts from the (journal\|checkpoint)$` | [Simulator](../sim/behaviour/gherkin/delivery.rs) |
| When | `the direct replicas synchronize` | [Simulator](../sim/behaviour/gherkin/direct_recovery.rs) |
| When | `the recovery replicas synchronize` | [Simulator](../sim/behaviour/gherkin/recovery.rs) |
| When | `the recovered device restarts from its journal` | [Simulator](../sim/behaviour/gherkin/recovery.rs) |

## Create channels, follow them, and check replica scope

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^(\w+) creates a channel with (\w+) as an observer$` | [Relay](../iroh.rs) |
| When | `^(.+) follows? the channel$` | [Relay](../iroh.rs) |
| Then | `^the replicas for (.+) have no channels$` | [Relay](../iroh.rs) |
| Given | `^(\w+) creates a channel(?: with a reply limit of (\d+))?$` | [Simulator](../sim/behaviour/gherkin.rs) |
| Given | `^(\w+) creates a hybrid channel$` | [Simulator](../sim/behaviour/gherkin.rs) |
| Given | `^(\w+) authorizes the mailbox$` | [Simulator](../sim/behaviour/gherkin.rs) |
| Given, When | `^(\w+) creates a private channel "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/delivery.rs) |
| Given | `^(\w+) creates a channel with (\w+ as a permanent observer\|\w+(?:, \w+)* and \w+ as permanent observers)$` | [Simulator](../sim/behaviour/gherkin/membership.rs) |
| Given | `^(\w+)'s agent (\w+) creates a channel$` | [Simulator](../sim/behaviour/gherkin/membership.rs) |
| When | `^(\w+) follows the channel without a grant$` | [Simulator](../sim/behaviour/gherkin/membership.rs) |
| Then | `^the replica for (\w+) holds no channel entries$` | [Simulator](../sim/behaviour/gherkin/membership.rs) |
| When | `the recovered device follows the source channel` | [Simulator](../sim/behaviour/gherkin/recovery.rs) |
| Given, When | `^(.+) share a group "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/references.rs) |

## Admit participants, manage roles, and deliver keys

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^(\w+) admits (\w+) as a writer with access to new messages$` | [Relay](../iroh.rs) |
| Given | `these participants join the channel:` | [Simulator](../sim/behaviour/gherkin.rs) |
| Given, When | `^(.+) joins? as (?:an? )?(reader\|writer\|operator\|admin)s?( with access to new messages)?$` | [Simulator](../sim/behaviour/gherkin.rs) |
| Then | `^the node rejects the (send request\|revocation\|policy change) because of the role$` | [Simulator](../sim/behaviour/gherkin.rs) |
| Then | `the node cannot confirm the recipient's key` | [Simulator](../sim/behaviour/gherkin/delivery.rs) |
| Given | `^(\w+) admits (\w+) as (?:an? )?(reader\|writer\|operator\|admin)$` | [Simulator](../sim/behaviour/gherkin/membership.rs) |
| When | `^(\w+) gives (\w+) (the writer role with )?access to the full history$` | [Simulator](../sim/behaviour/gherkin/membership.rs) |
| Given | `^(\w+) adds (\w+) as a helper$` | [Simulator](../sim/behaviour/gherkin/membership.rs) |
| Then | `^the replicas for (.+) show (\w+) as a helper of (\w+)$` | [Simulator](../sim/behaviour/gherkin/membership.rs) |
| When | `^(\w+) requests these grants for helper (\w+) with these results:$` | [Simulator](../sim/behaviour/gherkin/membership.rs) |
| When | `^(\w+) (revokes\|asks the node to revoke\|tries to revoke) the access of (\w+)$` | [Simulator](../sim/behaviour/gherkin/membership.rs) |
| When | `^(\w+) leaves the channel$` | [Simulator](../sim/behaviour/gherkin/membership.rs) |
| Then | `^the (?:replica for (\w+) shows\|replicas for (\w+(?:, \w+)* and \w+) show) (\w+(?:(?:, \| and )\w+)*) as (a member\|members\|removed\|a permanent reader)$` | [Simulator](../sim/behaviour/gherkin/membership.rs) |
| When | `^(\w+) checks for expiry of (\w+) (?:(\d+) minutes after admission\|(\d+) seconds? after the default lifetime)$` | [Simulator](../sim/behaviour/gherkin/membership.rs) |
| When | `^(\w+) renews (\w+) (\d+) minutes after admission$` | [Simulator](../sim/behaviour/gherkin/membership.rs) |
| Then | `^the replica for (\w+) shows (\w+) as an agent of (\w+)$` | [Simulator](../sim/behaviour/gherkin/membership.rs) |
| When | `^(\w+) demotes (\w+) to a reader$` | [Simulator](../sim/behaviour/gherkin/membership.rs) |
| Given | `^(\w+) is the backup admin for (\w+)$` | [Simulator](../sim/behaviour/gherkin/membership.rs) |
| When | `^(\w+) processes the key change at (\d+) milliseconds after setup$` | [Simulator](../sim/behaviour/gherkin/membership.rs) |

## Delegate, recover, and share owner authority

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^(\w+) holds a recovered owner key$` | [Relay](../iroh.rs) |
| Given | `^(\w+) pins the original enrollment of that owner$` | [Relay](../iroh.rs) |
| Given | `^(\w+) shares the owner key history with (\w+)$` | [Relay](../iroh.rs) |
| Then | `^(\w+) sees the original owner key$` | [Relay](../iroh.rs) |
| When | `^(\w+) watches the owner's history at (\w+)'s endpoint$` | [Relay](../iroh.rs) |
| Then | `^(\w+) learns the recovered owner key$` | [Relay](../iroh.rs) |
| Given | `^(\w+) gives (\w+) authority to act as an agent$` | [Simulator](../sim/behaviour/gherkin.rs) |
| Given, When | `^(\w+) transfers the seat to (\w+)$` | [Simulator](../sim/behaviour/gherkin.rs) |
| When | `^(\w+) tries to transfer the seat to (\w+)$` | [Simulator](../sim/behaviour/gherkin.rs) |
| Then | `^the node refuses the transfer because (the arbiter has a live contract\|the active vote needs its signer)$` | [Simulator](../sim/behaviour/gherkin.rs) |
| When | `Alice recovers to a new owner key` | [Simulator](../sim/behaviour/gherkin/direct_recovery.rs) |
| Given | `^a device holds the recovered key for a certified cutover (with\|without) pinned owner history$` | [Simulator](../sim/behaviour/gherkin/recovery.rs) |
| Given | `a delegate belongs to a channel under the original owner key` | [Simulator](../sim/behaviour/gherkin/recovery.rs) |
| When | `the owner recovers to a new key` | [Simulator](../sim/behaviour/gherkin/recovery.rs) |
| When | `the admin tries to admit another delegate of the retired key` | [Simulator](../sim/behaviour/gherkin/recovery.rs) |
| Then | `the node rejects the grant because the signing key is retired` | [Simulator](../sim/behaviour/gherkin/recovery.rs) |
| Then | `^the admin still reads "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/recovery.rs) |

## Check group lifecycle authority

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^the lifecycle statement (deletes the group\|archives the group at genesis\|archives the group as held by \w+)(?: keeping ("[^"]+"\|the \w+ grant to \w+) for ancestry only\|( using heads only))?$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs) |
| Given | `^the replica(?: for (\w+))? pins (\w+)'s owner enrollment with (\w+) as recovery signer$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs) |
| Given | `^the replica(?: for (\w+))? learns that (\w+) (rotated\|recovered) owner signing authority to (\w+)( from enrollment)?$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs) |
| When | `^(\w+) approves the lifecycle statement as (the creating owner\|observer \w+)(?: under (the owner enrollment\|the latest owner history\|the seat transfer to \w+))?$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs) |
| Given | `^(\w+) and (\w+) endorse (matching\|conflicting) lifecycle evidence for (\w+)'s seat$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs) |
| When | `^(\w+) checks the lifecycle approvals(?: for the group named "([^"]+)")?$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs) |
| Then | `^the lifecycle authority check (accepts the approvals\|refuses the signer\|requires every approval\|refuses a different statement\|requires the detached transfer\|needs the accepted rotation\|refuses the rotation\|refuses an unrequired observer approval)$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs) |

## Check carried lifecycle proofs against known authority

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `^the parties package the portable lifecycle proof( with owner history)?(?: as "([^"]+)")?$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs) |
| When | `^(\w+\|the mailbox\|a new replica) checks the portable lifecycle proof(?: "([^"]+)")?(?: for (?:the group named "([^"]+)"\|(the direct channel)))?$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs) |
| Then | `^the receipt check (succeeds\|refuses the signer\|finds conflicting owner pins\|refuses the held rotation\|refuses the held archive history\|requires a known group\|refuses another group)$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs) |
| When | `^(\w+) learns of a competing rotation from (\w+) to (\w+)$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs) |
| Then | `^the replica for (\w+) knows (\w+)'s log has forked$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs) |

## Record lifecycle decisions and authority evidence

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `^(\w+) starts synchronization with (\w+)$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs) |
| Then | `^(\w+) has queued no lifecycle frames for (\w+)$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs) |
| Then | `^(\w+) has (a\|no) report from (\w+) for the selected proof$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs) |
| Then | `^(\w+) has (a\|no) deletion claim from (\w+)( until one minute after the latest issue time)?$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs) |
| When | `^(\w+) completes local purge and sends a deletion claim to (\w+)$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs) |
| When | `^(\w+) checks for an archive to report to (\w+)$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs) |
| Then | `^(\w+) has (an\|no) archive claim from (\w+)$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs) |
| When | `^(\w+) sends (\w+) a signed (archive\|deletion) claim (for the selected proof\|for another proof\|for another endpoint\|from the future\|that has expired)$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs) |
| When | `^(\w+) receives (\w+)'s deletion (claim twice\|claims in issue order\|claims in reverse order)$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs) |
| When | `^(?:(\w+)\|the mailbox) records received lifecycle evidence$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs) |
| When | `^(\w+) prepares receipt of "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs) |
| When | `the prepared receipt is replayed after commit` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs) |
| When | `^(\w+) restarts from the journal followed by (.+)$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs) |
| Then | `^the journal replay (succeeds\|stops at the malformed record)$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs) |
| Then | `the retry prepares no new receipt record` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs) |
| Then | `^the (?:replica for (\w+)\|mailbox) (holds no selected lifecycle proof\|selects "([^"]+)"\|awaits history for "([^"]+)"\|holds no pending archive)$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs) |
| Then | `^the (?:replica for (\w+)\|mailbox) selects the lower archive commitment of "([^"]+)" and "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs) |
| Then | `^(\w+) reads "([^"]+)" exactly when "([^"]+)" is selected$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs) |
| When | `^(?:(\w+)\|the mailbox) purges retired history$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs) |
| Given | `the earlier detached lifecycle transfers are set aside` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs) |

## Read archived history and recover excluded entries

| Keyword | Step or matcher | Binding |
|---|---|---|
| Then | `^(\w+) cannot look up or transfer the archived group's entry "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs) |
| Then | `^(\w+) can recover the excluded entry "([^"]+)" with file contents "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs) |
| Then | `^(\w+) cannot recover the excluded entry "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs) |
| Then | `^(\w+) can use "([^"]+)" only as an archive dependency( under the signed boundary)?$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs) |

## Block deleted history and cancel pending transfers

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `^(\w+) saves single and multipart history archives$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs) |
| When | `^(\w+) queues an answer to (\w+)'s fetch for "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs) |
| Then | `the queued history answer cannot be sent` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs) |
| Then | `^(\w+) cannot access the deleted group's history for "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs) |

## Close channel operations and preserve verified succession

| Keyword | Step or matcher | Binding |
|---|---|---|
| Then | `^the node (accepts the send\|refuses the send because the group is (archived\|deleted))$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs) |
| Then | `^(\w+) cannot perform these channel operations because the group is (archived\|deleted):$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs) |
| When | `^(\w+) commits a vote lock for the drafted cutover$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs) |
| Then | `^(\w+)'s offline authority refuses a cutover vote since the group is (archived\|deleted)$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs) |
| When | `^(\w+) receives the certified cutover(?: (with a mismatched history boundary))?$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs) |
| Then | `^the certified cutover is (applied\|retained\|unavailable\|refused for (?:mismatched\|missing) history) on (\w+)'s replica$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs) |

## Preview and verify archive boundaries

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `^(\w+) previews an archive of the (group\|direct channel)$` | [Simulator](../sim/behaviour/gherkin/archive.rs) |
| Then | `the archive preview is complete` | [Simulator](../sim/behaviour/gherkin/archive.rs) |
| Then | `^the archive preview excludes (\d+) held entr(?:y\|ies) and reports these ranges:$` | [Simulator](../sim/behaviour/gherkin/archive.rs) |
| Then | `the partial archive preview requires explicit acceptance` | [Simulator](../sim/behaviour/gherkin/archive.rs) |
| Then | `the archive preview has these heads:` | [Simulator](../sim/behaviour/gherkin/archive.rs) |
| When | `an archive statement commits to these heads:` | [Simulator](../sim/behaviour/gherkin/archive.rs) |
| When | `^the caller accepts the (partial\|complete) archive preview$` | [Simulator](../sim/behaviour/gherkin/archive.rs) |
| When | `^(\w+) checks the archive statement against (its original\|the latest) boundary$` | [Simulator](../sim/behaviour/gherkin/archive.rs) |
| Then | `^the archive check (accepts the exact boundary\|needs more history\|refuses a different commitment\|refuses a different branch\|refuses a cut with a dependency outside it)$` | [Simulator](../sim/behaviour/gherkin/archive.rs) |
| Then | `^archive preview (needs the genesis\|requires a group)$` | [Simulator](../sim/behaviour/gherkin/archive.rs) |
| Then | `^(\w+)'s lifecycle status of the direct channel requires a group$` | [Simulator](../sim/behaviour/gherkin/archive.rs) |
| Then | `^the archive preview reports the missing (announcement\|guide) "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/archive.rs) |

## Deliver selected envelopes to replicas

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `^(\w+) (receives\|replays) only "([^"]+)" from (\w+)( without optional causal parents)?$` | [Simulator](../sim/behaviour/gherkin/archive.rs) |
| When | `^(\w+) receives a different signed entry at the position of "([^"]+)" from (\w+)$` | [Simulator](../sim/behaviour/gherkin/archive.rs) |
| When | `^(?:(\w+)\|the mailbox) sends a summary to (\w+)( and the answer is lost)?$` | [Simulator](../sim/behaviour/gherkin/delivery.rs) |
| When | `^(\w+) receives "([^"]+)" from (\w+) with a damaged signature$` | [Simulator](../sim/behaviour/gherkin/delivery.rs) |
| Then | `^(\w+) has refused (\d+) entr(?:y\|ies) over its quota$` | [Simulator](../sim/behaviour/gherkin/delivery.rs) |
| Then | `^the summary carries (no transport bindings\|transport bindings)$` | [Simulator](../sim/behaviour/gherkin/delivery.rs) |
| When | `^(\w+)'s earlier responses to (\w+) (are still waiting\|have been sent)$` | [Simulator](../sim/behaviour/gherkin/delivery.rs) |
| When | `^(\d+) minutes pass$` | [Simulator](../sim/behaviour/gherkin/delivery.rs) |
| When | `^the relay window passes$` | [Simulator](../sim/behaviour/gherkin/delivery.rs) |
| Then | `^the answer carries (no envelopes\|envelopes\|no summary of its own\|a summary of its own)$` | [Simulator](../sim/behaviour/gherkin/delivery.rs) |
| When | `^(\w+)'s queued frames reach (\w+) alone$` | [Simulator](../sim/behaviour/gherkin/delivery.rs) |
| Then | `^the answer carries (\d+) envelopes? in (\d+) frames?$` | [Simulator](../sim/behaviour/gherkin/delivery.rs) |
| Then | `^(\w+) has queued (no envelopes\|envelopes) for (\w+)$` | [Simulator](../sim/behaviour/gherkin/delivery.rs) |
| When | `the network records every datagram` | [Simulator](../sim/behaviour/gherkin/references.rs) |
| When | `^(\w+) and (\w+) synchronize alone$` | [Simulator](../sim/behaviour/gherkin/references.rs) |
| Then | `^the recorded datagrams show this of (\w+):$` | [Simulator](../sim/behaviour/gherkin/references.rs) |

The summary steps exchange one sync round between two participants, or
a participant and the mailbox, and keep the answer for the
`the answer carries` steps. See
[sync pacing](sim/sync/pacing.feature). `queued frames reach` delivers
what a node queued for one participant, drops the rest, and keeps those
frames as the answer. See [forwarding](sim/sync/forwarding.feature).

The recording steps keep every datagram put on the simulated network from
then on, with its endpoints. `synchronize alone` starts sync rounds only
between the two participants named; datagrams any node sends in reply
are still delivered and recorded. The datagram table takes the columns
Observation and Datagrams (`none` or `some`). The observations are
`addressed to or from the endpoint`, `carrying the identity key`,
`carrying the author name` and `carrying the endpoint`. Bodies are
encrypted on the network, so `refers to` checks the decoded copy: its
references, and that it holds no other participant's identity key or
author name. See [participant references](sim/membership/references.feature).

## Pace sync over a connection

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `^(\w+) sends (.+) messages(?:, (\w+) receiving every other one)?$` | [Simulator](../sim/behaviour/gherkin/pacing.rs) |
| When | `^(\w+) creates (.+) sub-channels with a message in each$` | [Simulator](../sim/behaviour/gherkin/pacing.rs) |
| When | `^(\w+) admits (.+) readers who stay offline$` | [Simulator](../sim/behaviour/gherkin/pacing.rs) |
| Then | `^(\w+) holds an entry of more than (\d+) KiB$` | [Simulator](../sim/behaviour/gherkin/pacing.rs) |
| When | `^(\w+) and (\w+) stay connected for (.+) (seconds\|milliseconds)(?: at (\d+) KiB/s)?(?:, (\w+) reading nothing)?(?:, (\w+) sending "([^"]+)" after (\d+) seconds?)?$` | [Simulator](../sim/behaviour/gherkin/pacing.rs) |
| Then | `^no envelope reached (\w+) twice$` | [Simulator](../sim/behaviour/gherkin/pacing.rs) |
| Then | `^(\w+) queued at most (.+) envelopes for (\w+)$` | [Simulator](../sim/behaviour/gherkin/pacing.rs) |
| Then | `^(\w+) summarized more than (.+) distinct pages$` | [Simulator](../sim/behaviour/gherkin/pacing.rs) |
| Then | `^(\w+) summarized the subscriptions of one window on more than one page$` | [Simulator](../sim/behaviour/gherkin/pacing.rs) |
| Then | `^a window of (\w+)'s summaries moved$` | [Simulator](../sim/behaviour/gherkin/pacing.rs) |
| Then | `^no datagram of envelopes was sent before a pushed message queued ahead of it$` | [Simulator](../sim/behaviour/gherkin/pacing.rs) |
| When | `^(.+) milliseconds? pass(?:es)?$` | [Simulator](../sim/behaviour/gherkin/pacing.rs) |
| When | `^(\w+)'s node ticks$` | [Simulator](../sim/behaviour/gherkin/pacing.rs) |
| When | `^(\w+)'s responses to (\w+) leave (?:her\|his\|its) queue(?: (.+) times)?$` | [Simulator](../sim/behaviour/gherkin/pacing.rs) |
| Then | `^(\w+) (keeps\|keeps no) pacing state for (\w+)$` | [Simulator](../sim/behaviour/gherkin/pacing.rs) |

A count or duration is a whole number, a limit of the sync schedule by its
name in the code (`MAX_SYNC_RESPONSE`, `MAX_IN_TRANSIT`, `PAGE_RANGES`,
`PAGE_SUBSCRIPTIONS`, `PAGES_PER_SYNC`, `IN_TRANSIT_MS`,
`SEND_TIMEOUT_MS`), or these joined by `×`, `÷`, `+` and `-`.
`stay connected` runs both nodes as a daemon's driver does: per-peer send
queues, a round in each direction every two seconds, each send ending once
the receiver has read it or at the send timeout if it reads nothing, and
responses continued as a queue drains. Frames queued before the
connection are dropped. The `Then` steps after it read what
crossed the connection. `responses leave` tells the node its queue for the
peer drained, dropping what earlier drains queued. See
[sync pacing](sim/sync/pacing.feature) and
[large entries](sim/sync/pacing-large-entries.feature).

## Send and read chat in channels or direct conversations

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given, When | `^(\w+) sends "([^"]+)" in the channel$` | [Relay](../iroh.rs) |
| Then | `^(.+) reads? these messages in the (group\|direct) channel:$` | [Relay](../iroh.rs) |
| When | `^(\w+) sends "([^"]+)" directly to (\w+)$` | [Relay](../iroh.rs) |
| Then | `^the replica for (\w+) has no copy of the direct channel$` | [Relay](../iroh.rs) |
| Then | `^(\w+) reads "([^"]*)" in "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin.rs) |
| Given, When | `^(\w+) sends "([^"]+)"(?: as a reply to "([^"]+)"\| to thread (\d+))?(?: with a mention of (\w+))?(?: (\d+) minutes after admission)?$` | [Simulator](../sim/behaviour/gherkin.rs) |
| Given, When | `^(\w+) sends "([^"]+)" in (channel\|sub-channel) "([^"]+)"(?: as a reply to "([^"]+)")?(?: with a mention of (\w+))?$` | [Simulator](../sim/behaviour/gherkin.rs) |
| Given | `these participants send messages:` | [Simulator](../sim/behaviour/gherkin.rs) |
| Given, When | `^(\w+) sends these messages(?: to thread (\d+))?:$` | [Simulator](../sim/behaviour/gherkin.rs) |
| Given, When | `^(\w+) sends these messages as one batch:$` | [Simulator](../sim/behaviour/gherkin.rs) |
| Then | `^the messages of (\w+)'s batch share one run signature:$` | [Simulator](../sim/behaviour/gherkin.rs) |
| Then | `^the messages of (\w+)'s batch are each signed alone:$` | [Simulator](../sim/behaviour/gherkin.rs) |
| Then | `^(.+) reads? (no messages\|these messages(?: in order)?)(?: in ((?:sub-)?channel\|the direct channel)(?: "([^"]+)")?)?(?::(?: (.+))?)?$` | [Simulator](../sim/behaviour/gherkin.rs) |
| When | `^(\w+) tries to send "([^"]+)"(?: as a reply to "([^"]+)")?$` | [Simulator](../sim/behaviour/gherkin.rs) |
| Then | `^the node rejects the send request because (there is no usable key\|signing is on hold)$` | [Simulator](../sim/behaviour/gherkin.rs) |
| Then | `the node rejects the reply because the chain reached its limit` | [Simulator](../sim/behaviour/gherkin.rs) |
| Given | `^(\w+) accepts (\d+) messages immediately and (\d+) per second from each owner$` | [Simulator](../sim/behaviour/gherkin.rs) |
| Then | `^(\w+) reads (\d+) messages$` | [Simulator](../sim/behaviour/gherkin.rs) |
| When | `^(\w+) tries to open a direct channel with (\w+)$` | [Simulator](../sim/behaviour/gherkin/delivery.rs) |
| Then | `the node opens the direct channel` | [Simulator](../sim/behaviour/gherkin/delivery.rs) |
| When | `^(\w+) sends "(.*?)" directly to (\w+)(?: with a reference to (\w+))?$` | [Simulator](../sim/behaviour/gherkin/delivery.rs) |
| Then | `^(\w+)'s copy of "([^"]+)" refers to (nobody\|.+)$` | [Simulator](../sim/behaviour/gherkin/references.rs) |
| Then | `^the replica for (\w+) has no copy of the direct channel$` | [Simulator](../sim/behaviour/gherkin/delivery.rs) |
| When | `^(\w+) forwards "([^"]+)"(?: from channel "([^"]+)")? with the comment "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/delivery.rs) |
| Then | `^(\w+) reads the forward "([^"]+)" for "([^"]+)" from channel "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/delivery.rs) |
| Then | `^(\w+) cannot open "([^"]+)" in channel "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/delivery.rs) |
| Given | `^Alice and Ben exchange "([^"]+)" and "([^"]+)" in a direct channel$` | [Simulator](../sim/behaviour/gherkin/direct_recovery.rs) |
| When | `^Alice sends "([^"]+)" with the recovered key$` | [Simulator](../sim/behaviour/gherkin/direct_recovery.rs) |
| Given | `^the delegate sends "([^"]+)" before recovery$` | [Simulator](../sim/behaviour/gherkin/recovery.rs) |

## Read addressed entries, threads, and cursor state

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given, When | `^(.+) records? the unread count$` | [Simulator](../sim/behaviour/gherkin/activity.rs) |
| Then | `^the unread count (?:stays the same\|increases by (\d+)) for (.+)$` | [Simulator](../sim/behaviour/gherkin/activity.rs) |
| When | `^(\w+) marks all entries as read$` | [Simulator](../sim/behaviour/gherkin/activity.rs) |
| Then | `^(\w+) has no unread entries$` | [Simulator](../sim/behaviour/gherkin/activity.rs) |
| When | `^(\w+) marks "([^"]+)" as unread$` | [Simulator](../sim/behaviour/gherkin/activity.rs) |
| Then | `^the read cursor for (\w+) is just before "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/activity.rs) |
| Then | `^(\w+) reads these messages after the cursor in order:(?: (.+))?$` | [Simulator](../sim/behaviour/gherkin/activity.rs) |
| Then | `the node does not move the read cursor for a message in a different channel` | [Simulator](../sim/behaviour/gherkin/activity.rs) |
| Then | `^(\w+) receives an addressed sub-channel notice for "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/subchannels.rs) |
| Then | `^the addressed read for (\w+) in sub-channel "([^"]+)" returns (no messages\|"[^"]+"(?:, "[^"]+")*)$` | [Simulator](../sim/behaviour/gherkin/subchannels.rs) |
| Given | `^"([^"]+)" is the root of thread (\d+)$` | [Simulator](../sim/behaviour/gherkin/threads.rs) |
| Then | `^the addressed read for (\w+) returns (no messages\|these messages(?: in order)?:\|"[^"]+"(?:, "[^"]+")*(?: in order)?)$` | [Simulator](../sim/behaviour/gherkin/threads.rs) |
| When | `^(\w+) (starts watching\|stops watching\|restores the default watch for) (?:the thread at "([^"]+)"\|thread (\d+))$` | [Simulator](../sim/behaviour/gherkin/threads.rs) |
| Then | `^the watch for (\w+) at "([^"]+)" has root "([^"]+)" and uses (an explicit watch\|the default watch)$` | [Simulator](../sim/behaviour/gherkin/threads.rs) |
| Then | `^(\w+) (does not read\|sees a placeholder for) "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/threads.rs) |
| Then | `^the thread for (\w+) at "([^"]+)" keeps its root and one reply$` | [Simulator](../sim/behaviour/gherkin/threads.rs) |

## Edit, retract, and moderate entries

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `^(\w+) asks the node to (retract\|hide) "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin.rs) |
| Then | `^the node (rejects the retraction request(?: because there is no usable key)?\|reports moderation\|reports a self retraction)$` | [Simulator](../sim/behaviour/gherkin.rs) |
| When | `these participants make retraction requests and get these results:` | [Simulator](../sim/behaviour/gherkin.rs) |
| When | `^(\w+) changes the text of "([^"]+)" to "([^"]*)"$` | [Simulator](../sim/behaviour/gherkin.rs) |
| Then | `^the node (?:accepts the edit\|rejects the edit because (of the retraction\|only the author can edit\|the channel policy disables edits))$` | [Simulator](../sim/behaviour/gherkin.rs) |
| When | `^(\w+) (enables\|disables\|tries to disable) (edits\|operator retraction)$` | [Simulator](../sim/behaviour/gherkin.rs) |
| Then | `^(\w+) receives a moderation notice from (\w+) for "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/notices.rs) |
| Then | `^the node for (\w+) keeps a pending notice for (\w+) about "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/notices.rs) |
| When | `^(\w+) processes pending notices$` | [Simulator](../sim/behaviour/gherkin/notices.rs) |
| Given | `^(\w+) reads "([^"]+)" and records the stream position(?: in sub-channel "([^"]+)")?$` | [Simulator](../sim/behaviour/gherkin/notices.rs) |
| Then | `^(\w+) reads a (hidden\|shown) retraction update for "([^"]+)"(?: in sub-channel "([^"]+)")?$` | [Simulator](../sim/behaviour/gherkin/notices.rs) |

## Publish cards, reactions, and task updates

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `^(\w+) publishes a card named "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/activity.rs) |
| When | `^(.+) (adds?\|removes?) the reaction "([^"]+)" (?:to\|from) "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/activity.rs) |
| Given | `^Activity for (\w+) shows (no entries)$` | [Simulator](../sim/behaviour/gherkin/activity.rs) |
| Then | `^Activity for (\w+) shows (no entries\|these entries(?: in order)?:)$` | [Simulator](../sim/behaviour/gherkin/activity.rs) |
| Then | `^Activity for (\w+) groups the "([^"]+)" reactions? from (.+) on "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/activity.rs) |
| When | `^(\w+) assigns "([^"]+)" to (\w+)$` | [Simulator](../sim/behaviour/gherkin/activity.rs) |
| When | `^(\w+) (updates\|completes) "([^"]+)" with "([^"]+)" at (\d+) seconds? after setup$` | [Simulator](../sim/behaviour/gherkin/activity.rs) |
| Then | `^Activity for (\w+) shows these updates for "([^"]+)":$` | [Simulator](../sim/behaviour/gherkin/activity.rs) |

## Create sub-channels and manage follows or forge settings

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^(\w+) creates the sub-channel "([^"]+)"(?: under "([^"]+)")?$` | [Simulator](../sim/behaviour/gherkin/subchannels.rs) |
| When | `these participants request forge links with these results:` | [Simulator](../sim/behaviour/gherkin/subchannels.rs) |
| When | `^(\w+) removes the forge link from the (channel\|sub-channel "[^"]+")$` | [Simulator](../sim/behaviour/gherkin/subchannels.rs) |
| Then | `^(\w+) reads these forge settings:$` | [Simulator](../sim/behaviour/gherkin/subchannels.rs) |
| Given, When | `^(\w+) subscribes to "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/subchannels.rs) |

## Publish and read channel guides

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given, When | `^(\w+) publishes the channel guide "([^"]+)"(?: over "([^"]+)")?$` | [Simulator](../sim/behaviour/gherkin/guides.rs) |
| When | `^(\w+) tries to publish the channel guide "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/guides.rs) |
| When | `^(\w+) tries to replace the stale guide "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/guides.rs) |
| When | `^(\w+) clears the channel guide$` | [Simulator](../sim/behaviour/gherkin/guides.rs) |
| Then | `^(\w+) reads the channel guide "([^"]*)" signed by (\w+)$` | [Simulator](../sim/behaviour/gherkin/guides.rs) |
| Then | `^(\w+(?:, \w+)* and \w+) hold both revisions and read the guide with the lower revision ID of "([^"]+)" and "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/guides.rs) |
| Then | `^(\w+) cannot read the channel guide after revocation$` | [Simulator](../sim/behaviour/gherkin/guides.rs) |

## Acquire and renew leases, and resolve votes

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^(\w+) opens the (quorum )?lease contract "([^"]+)" with a lease of (\d+) milliseconds$` | [Simulator](../sim/behaviour/gherkin/leases.rs) |
| When | `^(\w+) requests a (quorum )?lease from "([^"]+)" (with\|without) automatic renewal$` | [Simulator](../sim/behaviour/gherkin/leases.rs) |
| When | `^(\w+) processes leases at (\d+) milliseconds after setup$` | [Simulator](../sim/behaviour/gherkin/leases.rs) |
| Then | `^(\w+) sees (\w+) hold the (quorum )?lease from "([^"]+)" until (\d+) milliseconds after setup$` | [Simulator](../sim/behaviour/gherkin/leases.rs) |
| When | `^(\w+) opens the vote "([^"]+)" for writers with a two-thirds threshold and a (\d+) millisecond deadline$` | [Simulator](../sim/behaviour/gherkin/quorum.rs) |
| When | `^(\w+) votes (yes\|no) on "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/quorum.rs) |
| When | `^the replicas process quorum decisions at (\d+) milliseconds after setup$` | [Simulator](../sim/behaviour/gherkin/quorum.rs) |
| Then | `^(.+) (?:sees\|see) that "([^"]+)" (is open with (\d+) yes votes?\|is rejected\|is approved)$` | [Simulator](../sim/behaviour/gherkin/quorum.rs) |

## Cut over to successors and negotiate support

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `^(\w+) certifies and applies a cutover for (\w+) through "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/cutover.rs) |
| Then | `the node directs the sender to the successor channel` | [Simulator](../sim/behaviour/gherkin/cutover.rs) |
| When | `^(\w+) starts the successor channel$` | [Simulator](../sim/behaviour/gherkin/cutover.rs) |
| When | `^(.+) follows? the successor channel$` | [Simulator](../sim/behaviour/gherkin/cutover.rs) |
| Given | `the source channel has a replica without Hybrid support` | [Simulator](../sim/behaviour/gherkin/cutover.rs) |
| When | `the owners start the Hybrid successor` | [Simulator](../sim/behaviour/gherkin/cutover.rs) |
| Then | `the older replica reports that the successor requires Hybrid` | [Simulator](../sim/behaviour/gherkin/cutover.rs) |
| When | `^the creator sends "([^"]+)" in the Hybrid successor$` | [Simulator](../sim/behaviour/gherkin/cutover.rs) |
| Then | `the upgraded replica learns the cutover to the Hybrid successor` | [Simulator](../sim/behaviour/gherkin/cutover.rs) |
| When | `the upgraded replica follows the Hybrid successor` | [Simulator](../sim/behaviour/gherkin/cutover.rs) |
| Then | `^the upgraded replica reads "([^"]+)" in the Hybrid successor$` | [Simulator](../sim/behaviour/gherkin/cutover.rs) |
| When | `Alice and Ben certify and apply the direct channel cutover` | [Simulator](../sim/behaviour/gherkin/direct_recovery.rs) |
| When | `^Ben tries to send "([^"]+)" in the direct source$` | [Simulator](../sim/behaviour/gherkin/direct_recovery.rs) |
| When | `^Ben sends "([^"]+)" in the direct successor$` | [Simulator](../sim/behaviour/gherkin/direct_recovery.rs) |
| When | `the recovered device starts the successor channel` | [Simulator](../sim/behaviour/gherkin/recovery.rs) |
| When | `^(\w+) sets the cutover boundary(?: known to (.+))?$` | [Simulator](../sim/behaviour/gherkin/resend.rs) |
| When | `^(\w+) applies the cutover on all replicas$` | [Simulator](../sim/behaviour/gherkin/resend.rs) |

## Recover or fetch history, and inspect retained entries

| Keyword | Step or matcher | Binding |
|---|---|---|
| Then | `^the (?:mailbox\|replica for (\w+)) (?:holds (the header and body\|only the header) of\|does not hold\|cannot export) "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin.rs) |
| Then | `the replicas hold these parts of the messages:` | [Simulator](../sim/behaviour/gherkin.rs) |
| Then | `^(Alice and Ben\|Alice\|Ben) reads? (no messages\|these messages in order) in the direct (source\|successor)(?: with her (original\|recovered) key)?:?$` | [Simulator](../sim/behaviour/gherkin/direct_recovery.rs) |
| When | `Ben delivers the source history keys to Alice's recovered key` | [Simulator](../sim/behaviour/gherkin/direct_recovery.rs) |
| Then | `^the replicas for (\w+) and (\w+) have the same valid entries$` | [Simulator](../sim/behaviour/gherkin/membership.rs) |
| Then | `^the replicas for (\w+) and (\w+) have the same tips$` | [Simulator](../sim/behaviour/gherkin/membership.rs) |
| Then | `^the recovered device holds the encrypted body of "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/recovery.rs) |
| When | `the observer delivers the source history keys` | [Simulator](../sim/behaviour/gherkin/recovery.rs) |
| When | `the recovered device records the source deletion` | [Simulator](../sim/behaviour/gherkin/recovery.rs) |
| Then | `the recovered device refuses the manifest and all archive parts for the deleted source` | [Simulator](../sim/behaviour/gherkin/recovery.rs) |
| When | `^the recovered device records the source deletion (before\|after) the delivery arrives$` | [Simulator](../sim/behaviour/gherkin/recovery.rs) |
| Then | `^the recovered device refuses history requests for "([^"]+)" in the deleted source$` | [Simulator](../sim/behaviour/gherkin/recovery.rs) |
| Then | `the recovered device holds the signed delivery in the successor` | [Simulator](../sim/behaviour/gherkin/recovery.rs) |
| When | `the recovered device purges the source` | [Simulator](../sim/behaviour/gherkin/recovery.rs) |
| Then | `the incremental checkpoint keeps only successor entries` | [Simulator](../sim/behaviour/gherkin/recovery.rs) |
| When | `the recovered device restarts from the incremental checkpoint` | [Simulator](../sim/behaviour/gherkin/recovery.rs) |
| When | `^the observer creates a (multipart )?history archive for the recovered key$` | [Simulator](../sim/behaviour/gherkin/recovery.rs) |
| When | `^the recovered device imports the (history archive\|archive manifest)$` | [Simulator](../sim/behaviour/gherkin/recovery.rs) |
| When | `^the recovered device imports the (first archive part\|remaining archive parts)$` | [Simulator](../sim/behaviour/gherkin/recovery.rs) |
| Then | `^the archive import (is incomplete and adds entries\|is incomplete and adds no entries\|is complete)$` | [Simulator](../sim/behaviour/gherkin/recovery.rs) |
| Then | `^the recovered device reads (?:no messages\|"([^"]+)") in the source history$` | [Simulator](../sim/behaviour/gherkin/recovery.rs) |
| Given | `^(\w+) keeps history from (\d+) seconds after setup$` | [Simulator](../sim/behaviour/gherkin/retention.rs) |
| When | `^(\w+) requests "([^"]+)" from (\w+)$` | [Simulator](../sim/behaviour/gherkin/retention.rs) |
| Then | `^(\w+) reads "([^"]+)" from the history request$` | [Simulator](../sim/behaviour/gherkin/retention.rs) |
| Then | `^the replica for (\w+) retains "([^"]+)" without its body$` | [Simulator](../sim/behaviour/gherkin/retention.rs) |

## Resend pending entries and recover attachments

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `^(\w+) sends "([^"]+)" with the file "([^"]+)" that contains "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/resend.rs) |
| Then | `^only "([^"]+)" is pending for (\w+) to resend$` | [Simulator](../sim/behaviour/gherkin/resend.rs) |
| When | `^(\w+) resends "([^"]+)" and retries the request$` | [Simulator](../sim/behaviour/gherkin/resend.rs) |
| Then | `^(\w+) reads one copy of the resent "([^"]+)" in the successor$` | [Simulator](../sim/behaviour/gherkin/resend.rs) |
| Then | `^(\w+) opens "([^"]+)" from the resent "([^"]+)" and reads "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/resend.rs) |

## Restore journals and release signing holds

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^(\w+) saves a copy of the journal$` | [Simulator](../sim/behaviour/gherkin/signing_hold.rs) |
| When | `^(\w+) restarts from the older journal$` | [Simulator](../sim/behaviour/gherkin/signing_hold.rs) |
| When | `^(\w+) releases the signing hold$` | [Simulator](../sim/behaviour/gherkin/signing_hold.rs) |

## Advertise introduction capabilities

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `^(\w+) advertises introductions to (\w+)$` | [Simulator](../sim/behaviour/gherkin/introductions.rs) |
| Then | `these advertisements arrive in order:` (Sender, Capability version) | [Simulator](../sim/behaviour/gherkin/introductions.rs) |
