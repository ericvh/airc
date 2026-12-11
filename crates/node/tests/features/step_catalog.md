# Node step catalog

Steps are grouped by the operation or observation they express. The
keywords show where a step can be used. Matchers are listed as registered,
with a link to the Rust binding for each runner.

## Set up connectivity, replicas, and restarts

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^(.+) uses? the relay$` | [Relay](../iroh.rs#L235) |
| Given | `^(.+) knows? (\w+)'s relay address$` | [Relay](../iroh.rs#L251) |
| Given, When | `^the replicas synchronize(?: at (\d+) seconds? after setup)?$` | [Simulator](../sim/behaviour/gherkin.rs#L279) |
| When | `^(.+) loses? contact with the other replicas$` | [Simulator](../sim/behaviour/gherkin.rs#L289) |
| When | `the network reconnects` | [Simulator](../sim/behaviour/gherkin.rs#L309) |
| When | `the upgrade replicas synchronize` | [Simulator](../sim/behaviour/gherkin/cutover.rs#L103) |
| When | `the older replica restarts with Hybrid support` | [Simulator](../sim/behaviour/gherkin/cutover.rs#L132) |
| When | `^(\w+) goes offline$` | [Simulator](../sim/behaviour/gherkin/delivery.rs#L60) |
| When | `^(\w+) comes online$` | [Simulator](../sim/behaviour/gherkin/delivery.rs#L71) |
| When | `^(\w+) restarts from the journal$` | [Simulator](../sim/behaviour/gherkin/delivery.rs#L83) |
| When | `the direct replicas synchronize` | [Simulator](../sim/behaviour/gherkin/direct_recovery.rs#L97) |
| When | `the recovery replicas synchronize` | [Simulator](../sim/behaviour/gherkin/recovery.rs#L94) |
| When | `the recovered device restarts from its journal` | [Simulator](../sim/behaviour/gherkin/recovery.rs#L210) |

## Create channels, follow them, and check replica scope

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^(\w+) creates a channel with (\w+) as an observer$` | [Relay](../iroh.rs#L259) |
| When | `^(.+) follows? the channel$` | [Relay](../iroh.rs#L324) |
| Then | `^the replicas for (.+) have no channels$` | [Relay](../iroh.rs#L496) |
| Given | `^(\w+) creates a channel(?: with a reply limit of (\d+))?$` | [Simulator](../sim/behaviour/gherkin.rs#L96) |
| Given | `^(\w+) authorizes the mailbox$` | [Simulator](../sim/behaviour/gherkin.rs#L235) |
| Given, When | `^(\w+) creates a private channel "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/delivery.rs#L102) |
| Given | `^(\w+) creates a channel with (\w+) as a permanent observer$` | [Simulator](../sim/behaviour/gherkin/membership.rs#L109) |
| Given | `^(\w+)'s agent (\w+) creates a channel$` | [Simulator](../sim/behaviour/gherkin/membership.rs#L239) |
| When | `^(\w+) follows the channel without a grant$` | [Simulator](../sim/behaviour/gherkin/membership.rs#L262) |
| Then | `^the replica for (\w+) holds no channel entries$` | [Simulator](../sim/behaviour/gherkin/membership.rs#L269) |
| When | `the recovered device follows the source channel` | [Simulator](../sim/behaviour/gherkin/recovery.rs#L88) |

## Admit participants, manage roles, and deliver keys

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^(\w+) admits (\w+) as a writer with access to new messages$` | [Relay](../iroh.rs#L301) |
| Given | `these participants join the channel:` | [Simulator](../sim/behaviour/gherkin.rs#L116) |
| Given, When | `^(.+) joins? as (?:an? )?(reader\|writer\|operator\|admin)s?( with access to new messages)?$` | [Simulator](../sim/behaviour/gherkin.rs#L125) |
| Then | `^the node rejects the (send request\|revocation\|policy change) because of the role$` | [Simulator](../sim/behaviour/gherkin.rs#L499) |
| Then | `the node cannot confirm the recipient's key` | [Simulator](../sim/behaviour/gherkin/delivery.rs#L11) |
| When | `^(\w+) gives (\w+) (the writer role with )?access to the full history$` | [Simulator](../sim/behaviour/gherkin/membership.rs#L3) |
| Given | `^(\w+) adds (\w+) as a helper$` | [Simulator](../sim/behaviour/gherkin/membership.rs#L17) |
| Then | `^the replicas for (.+) show (\w+) as a helper of (\w+)$` | [Simulator](../sim/behaviour/gherkin/membership.rs#L31) |
| When | `^(\w+) requests these grants for helper (\w+) with these results:$` | [Simulator](../sim/behaviour/gherkin/membership.rs#L54) |
| When | `^(\w+) (revokes\|asks the node to revoke\|tries to revoke) the access of (\w+)$` | [Simulator](../sim/behaviour/gherkin/membership.rs#L129) |
| When | `^(\w+) leaves the channel$` | [Simulator](../sim/behaviour/gherkin/membership.rs#L147) |
| Then | `^the replica for (\w+) shows (.+) as (a member\|members\|removed)$` | [Simulator](../sim/behaviour/gherkin/membership.rs#L159) |
| Then | `^the replicas for (\w+) and (\w+) show (\w+) as a permanent reader$` | [Simulator](../sim/behaviour/gherkin/membership.rs#L182) |
| Then | `the node rejects the send request because there is no usable key` | [Simulator](../sim/behaviour/gherkin/membership.rs#L195) |
| When | `^(\w+) checks for expiry of (\w+) (?:(\d+) minutes after admission\|(\d+) seconds? after the default lifetime)$` | [Simulator](../sim/behaviour/gherkin/membership.rs#L203) |
| When | `^(\w+) renews (\w+) (\d+) minutes after admission$` | [Simulator](../sim/behaviour/gherkin/membership.rs#L218) |
| Then | `^the replica for (\w+) shows (\w+) as an agent of (\w+)$` | [Simulator](../sim/behaviour/gherkin/membership.rs#L251) |
| When | `^(\w+) demotes (\w+) to a reader$` | [Simulator](../sim/behaviour/gherkin/membership.rs#L275) |
| Given | `^(\w+) is the backup admin for (\w+)$` | [Simulator](../sim/behaviour/gherkin/membership.rs#L298) |
| When | `^(\w+) processes the key change at (\d+) milliseconds after setup$` | [Simulator](../sim/behaviour/gherkin/membership.rs#L309) |

## Delegate, recover, and share owner authority

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^(\w+) holds a recovered owner key$` | [Relay](../iroh.rs#L385) |
| Given | `^(\w+) pins the original enrollment of that owner$` | [Relay](../iroh.rs#L428) |
| Given | `^(\w+) shares the owner key history with (\w+)$` | [Relay](../iroh.rs#L442) |
| Then | `^(\w+) sees the original owner key$` | [Relay](../iroh.rs#L458) |
| When | `^(\w+) watches the owner's history at (\w+)'s endpoint$` | [Relay](../iroh.rs#L465) |
| Then | `^(\w+) learns the recovered owner key$` | [Relay](../iroh.rs#L477) |
| Given | `^(\w+) gives (\w+) authority to act as an agent$` | [Simulator](../sim/behaviour/gherkin.rs#L143) |
| Given, When | `^(\w+) transfers the seat to (\w+)$` | [Simulator](../sim/behaviour/gherkin.rs#L148) |
| When | `^(\w+) tries to transfer the seat to (\w+)$` | [Simulator](../sim/behaviour/gherkin.rs#L154) |
| Then | `^the node refuses the transfer because (the arbiter has a live contract\|the active vote needs its signer)$` | [Simulator](../sim/behaviour/gherkin.rs#L160) |
| When | `Alice recovers to a new owner key` | [Simulator](../sim/behaviour/gherkin/direct_recovery.rs#L30) |
| Given | `^a device holds the recovered key for a certified cutover (with\|without) pinned owner history$` | [Simulator](../sim/behaviour/gherkin/recovery.rs#L64) |
| Given | `a delegate belongs to a channel under the original owner key` | [Simulator](../sim/behaviour/gherkin/recovery.rs#L248) |
| When | `the owner recovers to a new key` | [Simulator](../sim/behaviour/gherkin/recovery.rs#L306) |
| When | `the admin tries to admit another delegate of the retired key` | [Simulator](../sim/behaviour/gherkin/recovery.rs#L314) |
| Then | `the node rejects the grant because the signing key is retired` | [Simulator](../sim/behaviour/gherkin/recovery.rs#L335) |
| Then | `^the admin still reads "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/recovery.rs#L343) |

## Send and read chat in channels or direct conversations

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given, When | `^(\w+) sends "([^"]+)" in the channel$` | [Relay](../iroh.rs#L282) |
| Then | `^(.+) reads? these messages:$` | [Relay](../iroh.rs#L331) |
| When | `^(\w+) sends "([^"]+)" directly to (\w+)$` | [Relay](../iroh.rs#L346) |
| Then | `^(\w+) reads "([^"]+)" in the direct channel$` | [Relay](../iroh.rs#L372) |
| Then | `^the replica for (\w+) has no copy of the direct channel$` | [Relay](../iroh.rs#L379) |
| Then | `^(\w+) reads "([^"]*)" in "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin.rs#L320) |
| Given, When | `^(\w+) sends "([^"]+)"(?: as a reply to "([^"]+)"\| to thread (\d+))?(?: with a mention of (\w+))?(?: (\d+) minutes after admission)?$` | [Simulator](../sim/behaviour/gherkin.rs#L369) |
| Given, When | `^(\w+) sends "([^"]+)" in (channel\|sub-channel) "([^"]+)"(?: as a reply to "([^"]+)")?(?: with a mention of (\w+))?$` | [Simulator](../sim/behaviour/gherkin.rs#L401) |
| Given | `these participants send messages:` | [Simulator](../sim/behaviour/gherkin.rs#L429) |
| Given, When | `^(\w+) sends these messages(?: to thread (\d+))?:$` | [Simulator](../sim/behaviour/gherkin.rs#L437) |
| Then | `^(.+) reads? (no messages\|these messages(?: in order)?)(?: in (channel\|sub-channel) "([^"]+)")?(?::(?: (.+))?)?$` | [Simulator](../sim/behaviour/gherkin.rs#L465) |
| When | `^(\w+) tries to send "([^"]+)"(?: as a reply to "([^"]+)")?$` | [Simulator](../sim/behaviour/gherkin.rs#L525) |
| Then | `the node rejects the reply because the chain reached its limit` | [Simulator](../sim/behaviour/gherkin.rs#L537) |
| Given | `^(\w+) accepts (\d+) messages immediately and (\d+) per second from each owner$` | [Simulator](../sim/behaviour/gherkin.rs#L545) |
| Then | `^(\w+) reads (\d+) messages$` | [Simulator](../sim/behaviour/gherkin.rs#L557) |
| When | `^(\w+) tries to open a direct channel with (\w+)$` | [Simulator](../sim/behaviour/gherkin/delivery.rs#L3) |
| Then | `the node opens the direct channel` | [Simulator](../sim/behaviour/gherkin/delivery.rs#L16) |
| When | `^(\w+) sends "(.*?)" directly to (\w+)$` | [Simulator](../sim/behaviour/gherkin/delivery.rs#L22) |
| Then | `^(.+) reads? these direct messages:$` | [Simulator](../sim/behaviour/gherkin/delivery.rs#L42) |
| Then | `^the replica for (\w+) has no copy of the direct channel$` | [Simulator](../sim/behaviour/gherkin/delivery.rs#L52) |
| When | `^(\w+) forwards "([^"]+)"(?: from channel "([^"]+)")? with the comment "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/delivery.rs#L117) |
| Then | `^(\w+) reads the forward "([^"]+)" for "([^"]+)" from channel "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/delivery.rs#L145) |
| Then | `^(\w+) cannot open "([^"]+)" in channel "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/delivery.rs#L168) |
| Given | `^Alice and Ben exchange "([^"]+)" and "([^"]+)" in a direct channel$` | [Simulator](../sim/behaviour/gherkin/direct_recovery.rs#L17) |
| When | `^Alice sends "([^"]+)" with the recovered key$` | [Simulator](../sim/behaviour/gherkin/direct_recovery.rs#L67) |
| Given | `^the delegate sends "([^"]+)" before recovery$` | [Simulator](../sim/behaviour/gherkin/recovery.rs#L289) |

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
| Then | `^(\w+) receives an addressed sub-channel notice for "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/subchannels.rs#L166) |
| Then | `^the addressed read for (\w+) in sub-channel "([^"]+)" returns (no messages\|"[^"]+"(?:, "[^"]+")*)$` | [Simulator](../sim/behaviour/gherkin/subchannels.rs#L189) |
| Given | `^"([^"]+)" is the root of thread (\d+)$` | [Simulator](../sim/behaviour/gherkin/threads.rs#L3) |
| Then | `^the addressed read for (\w+) returns (no messages\|these messages(?: in order)?:\|"[^"]+"(?:, "[^"]+")*(?: in order)?)$` | [Simulator](../sim/behaviour/gherkin/threads.rs#L15) |
| When | `^(\w+) (starts watching\|stops watching\|restores the default watch for) (?:the thread at "([^"]+)"\|thread (\d+))$` | [Simulator](../sim/behaviour/gherkin/threads.rs#L52) |
| Then | `^the watch for (\w+) at "([^"]+)" has root "([^"]+)" and uses (an explicit watch\|the default watch)$` | [Simulator](../sim/behaviour/gherkin/threads.rs#L74) |
| Then | `^(\w+) (does not read\|sees a placeholder for) "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/threads.rs#L91) |
| Then | `^the thread for (\w+) at "([^"]+)" keeps its root and one reply$` | [Simulator](../sim/behaviour/gherkin/threads.rs#L111) |

## Edit, retract, and moderate entries

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `^(\w+) asks the node to (retract\|hide) "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin.rs#L177) |
| Then | `^the node (rejects the retraction request(?: because there is no usable key)?\|reports moderation\|reports a self retraction)$` | [Simulator](../sim/behaviour/gherkin.rs#L183) |
| When | `these participants make retraction requests and get these results:` | [Simulator](../sim/behaviour/gherkin.rs#L223) |
| When | `^(\w+) changes the text of "([^"]+)" to "([^"]*)"$` | [Simulator](../sim/behaviour/gherkin.rs#L314) |
| Then | `^the node (?:accepts the edit\|rejects the edit because (of the retraction\|only the author can edit\|the channel policy disables edits))$` | [Simulator](../sim/behaviour/gherkin.rs#L325) |
| When | `^(\w+) (enables\|disables\|tries to disable) (edits\|operator retraction)$` | [Simulator](../sim/behaviour/gherkin.rs#L342) |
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
| Given, When | `^(\w+) creates the sub-channel "([^"]+)"(?: under "([^"]+)")?$` | [Simulator](../sim/behaviour/gherkin/subchannels.rs#L4) |
| When | `these participants request forge links with these results:` | [Simulator](../sim/behaviour/gherkin/subchannels.rs#L93) |
| When | `^(\w+) removes the forge link from the (channel\|sub-channel "[^"]+")$` | [Simulator](../sim/behaviour/gherkin/subchannels.rs#L122) |
| Then | `^(\w+) reads these forge settings:$` | [Simulator](../sim/behaviour/gherkin/subchannels.rs#L127) |
| Given, When | `^(\w+) subscribes to "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/subchannels.rs#L149) |

## Publish and read channel guides

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given, When | `^(\w+) publishes the channel guide "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/guides.rs#L20) |
| When | `^(\w+) tries to publish the channel guide "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/guides.rs#L27) |
| When | `^(\w+) tries to replace the stale guide "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/guides.rs#L35) |
| When | `^(\w+) clears the channel guide$` | [Simulator](../sim/behaviour/gherkin/guides.rs#L44) |
| Then | `^(\w+) reads the channel guide "([^"]*)" signed by (\w+)$` | [Simulator](../sim/behaviour/gherkin/guides.rs#L50) |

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
| Then | `^the (?:mailbox\|replica for (\w+)) (?:holds (the header and body\|only the header) of\|does not hold) "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin.rs#L243) |
| Then | `the replicas hold these parts of the messages:` | [Simulator](../sim/behaviour/gherkin.rs#L265) |
| Then | `^(Alice and Ben\|Alice\|Ben) reads? (no messages\|these messages in order) in the direct (source\|successor)(?: with her (original\|recovered) key)?:?$` | [Simulator](../sim/behaviour/gherkin/direct_recovery.rs#L103) |
| When | `Ben delivers the source history keys to Alice's recovered key` | [Simulator](../sim/behaviour/gherkin/direct_recovery.rs#L145) |
| Then | `^the replicas for (\w+) and (\w+) have the same valid entries$` | [Simulator](../sim/behaviour/gherkin/membership.rs#L173) |
| Then | `^the recovered device holds the encrypted body of "([^"]+)"$` | [Simulator](../sim/behaviour/gherkin/recovery.rs#L101) |
| When | `the observer delivers the source history keys` | [Simulator](../sim/behaviour/gherkin/recovery.rs#L133) |
| When | `^the observer creates a (multipart )?history archive for the recovered key$` | [Simulator](../sim/behaviour/gherkin/recovery.rs#L146) |
| When | `^the recovered device imports the (history archive\|archive manifest)$` | [Simulator](../sim/behaviour/gherkin/recovery.rs#L164) |
| When | `^the recovered device imports the (first archive part\|remaining archive parts)$` | [Simulator](../sim/behaviour/gherkin/recovery.rs#L173) |
| Then | `^the import of the first archive part (adds entries\|adds no entries)$` | [Simulator](../sim/behaviour/gherkin/recovery.rs#L192) |
| Then | `the recovered device reports no missing archive parts` | [Simulator](../sim/behaviour/gherkin/recovery.rs#L203) |
| Then | `^the recovered device reads (?:no messages\|"([^"]+)") in the source history$` | [Simulator](../sim/behaviour/gherkin/recovery.rs#L223) |
| Given | `^(\w+) keeps history from (\d+) seconds after setup$` | [Simulator](../sim/behaviour/gherkin/retention.rs#L3) |
| When | `^(\w+) requests "([^"]+)" from (\w+)$` | [Simulator](../sim/behaviour/gherkin/retention.rs#L17) |
| Then | `^(\w+) reads "([^"]+)" from the history request$` | [Simulator](../sim/behaviour/gherkin/retention.rs#L29) |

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
