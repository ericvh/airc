# CLI step catalog

Steps are grouped by the operation or observation they express. The
keywords show where a step can be used. Matchers are listed as registered,
with a link to the Rust binding for each runner.

## CLI process steps

[Bindings](../cli/behaviour/gherkin.rs) use named participants from the
scenario. [Thread watching](threads/watching.feature) and
[private ignores](ignores/private-chat.feature) start a pair.
[Compact invitations](compact/key-sharing.feature) start hybrid daemons.
[Channel membership](channels/membership.feature) and
[channel retention](channels/retention.feature) use the shared process
steps in [process.rs](../cli/behaviour/gherkin/process.rs).
The [mailbox features](mailbox) start a real mailbox process.

| Example | Phase | Effect |
|---|---|---|
| `Bob restarts the daemon` | When | Stop and start the same participant with the same state directory and ordinary loopback options. |
| `Alice goes offline` | When | Stop Alice's daemon and leave it stopped. |
| `Bob comes online` | When | Start Bob's daemon. A mailbox scenario also adds the mailbox route. |
| `Alice authorizes the mailbox` | Given, When | Start the mailbox process, allow it on the channel, and add its route. |
| `the mailbox holds the header and body of "Alice was here"` | Then | Wait until the mailbox journal holds that entry with its body. |
| `Bob reads these messages: "Alice was here"` | Then | Wait until Bob's chat history is exactly those texts. |
| `Alice sends "Review"` | Given, When | Save the returned message ID under a unique body. Add `as a reply to "Root"` to name the parent. |
| `Bob receives "Review"` | Given, Then | Wait for the saved ID and exact body in Bob's history. |

After `Bob and Alice share a second channel`, append
`in their second channel` to either message step to select that channel.
Message labels are unique across both channels.

Restart leaves route updates, retries and reads to the following steps.
Restoring a backup replaces state. Requiring peer authentication changes
startup options. Both have separate steps.

## Shared command results

A `{name}` in a command or observation is a value remembered earlier.
The run step passes `--json`. Success and failure both check one JSON
line and empty standard error.

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^(\w+) starts a daemon$` | [CLI](../cli/behaviour/gherkin/process.rs) |
| Given | `^(\w+) and (\w+) start daemons$` | [CLI](../cli/behaviour/gherkin/process.rs) |
| When | `^(\w+) runs (.+)$` | [CLI](../cli/behaviour/gherkin/process.rs) |
| Then | `the command succeeds` | [CLI](../cli/behaviour/gherkin/process.rs) |
| Then | `^the command fails with "([^"]+)" and exit status ([0-9]+)$` | [CLI](../cli/behaviour/gherkin/process.rs) |
| Then | `^(\w+) remembers the result field "([^"]+)" as "([^"]+)"$` | [CLI](../cli/behaviour/gherkin/process.rs) |
| Then | `^the result field "([^"]+)" is "([^"]+)"$` | [CLI](../cli/behaviour/gherkin/process.rs) |
| Then | `^(\w+) remembers the time of the entry (\S+) in (\S+) as "([^"]+)"$` | [CLI](../cli/behaviour/gherkin/process.rs) |
| Then | `^within ([0-9]+) seconds (\w+) is a member of (\S+)$` | [CLI](../cli/behaviour/gherkin/process.rs) |
| Then | `^within ([0-9]+) seconds (\w+) reads "([^"]+)" in (\S+)$` | [CLI](../cli/behaviour/gherkin/process.rs) |
| Then | `^(\w+) does not read "([^"]+)" in (\S+)$` | [CLI](../cli/behaviour/gherkin/process.rs) |
| Then | `^within ([0-9]+) seconds (\w+) lists (\S+) as a (\w+) of (\S+)$` | [CLI](../cli/behaviour/gherkin/process.rs) |

## Daemon lifecycle, backups, and restore

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `^(\w+) restarts the daemon$` | [CLI](../cli/behaviour/gherkin.rs) |
| Given | `Alice, Bob and Carol run hybrid daemons` | [CLI](../cli/behaviour/gherkin/compact.rs) |
| When | `Bob restarts before the old full pin is removed` | [CLI](../cli/behaviour/gherkin/compact.rs) |
| When | `^(Alice\|Bob) backs up the hybrid daemon$` | [CLI](../cli/behaviour/gherkin/compact.rs) |
| When | `^(Alice\|Bob) restores the backed-up hybrid daemon$` | [CLI](../cli/behaviour/gherkin/compact.rs) |
| When | `Alice restarts after the failed append` | [CLI](../cli/behaviour/gherkin/compact.rs) |
| When | `^(\w+) goes offline$` | [CLI](../cli/behaviour/gherkin.rs) |
| When | `^(\w+) comes online$` | [CLI](../cli/behaviour/gherkin/mailbox.rs) |
| When | `^(\w+) restores the daemon from a backup$` | [CLI](../cli/behaviour/gherkin/ignores.rs) |

## Create channels and establish access

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^(\w+) and (\w+) share a channel$` | [CLI](../cli/behaviour/gherkin.rs) |
| Given | `Alice creates a hybrid group` | [CLI](../cli/behaviour/gherkin/compact.rs) |
| When | `Alice grants Bob membership using the resolved contact` | [CLI](../cli/behaviour/gherkin/compact.rs) |
| Given | `^(\w+) and (\w+) share a second channel$` | [CLI](../cli/behaviour/gherkin/ignores.rs) |
| When | `^(\w+) joins through (\w+)$` | [CLI](../cli/behaviour/gherkin/ignores.rs) |
| When | `^(\w+) admits (\w+) as a writer$` | [CLI](../cli/behaviour/gherkin/owner_ignore.rs) |

## Issue invitations and set their terms

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `^Alice issues a (one-use compact\|full\|compact) invitation(?: lasting ([0-9]+) seconds)?(?: with (new\|full) history)?$` | [CLI](../cli/behaviour/gherkin/compact.rs) |
| Then | `the compact invitation fits in 320 characters` | [CLI](../cli/behaviour/gherkin/compact.rs) |
| When | `the invitation expires in five seconds` | [CLI](../cli/behaviour/gherkin/compact.rs) |
| When | `Bob presents the compact invitation with a later advertised expiry` | [CLI](../cli/behaviour/gherkin/compact.rs) |

## Redeem invitations and observe admission

| Keyword | Step or matcher | Binding |
|---|---|---|
| Then | `^Alice's roster lists Bob(?: with (new\|full) history)?$` | [CLI](../cli/behaviour/gherkin/compact.rs) |
| When | `^(Bob\|Carol) redeems the (?:compact\|full) invitation(?: again)?$` | [CLI](../cli/behaviour/gherkin/compact.rs) |
| Then | `^(Bob\|Carol) (?:becomes\|remains) a member$` | [CLI](../cli/behaviour/gherkin/compact.rs) |
| Then | `^Bob's channel list reports ([a-z_]+(?: or [a-z_]+)?) without the invitation$` | [CLI](../cli/behaviour/gherkin/compact.rs) |
| Then | `Bob discards the expired full invitation` | [CLI](../cli/behaviour/gherkin/compact.rs) |
| When | `^(Bob\|Carol) presents the (?:same compact\|full) invitation$` | [CLI](../cli/behaviour/gherkin/compact.rs) |
| When | `Bob and Carol redeem the compact invitation concurrently` | [CLI](../cli/behaviour/gherkin/compact.rs) |
| Then | `exactly one holder becomes a member` | [CLI](../cli/behaviour/gherkin/compact.rs) |
| When | `both holders present the compact invitation again` | [CLI](../cli/behaviour/gherkin/compact.rs) |
| Then | `only the admitted holder can redeem it` | [CLI](../cli/behaviour/gherkin/compact.rs) |
| Then | `the issuer refuses compact redemption` | [CLI](../cli/behaviour/gherkin/compact.rs) |

## Check peer authentication and dial routes

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `the invitation names an address outside Bob's transport policy` | [CLI](../cli/behaviour/gherkin/compact.rs) |
| When | `the compact invitation also names an unused local route` | [CLI](../cli/behaviour/gherkin/compact.rs) |
| Then | `Bob saves only Alice's authenticated route` | [CLI](../cli/behaviour/gherkin/compact.rs) |
| Given | `Alice starts requiring peer authentication` | [CLI](../cli/behaviour/gherkin/compact.rs) |
| When | `^(Alice\|Bob) pins (Alice\|Bob\|Carol)'s fingerprint(?: for (Alice\|Bob)'s endpoint)?$` | [CLI](../cli/behaviour/gherkin/compact.rs) |
| When | `Bob pins Alice's full key` | [CLI](../cli/behaviour/gherkin/compact.rs) |
| When | `^(Alice\|Bob) and Carol update (Alice\|Bob)'s direct route$` | [CLI](../cli/behaviour/gherkin/compact.rs) |
| Then | `Bob's daemon reports a peer pin conflict and leaves the channel untracked` | [CLI](../cli/behaviour/gherkin/compact.rs) |
| Then | `Bob's daemon refuses the peer proof` | [CLI](../cli/behaviour/gherkin/compact.rs) |

## Retry a failed join and manage pending state

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `Alice releases the signing hold` | [CLI](../cli/behaviour/gherkin/compact.rs) |
| When | `Alice's journal refuses the compact redemption update` | [CLI](../cli/behaviour/gherkin/compact.rs) |
| Then | `Bob receives no successful redemption` | [CLI](../cli/behaviour/gherkin/compact.rs) |
| Then | `the failed redemption leaves no grant record or use debit` | [CLI](../cli/behaviour/gherkin/compact.rs) |
| Then | `Bob can cancel the pending join` | [CLI](../cli/behaviour/gherkin/compact.rs) |
| When | `Bob cancels the pending join` | [CLI](../cli/behaviour/gherkin/compact.rs) |
| Then | `Bob cannot resume the cancelled invitation` | [CLI](../cli/behaviour/gherkin/compact.rs) |
| Then | `cancelling the same join has no effect` | [CLI](../cli/behaviour/gherkin/compact.rs) |
| Then | `Bob's backup keeps the pending invitation in a private journal` | [CLI](../cli/behaviour/gherkin/compact.rs) |
| Then | `Bob's live compact state no longer holds the retry credential` | [CLI](../cli/behaviour/gherkin/compact.rs) |

## Issue, resolve, and withdraw contacts

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `^Bob issues a compact contact(?: lasting ([0-9]+) seconds)?$` | [CLI](../cli/behaviour/gherkin/compact.rs) |
| When | `Alice presents the compact contact with a later advertised expiry` | [CLI](../cli/behaviour/gherkin/compact.rs) |
| When | `Alice resolves the compact contact` | [CLI](../cli/behaviour/gherkin/compact.rs) |
| When | `^Alice presents the contact with a fingerprint for a different (signing key\|KEM key)$` | [CLI](../cli/behaviour/gherkin/compact.rs) |
| Then | `Alice's daemon refuses to resolve the contact` | [CLI](../cli/behaviour/gherkin/compact.rs) |
| Then | `the resolved contact identifies Bob` | [CLI](../cli/behaviour/gherkin/compact.rs) |
| When | `Bob withdraws the compact contact` | [CLI](../cli/behaviour/gherkin/compact.rs) |
| Then | `Carol cannot resolve the compact contact` | [CLI](../cli/behaviour/gherkin/compact.rs) |

## Send, read, and wait for messages

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given, When | `^(\w+) sends "([^"]+)"(?: as a reply to "([^"]+)")?( in their second channel)?$` | [CLI](../cli/behaviour/gherkin.rs) |
| Given, Then | `^(\w+) receives "([^"]+)"( in their second channel)?$` | [CLI](../cli/behaviour/gherkin.rs) |
| Then | `^(\w+)'s message wait returns (no messages\|"[^"]+"\|"[^"]+"(?:, "[^"]+")+ in order)$` | [CLI](../cli/behaviour/gherkin.rs) |
| When | `Alice sends {string} to the group` | [CLI](../cli/behaviour/gherkin/compact.rs) |
| Then | `^Bob reads (only the message after admission\|both messages)$` | [CLI](../cli/behaviour/gherkin/compact.rs) |
| When | `Alice sends a direct message using the resolved contact` | [CLI](../cli/behaviour/gherkin/compact.rs) |
| Then | `Alice can read the direct message` | [CLI](../cli/behaviour/gherkin/compact.rs) |
| Then | `^(\w+)'s history( in their second channel)? (includes\|omits) "([^"]+)"$` | [CLI](../cli/behaviour/gherkin/ignores.rs) |
| When | `^(\w+) mentions (\w+) in (the message\|a task request) "([^"]+)"$` | [CLI](../cli/behaviour/gherkin/ignores.rs) |

## Change and check thread watches

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given, Then | `^(\w+) (watches\|does not watch) the thread at "([^"]+)"$` | [CLI](../cli/behaviour/gherkin.rs) |
| When | `^(\w+) (starts watching\|stops watching\|restores the default watch for) the thread at "([^"]+)"$` | [CLI](../cli/behaviour/gherkin.rs) |
| Then | `^the watch command for (\w+) reports "([^"]+)" as (watched\|unwatched) with (an explicit\|the default) choice$` | [CLI](../cli/behaviour/gherkin.rs) |

## Filter messages, identities, and activity

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `^(\w+) (adds\|removes) an ignore for the message "([^"]+)"$` | [CLI](../cli/behaviour/gherkin/ignores.rs) |
| Then | `^(\w+)'s (live\|history\|timeline\|thread\|context\|search) omits the content of "([^"]+)" and reports (\d+) omissions?$` | [CLI](../cli/behaviour/gherkin/ignores.rs) |
| Then | `^(\w+)'s fetch of "([^"]+)" reports that it is ignored$` | [CLI](../cli/behaviour/gherkin/ignores.rs) |
| Then | `^(\w+)'s (live\|history\|timeline\|thread\|context\|search\|fetch) with ignored messages includes "([^"]+)" marked as ignored$` | [CLI](../cli/behaviour/gherkin/ignores.rs) |
| Given, When | `^(\w+) (ignores\|removes the ignore of) (\w+) (in their first channel\|in every channel)$` | [CLI](../cli/behaviour/gherkin/ignores.rs) |
| Then | `^(\w+)'s (mention inbox\|Activity) has no items$` | [CLI](../cli/behaviour/gherkin/ignores.rs) |
| Then | `^(\w+) has no unread messages in their first channel$` | [CLI](../cli/behaviour/gherkin/ignores.rs) |
| When | `^(\w+) (ignores\|removes the ignore of) (\w+)'s owner$` | [CLI](../cli/behaviour/gherkin/owner_ignore.rs) |

## Deliver through a mailbox process

A step that names no channel uses the channel that `Alice creates a channel`
made.

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^(\w+) starts a daemon (on loopback\|that requires peer authentication)$` | [CLI](../cli/behaviour/gherkin/mailbox.rs) |
| Given | `^(\w+) creates (?:a channel\|the channel "([^"]+)")$` | [CLI](../cli/behaviour/gherkin/mailbox.rs) |
| Given | `^(\w+) has an identity$` | [CLI](../cli/behaviour/gherkin/mailbox.rs) |
| Given | `^(\w+) requires peer authentication$` | [CLI](../cli/behaviour/gherkin/mailbox.rs) |
| Given | `^(\w+) grants (\w+) membership(?: of "([^"]+)")? with full history$` | [CLI](../cli/behaviour/gherkin/mailbox.rs) |
| Given, When | `^(\w+) authorizes the mailbox$` | [CLI](../cli/behaviour/gherkin/mailbox.rs) |
| When | `^the mailbox restarts$` | [CLI](../cli/behaviour/gherkin/mailbox.rs) |
| When | `the mailbox stops` | [CLI](../cli/behaviour/gherkin/mailbox.rs) |
| Then | `^the log of the stopped mailbox contains "([^"]+)"$` | [CLI](../cli/behaviour/gherkin/mailbox.rs) |
| Then | `the restarted mailbox keeps the endpoint` | [CLI](../cli/behaviour/gherkin/mailbox.rs) |
| Given, Then | `^the mailbox holds the header and body of "([^"]+)"$` | [CLI](../cli/behaviour/gherkin/mailbox.rs) |
| Given, When | `^(\w+) sends "([^"]+)" in "([^"]+)"$` | [CLI](../cli/behaviour/gherkin/mailbox.rs) |
| When | `^(\w+) comes online$` | [CLI](../cli/behaviour/gherkin/mailbox.rs) |
| When | `^(\w+) joins (?:the channel\|"([^"]+)") through the mailbox$` | [CLI](../cli/behaviour/gherkin/mailbox.rs) |
| Then | `^(\w+) reads these messages(?: in "([^"]+)")?: (.+)$` | [CLI](../cli/behaviour/gherkin/mailbox.rs) |
| Then | `the mailbox directory has no keys.json` | [CLI](../cli/behaviour/gherkin/mailbox.rs) |

## Read the status and the keys of a mailbox

`{endpoint}` and `{key}` in an expected output are the values of the first
status in the scenario.

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `an empty mailbox state directory` | [CLI](../cli/behaviour/gherkin/mailbox/status.rs) |
| Given | `a mailbox state directory with its keys` | [CLI](../cli/behaviour/gherkin/mailbox/status.rs) |
| Given, Then | `^the (endpoint key file\|peer authentication key file) has format version ([0-9]+)$` | [CLI](../cli/behaviour/gherkin/mailbox/status.rs) |
| Given | `^the key in the (endpoint key file\|peer authentication key file) has ([0-9]+) bytes$` | [CLI](../cli/behaviour/gherkin/mailbox/status.rs) |
| Given | `^the status file holds (.+)$` | [CLI](../cli/behaviour/gherkin/mailbox/status.rs) |
| Given | `the operator runs mailbox status` | [CLI](../cli/behaviour/gherkin/mailbox/status.rs) |
| When | `^the operator runs mailbox status(?: again)?$` | [CLI](../cli/behaviour/gherkin/mailbox/status.rs) |
| When | `the operator starts the mailbox` | [CLI](../cli/behaviour/gherkin/mailbox/status.rs) |
| Then | `^the status reports a peer authentication key of suite ([0-9a-f]{4})$` | [CLI](../cli/behaviour/gherkin/mailbox/status.rs) |
| Then | `the status reports the same endpoint and peer authentication key` | [CLI](../cli/behaviour/gherkin/mailbox/status.rs) |
| Then | `the status reports these values:` | [CLI](../cli/behaviour/gherkin/mailbox/status.rs) |
| Then | `the text output of mailbox status is:` | [CLI](../cli/behaviour/gherkin/mailbox/status.rs) |
| Then | `the plain output of mailbox status has these fields:` | [CLI](../cli/behaviour/gherkin/mailbox/status.rs) |
| Then | `^the mailbox command fails with "([^"]+)"$` | [CLI](../cli/behaviour/gherkin/mailbox/status.rs) |
| Then | `^the (endpoint key file\|peer authentication key file\|status file) is unchanged$` | [CLI](../cli/behaviour/gherkin/mailbox/status.rs) |
| Given, When | `^(\w+) pins the reported mailbox key$` | [CLI](../cli/behaviour/gherkin/mailbox/status.rs) |
| Then | `the running mailbox has the reported endpoint and key` | [CLI](../cli/behaviour/gherkin/mailbox/status.rs) |
| Then | `^(\w+) lists the mailbox as authenticated with the reported key$` | [CLI](../cli/behaviour/gherkin/mailbox/status.rs) |

## Run a mailbox at its storage ceiling

A restart in this group adds a metrics listener and gives the new mailbox
route to each participant who is online.

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `the mailbox restarts with a ceiling equal to the size of its journal` | [CLI](../cli/behaviour/gherkin/mailbox/ceiling.rs) |
| When | `the mailbox restarts with the default ceiling` | [CLI](../cli/behaviour/gherkin/mailbox/ceiling.rs) |
| Then | `^the mailbox does not store "([^"]+)" in ([0-9]+) seconds$` | [CLI](../cli/behaviour/gherkin/mailbox/ceiling.rs) |
| Then | `^the mailbox does not hold "([^"]+)"$` | [CLI](../cli/behaviour/gherkin/mailbox/ceiling.rs) |
| When | `^(\w+) grants (\w+) membership of "([^"]+)"$` | [CLI](../cli/behaviour/gherkin/mailbox/ceiling.rs) |
| When | `^(\w+) demotes (\w+) to reader in "([^"]+)"$` | [CLI](../cli/behaviour/gherkin/mailbox/ceiling.rs) |
| When | `^(\w+) revokes (\w+) from "([^"]+)"$` | [CLI](../cli/behaviour/gherkin/mailbox/ceiling.rs) |
| When | `^(\w+) authorizes a second mailbox for "([^"]+)"$` | [CLI](../cli/behaviour/gherkin/mailbox/ceiling.rs) |
| When | `^(\w+) retracts "([^"]+)"$` | [CLI](../cli/behaviour/gherkin/mailbox/ceiling.rs) |
| Then | `the mailbox holds the entry of that change` | [CLI](../cli/behaviour/gherkin/mailbox/ceiling.rs) |
| Then | `^the mailbox status reports the (configured\|default) ceiling and (a stall\|no stall)$` | [CLI](../cli/behaviour/gherkin/mailbox/ceiling.rs) |
| Then | `^the mailbox metrics report the (configured\|default) ceiling and (a stall\|no stall)$` | [CLI](../cli/behaviour/gherkin/mailbox/ceiling.rs) |
| Then | `^the mailbox metrics report (a\|no) commit$` | [CLI](../cli/behaviour/gherkin/mailbox/ceiling.rs) |
| Then | `the mailbox metrics name no channel and no mailbox address` | [CLI](../cli/behaviour/gherkin/mailbox/ceiling.rs) |

## Inspect the journal of a mailbox

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^(\w+) joins as a writer$` | [CLI](../cli/behaviour/gherkin/mailbox/storage.rs) |
| Given | `another process reads entries after the last checkpoint of the mailbox journal` | [CLI](../cli/behaviour/gherkin/mailbox/storage.rs) |
| When | `the other process stops reading` | [CLI](../cli/behaviour/gherkin/mailbox/storage.rs) |
| Then | `the mailbox journal has a checkpoint and no later entries` | [CLI](../cli/behaviour/gherkin/mailbox/storage.rs) |
| Then | `^the mailbox holds only the header of "([^"]+)"$` | [CLI](../cli/behaviour/gherkin/mailbox/storage.rs) |
| Then | `no part of the body is in the mailbox database or its write-ahead log` | [CLI](../cli/behaviour/gherkin/mailbox/storage.rs) |

## MCP protocol

[Bindings](../mcp/behaviour.rs) drive one real `airc mcp` process.
[Protocol](mcp/protocol.feature) names each request, such as `P1`.
The binding matches the answer by JSON-RPC ID.

| Example | Phase | Effect |
|---|---|---|
| `the client sends ping P1` | When | Send `ping` and keep the request ID. |
| `ping P1 returns an empty result` | Then | Read the answer whose ID is `P1` and require `{}`. |
| `request R1 fails with JSON-RPC code -32602` | Then | Read the answer whose ID is `R1` and require that code. |
| `the client has initialized with protocol version "2025-06-18"` | Given | Initialize and send `notifications/initialized`. |

## MCP task exchange

[Bindings](../mcp/behaviour/task_exchange.rs) drive real `airc mcp` processes.
[Task exchange](mcp/task-exchange.feature) names each wait, such as `W1`.
The binding matches the answer by JSON-RPC ID.

| Example | Phase | Effect |
|---|---|---|
| `Ben starts wait W1` | When | Send `wait` and keep the request ID. |
| `wait W1 is still pending` | Then | Probe that the named wait has no answer yet. |
| `wait W1 completes` | When | Read the answer whose ID is the named wait. |
| `Ben's wait returns no addressed entries` | Given, Then | Call `wait` with no `wait_ms` and require an empty item list. |

## Enroll and rotate owners

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^(\w+) enrolls an owner$` | [CLI](../cli/behaviour/gherkin/owner_ignore.rs) |
| When | `^(\w+) rotates the owner key to (\w+)$` | [CLI](../cli/behaviour/gherkin/owner_ignore.rs) |
