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
| Given | `^(.+) uses? the relay$` | [Relay](../iroh.rs#L235) |
| Given | `^(.+) knows? (\w+)'s relay address$` | [Relay](../iroh.rs#L251) |
| Given, When | `^the replicas synchronize(?: at (\d+) seconds? after setup)?$` | [Simulator](../sim/behaviour/gherkin.rs#L285) |
| When | `^(.+) loses? contact with the other replicas$` | [Simulator](../sim/behaviour/gherkin.rs#L295) |
| When | `the network reconnects` | [Simulator](../sim/behaviour/gherkin.rs#L315) |
| When | `the upgrade replicas synchronize` | [Simulator](../sim/behaviour/gherkin/cutover.rs#L103) |
| When | `the older replica restarts with Hybrid support` | [Simulator](../sim/behaviour/gherkin/cutover.rs#L132) |
| When | `^(\w+) goes offline$` | [Simulator](../sim/behaviour/gherkin/delivery.rs#L60) |
| When | `^(\w+) comes online$` | [Simulator](../sim/behaviour/gherkin/delivery.rs#L71) |
| When | `^(\w+) restarts from the (journal\|checkpoint)$` | [Simulator](../sim/behaviour/gherkin/delivery.rs#L83) |
| When | `the direct replicas synchronize` | [Simulator](../sim/behaviour/gherkin/direct_recovery.rs#L97) |
| When | `the recovery replicas synchronize` | [Simulator](../sim/behaviour/gherkin/recovery.rs#L94) |
| When | `the recovered device restarts from its journal` | [Simulator](../sim/behaviour/gherkin/recovery.rs#L212) |

## Create channels, follow them, and check replica scope

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^(\w+) creates a channel with (\w+) as an observer$` | [Relay](../iroh.rs#L259) |
| When | `^(.+) follows? the channel$` | [Relay](../iroh.rs#L324) |
| Then | `^the replicas for (.+) have no channels$` | [Relay](../iroh.rs#L496) |
| Given | `^(\w+) creates a channel(?: with a reply limit of (\d+))?$` | [Simulator](../sim/behaviour/gherkin.rs#L101) |
| Given | `^(\w+) authorizes the mailbox$` | [Simulator](../sim/behaviour/gherkin.rs#L241) |
| Given, When | `^(\w+) creates a private channel "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/delivery.rs#L108) |
| Given | `^(\w+) creates a channel with (\w+ as a permanent observer\|\w+(?:, \w+)* and \w+ as permanent observers)$` | [Simulator](../sim/behaviour/gherkin/membership.rs#L124) |
| Given | `^(\w+)'s agent (\w+) creates a channel$` | [Simulator](../sim/behaviour/gherkin/membership.rs#L275) |
| When | `^(\w+) follows the channel without a grant$` | [Simulator](../sim/behaviour/gherkin/membership.rs#L298) |
| Then | `^the replica for (\w+) holds no channel entries$` | [Simulator](../sim/behaviour/gherkin/membership.rs#L305) |
| When | `the recovered device follows the source channel` | [Simulator](../sim/behaviour/gherkin/recovery.rs#L88) |

## Admit participants, manage roles, and deliver keys

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^(\w+) admits (\w+) as a writer with access to new messages$` | [Relay](../iroh.rs#L301) |
| Given | `these participants join the channel:` | [Simulator](../sim/behaviour/gherkin.rs#L121) |
| Given, When | `^(.+) joins? as (?:an? )?(reader\|writer\|operator\|admin)s?( with access to new messages)?$` | [Simulator](../sim/behaviour/gherkin.rs#L130) |
| Then | `^the node rejects the (send request\|revocation\|policy change) because of the role$` | [Simulator](../sim/behaviour/gherkin.rs#L502) |
| Then | `the node cannot confirm the recipient's key` | [Simulator](../sim/behaviour/gherkin/delivery.rs#L11) |
| Given | `^(\w+) admits (\w+) as (?:an? )?(reader\|writer\|operator\|admin)$` | [Simulator](../sim/behaviour/gherkin/membership.rs#L3) |
| When | `^(\w+) gives (\w+) (the writer role with )?access to the full history$` | [Simulator](../sim/behaviour/gherkin/membership.rs#L18) |
| Given | `^(\w+) adds (\w+) as a helper$` | [Simulator](../sim/behaviour/gherkin/membership.rs#L32) |
| Then | `^the replicas for (.+) show (\w+) as a helper of (\w+)$` | [Simulator](../sim/behaviour/gherkin/membership.rs#L46) |
| When | `^(\w+) requests these grants for helper (\w+) with these results:$` | [Simulator](../sim/behaviour/gherkin/membership.rs#L69) |
| When | `^(\w+) (revokes\|asks the node to revoke\|tries to revoke) the access of (\w+)$` | [Simulator](../sim/behaviour/gherkin/membership.rs#L154) |
| When | `^(\w+) leaves the channel$` | [Simulator](../sim/behaviour/gherkin/membership.rs#L172) |
| Then | `^the (?:replica for (\w+) shows\|replicas for (\w+(?:, \w+)* and \w+) show) (\w+(?:(?:, \| and )\w+)*) as (a member\|members\|removed\|a permanent reader)$` | [Simulator](../sim/behaviour/gherkin/membership.rs#L184) |
| Then | `the node rejects the send request because there is no usable key` | [Simulator](../sim/behaviour/gherkin/membership.rs#L231) |
| When | `^(\w+) checks for expiry of (\w+) (?:(\d+) minutes after admission\|(\d+) seconds? after the default lifetime)$` | [Simulator](../sim/behaviour/gherkin/membership.rs#L239) |
| When | `^(\w+) renews (\w+) (\d+) minutes after admission$` | [Simulator](../sim/behaviour/gherkin/membership.rs#L254) |
| Then | `^the replica for (\w+) shows (\w+) as an agent of (\w+)$` | [Simulator](../sim/behaviour/gherkin/membership.rs#L287) |
| When | `^(\w+) demotes (\w+) to a reader$` | [Simulator](../sim/behaviour/gherkin/membership.rs#L311) |
| Given | `^(\w+) is the backup admin for (\w+)$` | [Simulator](../sim/behaviour/gherkin/membership.rs#L334) |
| When | `^(\w+) processes the key change at (\d+) milliseconds after setup$` | [Simulator](../sim/behaviour/gherkin/membership.rs#L345) |

## Delegate, recover, and share owner authority

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^(\w+) holds a recovered owner key$` | [Relay](../iroh.rs#L385) |
| Given | `^(\w+) pins the original enrollment of that owner$` | [Relay](../iroh.rs#L428) |
| Given | `^(\w+) shares the owner key history with (\w+)$` | [Relay](../iroh.rs#L442) |
| Then | `^(\w+) sees the original owner key$` | [Relay](../iroh.rs#L458) |
| When | `^(\w+) watches the owner's history at (\w+)'s endpoint$` | [Relay](../iroh.rs#L465) |
| Then | `^(\w+) learns the recovered owner key$` | [Relay](../iroh.rs#L477) |
| Given | `^(\w+) gives (\w+) authority to act as an agent$` | [Simulator](../sim/behaviour/gherkin.rs#L148) |
| Given, When | `^(\w+) transfers the seat to (\w+)$` | [Simulator](../sim/behaviour/gherkin.rs#L153) |
| When | `^(\w+) tries to transfer the seat to (\w+)$` | [Simulator](../sim/behaviour/gherkin.rs#L160) |
| Then | `^the node refuses the transfer because (the arbiter has a live contract\|the active vote needs its signer)$` | [Simulator](../sim/behaviour/gherkin.rs#L166) |
| When | `Alice recovers to a new owner key` | [Simulator](../sim/behaviour/gherkin/direct_recovery.rs#L30) |
| Given | `^a device holds the recovered key for a certified cutover (with\|without) pinned owner history$` | [Simulator](../sim/behaviour/gherkin/recovery.rs#L64) |
| Given | `a delegate belongs to a channel under the original owner key` | [Simulator](../sim/behaviour/gherkin/recovery.rs#L250) |
| When | `the owner recovers to a new key` | [Simulator](../sim/behaviour/gherkin/recovery.rs#L308) |
| When | `the admin tries to admit another delegate of the retired key` | [Simulator](../sim/behaviour/gherkin/recovery.rs#L316) |
| Then | `the node rejects the grant because the signing key is retired` | [Simulator](../sim/behaviour/gherkin/recovery.rs#L337) |
| Then | `^the admin still reads "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/recovery.rs#L345) |

## Check group lifecycle authority

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^the lifecycle statement (deletes the group\|archives the group at genesis\|archives the group as held by \w+)(?: keeping ("[^"]+"\|the \w+ grant to \w+) for ancestry only\|( using heads only))?$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs#L27) |
| Given | `^the replica(?: for (\w+))? pins (\w+)'s owner enrollment with (\w+) as recovery signer$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs#L131) |
| Given | `^the replica(?: for (\w+))? learns that (\w+) (rotated\|recovered) owner signing authority to (\w+)( from enrollment)?$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs#L157) |
| When | `^(\w+) approves the lifecycle statement as (the creating owner\|observer \w+)(?: under (the owner enrollment\|the latest owner history\|the seat transfer to \w+))?$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs#L199) |
| Given | `^(\w+) and (\w+) endorse (matching\|conflicting) lifecycle evidence for (\w+)'s seat$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs#L246) |
| When | `^(\w+) checks the lifecycle approvals(?: for the group named "([^"]+)")?$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs#L293) |
| Then | `^the lifecycle authority check (accepts the approvals\|refuses the signer\|requires every approval\|refuses a different statement\|requires the detached transfer\|needs the accepted rotation\|refuses the rotation\|refuses an unrequired observer approval)$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs#L311) |

## Check carried lifecycle proofs against known authority

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `^the parties package the portable lifecycle proof( with owner history)?(?: as "([^"]+)")?$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs#L345) |
| When | `^(\w+\|the mailbox\|a new replica) checks the portable lifecycle proof(?: "([^"]+)")?$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs#L390) |
| Then | `^the receipt check (succeeds\|refuses the signer\|finds conflicting owner pins\|refuses the held rotation\|refuses the held archive history\|requires a known group)$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs#L423) |
| When | `^(\w+) learns of a competing rotation from (\w+) to (\w+)$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs#L447) |
| Then | `^the replica for (\w+) knows (\w+)'s log has forked$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs#L491) |

## Record lifecycle decisions and authority evidence

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `^(\w+) records received lifecycle evidence$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs#L377) |
| When | `^(\w+) prepares receipt of "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs#L499) |
| When | `the prepared receipt is replayed after commit` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs#L513) |
| Then | `the retry prepares no new receipt record` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs#L525) |
| Then | `^the replica for (\w+) (holds no selected lifecycle proof\|selects "([^"]+)"\|awaits history for "([^"]+)"\|holds no pending archive)$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs#L530) |
| Then | `^the replica for (\w+) selects the lower archive commitment of "([^"]+)" and "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs#L551) |
| Given | `the earlier detached lifecycle transfers are set aside` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs#L575) |

## Read archived history and recover excluded entries

| Keyword | Step or matcher | Binding |
|---|---|---|
| Then | `^(\w+) cannot look up or transfer the archived group's entry "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs#L868) |
| Then | `^(\w+) can recover the excluded entry "([^"]+)" with file contents "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs#L884) |
| Then | `^(\w+) cannot recover the excluded entry "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs#L906) |
| Then | `^(\w+) can use "([^"]+)" only as an archive dependency( under the signed boundary)?$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs#L921) |

## Block deleted history and cancel pending transfers

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `^(\w+) saves single and multipart history archives$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs#L760) |
| When | `^(\w+) queues an answer to (\w+)'s fetch for "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs#L781) |
| Then | `the queued history answer cannot be sent` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs#L813) |
| Then | `^(\w+) cannot access the deleted group's history for "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs#L825) |

## Close channel operations and preserve verified succession

| Keyword | Step or matcher | Binding |
|---|---|---|
| Then | `^the node (accepts the send\|refuses the send because the group is (archived\|deleted))$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs#L580) |
| Then | `^(\w+) cannot perform these channel operations because the group is (archived\|deleted):$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs#L601) |
| When | `^(\w+) commits a vote lock for the drafted cutover$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs#L672) |
| Then | `^(\w+)'s offline authority refuses a cutover vote since the group is (archived\|deleted)$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs#L686) |
| When | `^(\w+) receives the certified cutover(?: (with a mismatched history boundary))?$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs#L706) |
| Then | `^the certified cutover is (applied\|retained\|unavailable\|refused for mismatched history) on (\w+)'s replica$` | [Simulator](../sim/behaviour/gherkin/lifecycle.rs#L733) |

## Preview and verify archive boundaries

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `^(\w+) previews an archive of the (group\|direct channel)$` | [Simulator](../sim/behaviour/gherkin/archive.rs#L54) |
| Then | `the archive preview is complete` | [Simulator](../sim/behaviour/gherkin/archive.rs#L67) |
| Then | `^the archive preview excludes (\d+) held entr(?:y\|ies) and reports these ranges:$` | [Simulator](../sim/behaviour/gherkin/archive.rs#L77) |
| Then | `the partial archive preview requires explicit acceptance` | [Simulator](../sim/behaviour/gherkin/archive.rs#L104) |
| Then | `the archive preview has these heads:` | [Simulator](../sim/behaviour/gherkin/archive.rs#L130) |
| When | `an archive statement commits to these heads:` | [Simulator](../sim/behaviour/gherkin/archive.rs#L136) |
| When | `^the caller accepts the (partial\|complete) archive preview$` | [Simulator](../sim/behaviour/gherkin/archive.rs#L143) |
| When | `^(\w+) checks the archive statement against (its original\|the latest) boundary$` | [Simulator](../sim/behaviour/gherkin/archive.rs#L152) |
| Then | `^the archive check (accepts the exact boundary\|needs more history\|refuses a different commitment\|refuses a different branch\|refuses a cut with a dependency outside it)$` | [Simulator](../sim/behaviour/gherkin/archive.rs#L168) |
| Then | `^archive preview (needs the genesis\|requires a group)$` | [Simulator](../sim/behaviour/gherkin/archive.rs#L186) |
| Then | `^the archive preview reports the missing (announcement\|guide) "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/archive.rs#L217) |

## Deliver selected envelopes to replicas

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `^(\w+) (receives\|replays) only "([^"]+)" from (\w+)( without optional causal parents)?$` | [Simulator](../sim/behaviour/gherkin/archive.rs#L20) |
| When | `^(\w+) receives a different signed entry at the position of "([^"]+)" from (\w+)$` | [Simulator](../sim/behaviour/gherkin/archive.rs#L198) |

## Send and read chat in channels or direct conversations

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given, When | `^(\w+) sends "([^"]+)" in the channel$` | [Relay](../iroh.rs#L282) |
| Then | `^(.+) reads? these messages:$` | [Relay](../iroh.rs#L331) |
| When | `^(\w+) sends "([^"]+)" directly to (\w+)$` | [Relay](../iroh.rs#L346) |
| Then | `^(\w+) reads "([^"]+)" in the direct channel$` | [Relay](../iroh.rs#L372) |
| Then | `^the replica for (\w+) has no copy of the direct channel$` | [Relay](../iroh.rs#L379) |
| Then | `^(\w+) reads "([^"]*)" in "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin.rs#L326) |
| Given, When | `^(\w+) sends "([^"]+)"(?: as a reply to "([^"]+)"\| to thread (\d+))?(?: with a mention of (\w+))?(?: (\d+) minutes after admission)?$` | [Simulator](../sim/behaviour/gherkin.rs#L372) |
| Given, When | `^(\w+) sends "([^"]+)" in (channel\|sub-channel) "([^"]+)"(?: as a reply to "([^"]+)")?(?: with a mention of (\w+))?$` | [Simulator](../sim/behaviour/gherkin.rs#L404) |
| Given | `these participants send messages:` | [Simulator](../sim/behaviour/gherkin.rs#L432) |
| Given, When | `^(\w+) sends these messages(?: to thread (\d+))?:$` | [Simulator](../sim/behaviour/gherkin.rs#L440) |
| Then | `^(.+) reads? (no messages\|these messages(?: in order)?)(?: in (channel\|sub-channel) "([^"]+)")?(?::(?: (.+))?)?$` | [Simulator](../sim/behaviour/gherkin.rs#L468) |
| When | `^(\w+) tries to send "([^"]+)"(?: as a reply to "([^"]+)")?$` | [Simulator](../sim/behaviour/gherkin.rs#L528) |
| Then | `the node rejects the reply because the chain reached its limit` | [Simulator](../sim/behaviour/gherkin.rs#L540) |
| Given | `^(\w+) accepts (\d+) messages immediately and (\d+) per second from each owner$` | [Simulator](../sim/behaviour/gherkin.rs#L548) |
| Then | `^(\w+) reads (\d+) messages$` | [Simulator](../sim/behaviour/gherkin.rs#L560) |
| When | `^(\w+) tries to open a direct channel with (\w+)$` | [Simulator](../sim/behaviour/gherkin/delivery.rs#L3) |
| Then | `the node opens the direct channel` | [Simulator](../sim/behaviour/gherkin/delivery.rs#L16) |
| When | `^(\w+) sends "(.*?)" directly to (\w+)$` | [Simulator](../sim/behaviour/gherkin/delivery.rs#L22) |
| Then | `^(.+) reads? these direct messages:$` | [Simulator](../sim/behaviour/gherkin/delivery.rs#L42) |
| Then | `^the replica for (\w+) has no copy of the direct channel$` | [Simulator](../sim/behaviour/gherkin/delivery.rs#L52) |
| When | `^(\w+) forwards "([^"]+)"(?: from channel "([^"]+)")? with the comment "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/delivery.rs#L123) |
| Then | `^(\w+) reads the forward "([^"]+)" for "([^"]+)" from channel "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/delivery.rs#L151) |
| Then | `^(\w+) cannot open "([^"]+)" in channel "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/delivery.rs#L174) |
| Given | `^Alice and Ben exchange "([^"]+)" and "([^"]+)" in a direct channel$` | [Simulator](../sim/behaviour/gherkin/direct_recovery.rs#L17) |
| When | `^Alice sends "([^"]+)" with the recovered key$` | [Simulator](../sim/behaviour/gherkin/direct_recovery.rs#L67) |
| Given | `^the delegate sends "([^"]+)" before recovery$` | [Simulator](../sim/behaviour/gherkin/recovery.rs#L291) |

## Read addressed entries, threads, and cursor state

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given, When | `^(.+) records? the unread count$` | [Simulator](../sim/behaviour/gherkin/activity.rs#L9) |
| Then | `^the unread count (?:stays the same\|increases by (\d+)) for (.+)$` | [Simulator](../sim/behaviour/gherkin/activity.rs#L18) |
| When | `^(\w+) marks all entries as read$` | [Simulator](../sim/behaviour/gherkin/activity.rs#L52) |
| Then | `^(\w+) has no unread entries$` | [Simulator](../sim/behaviour/gherkin/activity.rs#L66) |
| When | `^(\w+) marks "([^"]+)" as unread$` | [Simulator](../sim/behaviour/gherkin/activity.rs#L192) |
| Then | `^the read cursor for (\w+) is just before "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/activity.rs#L204) |
| Then | `^(\w+) reads these messages after the cursor in order:(?: (.+))?$` | [Simulator](../sim/behaviour/gherkin/activity.rs#L216) |
| Then | `the node does not move the read cursor for a message in a different channel` | [Simulator](../sim/behaviour/gherkin/activity.rs#L230) |
| Then | `^(\w+) receives an addressed sub-channel notice for "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/subchannels.rs#L165) |
| Then | `^the addressed read for (\w+) in sub-channel "([^"]+)" returns (no messages\|"[^"]+"(?:, "[^"]+")*)$` | [Simulator](../sim/behaviour/gherkin/subchannels.rs#L188) |
| Given | `^"([^"]+)" is the root of thread (\d+)$` | [Simulator](../sim/behaviour/gherkin/threads.rs#L3) |
| Then | `^the addressed read for (\w+) returns (no messages\|these messages(?: in order)?:\|"[^"]+"(?:, "[^"]+")*(?: in order)?)$` | [Simulator](../sim/behaviour/gherkin/threads.rs#L15) |
| When | `^(\w+) (starts watching\|stops watching\|restores the default watch for) (?:the thread at "([^"]+)"\|thread (\d+))$` | [Simulator](../sim/behaviour/gherkin/threads.rs#L52) |
| Then | `^the watch for (\w+) at "([^"]+)" has root "([^"]+)" and uses (an explicit watch\|the default watch)$` | [Simulator](../sim/behaviour/gherkin/threads.rs#L74) |
| Then | `^(\w+) (does not read\|sees a placeholder for) "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/threads.rs#L91) |
| Then | `^the thread for (\w+) at "([^"]+)" keeps its root and one reply$` | [Simulator](../sim/behaviour/gherkin/threads.rs#L111) |

## Edit, retract, and moderate entries

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `^(\w+) asks the node to (retract\|hide) "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin.rs#L183) |
| Then | `^the node (rejects the retraction request(?: because there is no usable key)?\|reports moderation\|reports a self retraction)$` | [Simulator](../sim/behaviour/gherkin.rs#L189) |
| When | `these participants make retraction requests and get these results:` | [Simulator](../sim/behaviour/gherkin.rs#L229) |
| When | `^(\w+) changes the text of "([^"]+)" to "([^"]*)"$` | [Simulator](../sim/behaviour/gherkin.rs#L320) |
| Then | `^the node (?:accepts the edit\|rejects the edit because (of the retraction\|only the author can edit\|the channel policy disables edits))$` | [Simulator](../sim/behaviour/gherkin.rs#L331) |
| When | `^(\w+) (enables\|disables\|tries to disable) (edits\|operator retraction)$` | [Simulator](../sim/behaviour/gherkin.rs#L348) |
| Then | `^(\w+) receives a moderation notice from (\w+) for "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/notices.rs#L3) |
| Then | `^the node for (\w+) keeps a pending notice for (\w+) about "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/notices.rs#L25) |
| When | `^(\w+) processes pending notices$` | [Simulator](../sim/behaviour/gherkin/notices.rs#L45) |
| Given | `^(\w+) reads "([^"]+)" and records the stream position(?: in sub-channel "([^"]+)")?$` | [Simulator](../sim/behaviour/gherkin/notices.rs#L53) |
| Then | `^(\w+) reads a (hidden\|shown) retraction update for "([^"]+)"(?: in sub-channel "([^"]+)")?$` | [Simulator](../sim/behaviour/gherkin/notices.rs#L73) |

## Publish cards, reactions, and task updates

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `^(\w+) publishes a card named "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/activity.rs#L31) |
| When | `^(.+) (adds?\|removes?) the reaction "([^"]+)" (?:to\|from) "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/activity.rs#L71) |
| Given | `^Activity for (\w+) shows (no entries)$` | [Simulator](../sim/behaviour/gherkin/activity.rs#L90) |
| Then | `^Activity for (\w+) shows (no entries\|these entries(?: in order)?:)$` | [Simulator](../sim/behaviour/gherkin/activity.rs#L91) |
| Then | `^Activity for (\w+) groups the "([^"]+)" reactions? from (.+) on "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/activity.rs#L138) |
| When | `^(\w+) assigns "([^"]+)" to (\w+)$` | [Simulator](../sim/behaviour/gherkin/activity.rs#L235) |
| When | `^(\w+) (updates\|completes) "([^"]+)" with "([^"]+)" at (\d+) seconds? after setup$` | [Simulator](../sim/behaviour/gherkin/activity.rs#L266) |
| Then | `^Activity for (\w+) shows these updates for "([^"]+)":$` | [Simulator](../sim/behaviour/gherkin/activity.rs#L304) |

## Create sub-channels and manage follows or forge settings

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^(\w+) creates the sub-channel "([^"]+)"(?: under "([^"]+)")?$` | [Simulator](../sim/behaviour/gherkin/subchannels.rs#L4) |
| When | `these participants request forge links with these results:` | [Simulator](../sim/behaviour/gherkin/subchannels.rs#L92) |
| When | `^(\w+) removes the forge link from the (channel\|sub-channel "[^"]+")$` | [Simulator](../sim/behaviour/gherkin/subchannels.rs#L121) |
| Then | `^(\w+) reads these forge settings:$` | [Simulator](../sim/behaviour/gherkin/subchannels.rs#L126) |
| Given, When | `^(\w+) subscribes to "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/subchannels.rs#L148) |

## Publish and read channel guides

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given, When | `^(\w+) publishes the channel guide "([^"]+)"(?: over "([^"]+)")?$` | [Simulator](../sim/behaviour/gherkin/guides.rs#L21) |
| When | `^(\w+) tries to publish the channel guide "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/guides.rs#L30) |
| When | `^(\w+) tries to replace the stale guide "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/guides.rs#L38) |
| When | `^(\w+) clears the channel guide$` | [Simulator](../sim/behaviour/gherkin/guides.rs#L47) |
| Then | `^(\w+) reads the channel guide "([^"]*)" signed by (\w+)$` | [Simulator](../sim/behaviour/gherkin/guides.rs#L53) |
| Then | `^(\w+(?:, \w+)* and \w+) hold both revisions and read the guide with the lower revision ID of "([^"]+)" and "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/guides.rs#L58) |
| Then | `^(\w+) cannot read the channel guide after revocation$` | [Simulator](../sim/behaviour/gherkin/guides.rs#L103) |

## Acquire and renew leases, and resolve votes

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^(\w+) opens the (quorum )?lease contract "([^"]+)" with a lease of (\d+) milliseconds$` | [Simulator](../sim/behaviour/gherkin/leases.rs#L6) |
| When | `^(\w+) requests a (quorum )?lease from "([^"]+)" (with\|without) automatic renewal$` | [Simulator](../sim/behaviour/gherkin/leases.rs#L46) |
| When | `^(\w+) processes leases at (\d+) milliseconds after setup$` | [Simulator](../sim/behaviour/gherkin/leases.rs#L86) |
| Then | `^(\w+) sees (\w+) hold the (quorum )?lease from "([^"]+)" until (\d+) milliseconds after setup$` | [Simulator](../sim/behaviour/gherkin/leases.rs#L95) |
| When | `^(\w+) opens the vote "([^"]+)" for writers with a two-thirds threshold and a (\d+) millisecond deadline$` | [Simulator](../sim/behaviour/gherkin/quorum.rs#L4) |
| When | `^(\w+) votes (yes\|no) on "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/quorum.rs#L34) |
| When | `^the replicas process quorum decisions at (\d+) milliseconds after setup$` | [Simulator](../sim/behaviour/gherkin/quorum.rs#L57) |
| Then | `^(.+) (?:sees\|see) that "([^"]+)" (is open with (\d+) yes votes?\|is rejected\|is approved)$` | [Simulator](../sim/behaviour/gherkin/quorum.rs#L66) |

## Cut over to successors and negotiate support

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `^(\w+) certifies and applies a cutover for (\w+) through "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/cutover.rs#L4) |
| Then | `the node directs the sender to the successor channel` | [Simulator](../sim/behaviour/gherkin/cutover.rs#L53) |
| When | `^(\w+) starts the successor channel$` | [Simulator](../sim/behaviour/gherkin/cutover.rs#L64) |
| When | `^(.+) follows? the successor channel$` | [Simulator](../sim/behaviour/gherkin/cutover.rs#L79) |
| Given | `the source channel has a replica without Hybrid support` | [Simulator](../sim/behaviour/gherkin/cutover.rs#L88) |
| When | `the owners start the Hybrid successor` | [Simulator](../sim/behaviour/gherkin/cutover.rs#L97) |
| Then | `the older replica reports that the successor requires Hybrid` | [Simulator](../sim/behaviour/gherkin/cutover.rs#L108) |
| When | `^the creator sends "([^"]+)" in the Hybrid successor$` | [Simulator](../sim/behaviour/gherkin/cutover.rs#L124) |
| Then | `the upgraded replica learns the cutover to the Hybrid successor` | [Simulator](../sim/behaviour/gherkin/cutover.rs#L137) |
| When | `the upgraded replica follows the Hybrid successor` | [Simulator](../sim/behaviour/gherkin/cutover.rs#L149) |
| Then | `^the upgraded replica reads "([^"]+)" in the Hybrid successor$` | [Simulator](../sim/behaviour/gherkin/cutover.rs#L157) |
| When | `Alice and Ben certify and apply the direct channel cutover` | [Simulator](../sim/behaviour/gherkin/direct_recovery.rs#L35) |
| When | `^Ben tries to send "([^"]+)" in the direct source$` | [Simulator](../sim/behaviour/gherkin/direct_recovery.rs#L52) |
| When | `^Ben sends "([^"]+)" in the direct successor$` | [Simulator](../sim/behaviour/gherkin/direct_recovery.rs#L77) |
| When | `the recovered device starts the successor channel` | [Simulator](../sim/behaviour/gherkin/recovery.rs#L122) |
| When | `^(\w+) sets the cutover boundary$` | [Simulator](../sim/behaviour/gherkin/resend.rs#L4) |
| When | `^(\w+) applies the cutover on all replicas$` | [Simulator](../sim/behaviour/gherkin/resend.rs#L12) |

## Recover or fetch history, and inspect retained entries

| Keyword | Step or matcher | Binding |
|---|---|---|
| Then | `^the (?:mailbox\|replica for (\w+)) (?:holds (the header and body\|only the header) of\|does not hold) "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin.rs#L249) |
| Then | `the replicas hold these parts of the messages:` | [Simulator](../sim/behaviour/gherkin.rs#L271) |
| Then | `^(Alice and Ben\|Alice\|Ben) reads? (no messages\|these messages in order) in the direct (source\|successor)(?: with her (original\|recovered) key)?:?$` | [Simulator](../sim/behaviour/gherkin/direct_recovery.rs#L103) |
| When | `Ben delivers the source history keys to Alice's recovered key` | [Simulator](../sim/behaviour/gherkin/direct_recovery.rs#L145) |
| Then | `^the replicas for (\w+) and (\w+) have the same valid entries$` | [Simulator](../sim/behaviour/gherkin/membership.rs#L222) |
| Then | `^the recovered device holds the encrypted body of "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/recovery.rs#L101) |
| When | `the observer delivers the source history keys` | [Simulator](../sim/behaviour/gherkin/recovery.rs#L133) |
| When | `^the observer creates a (multipart )?history archive for the recovered key$` | [Simulator](../sim/behaviour/gherkin/recovery.rs#L146) |
| When | `^the recovered device imports the (history archive\|archive manifest)$` | [Simulator](../sim/behaviour/gherkin/recovery.rs#L164) |
| When | `^the recovered device imports the (first archive part\|remaining archive parts)$` | [Simulator](../sim/behaviour/gherkin/recovery.rs#L173) |
| Then | `^the archive import (is incomplete and adds entries\|is incomplete and adds no entries\|is complete)$` | [Simulator](../sim/behaviour/gherkin/recovery.rs#L192) |
| Then | `^the recovered device reads (?:no messages\|"([^"]+)") in the source history$` | [Simulator](../sim/behaviour/gherkin/recovery.rs#L225) |
| Given | `^(\w+) keeps history from (\d+) seconds after setup$` | [Simulator](../sim/behaviour/gherkin/retention.rs#L3) |
| When | `^(\w+) requests "([^"]+)" from (\w+)$` | [Simulator](../sim/behaviour/gherkin/retention.rs#L17) |
| Then | `^(\w+) reads "([^"]+)" from the history request$` | [Simulator](../sim/behaviour/gherkin/retention.rs#L29) |
| Then | `^the replica for (\w+) retains "([^"]+)" without its body$` | [Simulator](../sim/behaviour/gherkin/retention.rs#L45) |

## Resend pending entries and recover attachments

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `^(\w+) sends "([^"]+)" with the file "([^"]+)" that contains "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/resend.rs#L23) |
| Then | `^only "([^"]+)" is pending for (\w+) to resend$` | [Simulator](../sim/behaviour/gherkin/resend.rs#L50) |
| When | `^(\w+) resends "([^"]+)" and retries the request$` | [Simulator](../sim/behaviour/gherkin/resend.rs#L61) |
| Then | `^(\w+) reads one copy of the resent "([^"]+)" in the successor$` | [Simulator](../sim/behaviour/gherkin/resend.rs#L80) |
| Then | `^(\w+) opens "([^"]+)" from the resent "([^"]+)" and reads "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/resend.rs#L94) |

## Restore journals and release signing holds

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^(\w+) saves a copy of the journal$` | [Simulator](../sim/behaviour/gherkin/signing_hold.rs#L5) |
| When | `^(\w+) restarts from the older journal$` | [Simulator](../sim/behaviour/gherkin/signing_hold.rs#L17) |
| Then | `the node rejects the send request because signing is on hold` | [Simulator](../sim/behaviour/gherkin/signing_hold.rs#L42) |
| When | `^(\w+) releases the signing hold$` | [Simulator](../sim/behaviour/gherkin/signing_hold.rs#L50) |
