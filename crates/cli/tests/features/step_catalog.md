# CLI step catalog

Steps are grouped by the operation or observation they express. The
keywords show where a step can be used. Matchers are listed as registered,
with a link to the Rust binding for each runner.

## Daemon lifecycle, backups, and restore

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `^(\w+) restarts the daemon$` | [CLI](../cli/behaviour/gherkin.rs#L109) |
| Given | `Alice, Bob and Carol run hybrid daemons` | [CLI](../cli/behaviour/gherkin/compact.rs#L29) |
| When | `^(Alice\|Bob) restarts (?:her\|his) hybrid daemon$` | [CLI](../cli/behaviour/gherkin/compact.rs#L170) |
| When | `^(Alice\|Bob) stops (?:her\|his) hybrid daemon$` | [CLI](../cli/behaviour/gherkin/compact.rs#L177) |
| When | `Bob restarts before the old full pin is removed` | [CLI](../cli/behaviour/gherkin/compact.rs#L304) |
| When | `^(Alice\|Bob) backs up the hybrid daemon$` | [CLI](../cli/behaviour/gherkin/compact.rs#L450) |
| When | `^(Alice\|Bob) restores the backed-up hybrid daemon$` | [CLI](../cli/behaviour/gherkin/compact.rs#L457) |
| When | `Alice restarts after the failed append` | [CLI](../cli/behaviour/gherkin/compact.rs#L528) |
| When | `^(\w+) goes offline$` | [CLI](../cli/behaviour/gherkin/ignores.rs#L243) |
| When | `^(\w+) restores the daemon from a backup$` | [CLI](../cli/behaviour/gherkin/ignores.rs#L257) |

## Create channels and establish access

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^(\w+) and (\w+) share a channel$` | [CLI](../cli/behaviour/gherkin.rs#L30) |
| Given | `Alice creates a hybrid group` | [CLI](../cli/behaviour/gherkin/compact.rs#L38) |
| When | `Alice grants Bob membership using the resolved contact` | [CLI](../cli/behaviour/gherkin/compact.rs#L649) |
| Then | `Alice sees Bob as a member` | [CLI](../cli/behaviour/gherkin/compact.rs#L655) |
| Given | `^(\w+) and (\w+) share a second channel$` | [CLI](../cli/behaviour/gherkin/ignores.rs#L119) |
| When | `^(\w+) joins through (\w+)$` | [CLI](../cli/behaviour/gherkin/ignores.rs#L248) |
| When | `^(\w+) admits (\w+) as a writer$` | [CLI](../cli/behaviour/gherkin/owner_ignore.rs#L129) |

## Issue invitations and set their terms

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `^Alice issues a (one-use compact\|full) invitation(?: lasting ([0-9]+) seconds)?$` | [CLI](../cli/behaviour/gherkin/compact.rs#L46) |
| When | `^Alice issues a compact invitation with (new\|full) history$` | [CLI](../cli/behaviour/gherkin/compact.rs#L59) |
| Then | `the compact invitation fits in 320 characters` | [CLI](../cli/behaviour/gherkin/compact.rs#L122) |
| When | `the invitation expires in five seconds` | [CLI](../cli/behaviour/gherkin/compact.rs#L215) |
| When | `Bob presents the compact invitation with a later advertised expiry` | [CLI](../cli/behaviour/gherkin/compact.rs#L229) |

## Redeem invitations and observe admission

| Keyword | Step or matcher | Binding |
|---|---|---|
| Then | `^Alice's roster lists Bob with (new\|full) history$` | [CLI](../cli/behaviour/gherkin/compact.rs#L81) |
| When | `^(Bob\|Carol) redeems the (?:compact\|full) invitation(?: again)?$` | [CLI](../cli/behaviour/gherkin/compact.rs#L139) |
| Then | `^(Bob\|Carol) (?:becomes\|remains) a member$` | [CLI](../cli/behaviour/gherkin/compact.rs#L159) |
| Then | `^Bob's channel list reports ([a-z_]+(?: or [a-z_]+)?) without the invitation$` | [CLI](../cli/behaviour/gherkin/compact.rs#L250) |
| Then | `Bob discards the expired full invitation` | [CLI](../cli/behaviour/gherkin/compact.rs#L267) |
| When | `^(Bob\|Carol) presents the (?:same compact\|full) invitation$` | [CLI](../cli/behaviour/gherkin/compact.rs#L328) |
| When | `Bob and Carol redeem the compact invitation concurrently` | [CLI](../cli/behaviour/gherkin/compact.rs#L333) |
| Then | `exactly one holder becomes a member` | [CLI](../cli/behaviour/gherkin/compact.rs#L351) |
| When | `both holders present the compact invitation again` | [CLI](../cli/behaviour/gherkin/compact.rs#L377) |
| Then | `only the admitted holder can redeem it` | [CLI](../cli/behaviour/gherkin/compact.rs#L382) |
| Then | `the issuer refuses compact redemption` | [CLI](../cli/behaviour/gherkin/compact.rs#L438) |

## Check peer authentication and dial routes

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `the invitation names an address outside Bob's transport policy` | [CLI](../cli/behaviour/gherkin/compact.rs#L182) |
| When | `the compact invitation also names an unused local route` | [CLI](../cli/behaviour/gherkin/compact.rs#L189) |
| Then | `Bob saves only Alice's authenticated route` | [CLI](../cli/behaviour/gherkin/compact.rs#L203) |
| Given | `Alice starts requiring peer authentication` | [CLI](../cli/behaviour/gherkin/compact.rs#L279) |
| When | `^(Alice\|Bob) pins (Alice\|Bob)'s fingerprint$` | [CLI](../cli/behaviour/gherkin/compact.rs#L286) |
| When | `Bob pins Alice's full key` | [CLI](../cli/behaviour/gherkin/compact.rs#L291) |
| When | `^(Alice\|Bob) and Carol update (Alice\|Bob)'s direct route$` | [CLI](../cli/behaviour/gherkin/compact.rs#L317) |
| When | `Bob pins Carol's fingerprint for Alice's endpoint` | [CLI](../cli/behaviour/gherkin/compact.rs#L400) |
| Then | `Bob's daemon reports a peer pin conflict and leaves the channel untracked` | [CLI](../cli/behaviour/gherkin/compact.rs#L412) |
| Then | `Bob's daemon refuses the peer proof` | [CLI](../cli/behaviour/gherkin/compact.rs#L429) |

## Retry a failed join and manage pending state

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `Alice releases the signing hold` | [CLI](../cli/behaviour/gherkin/compact.rs#L395) |
| When | `Alice's journal refuses the compact redemption update` | [CLI](../cli/behaviour/gherkin/compact.rs#L487) |
| Then | `Bob receives no successful redemption` | [CLI](../cli/behaviour/gherkin/compact.rs#L501) |
| Then | `the failed redemption leaves no grant record or use debit` | [CLI](../cli/behaviour/gherkin/compact.rs#L509) |
| Then | `Bob can cancel the pending join` | [CLI](../cli/behaviour/gherkin/compact.rs#L685) |
| When | `Bob cancels the pending join` | [CLI](../cli/behaviour/gherkin/compact.rs#L699) |
| Then | `Bob cannot resume the cancelled invitation` | [CLI](../cli/behaviour/gherkin/compact.rs#L709) |
| Then | `cancelling the same join has no effect` | [CLI](../cli/behaviour/gherkin/compact.rs#L715) |
| Then | `Bob's backup keeps the pending invitation in a private journal` | [CLI](../cli/behaviour/gherkin/compact.rs#L737) |
| Then | `Bob's live compact state no longer holds the retry credential` | [CLI](../cli/behaviour/gherkin/compact.rs#L755) |

## Issue, resolve, and withdraw contacts

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `^Bob issues a compact contact(?: lasting ([0-9]+) seconds)?$` | [CLI](../cli/behaviour/gherkin/compact.rs#L536) |
| When | `Alice presents the compact contact with a later advertised expiry` | [CLI](../cli/behaviour/gherkin/compact.rs#L545) |
| When | `Alice resolves the compact contact` | [CLI](../cli/behaviour/gherkin/compact.rs#L560) |
| When | `^Alice presents the contact with a fingerprint for a different (signing key\|KEM key)$` | [CLI](../cli/behaviour/gherkin/compact.rs#L570) |
| Then | `Alice's daemon refuses to resolve the contact` | [CLI](../cli/behaviour/gherkin/compact.rs#L611) |
| Then | `the resolved contact identifies Bob` | [CLI](../cli/behaviour/gherkin/compact.rs#L623) |
| When | `Bob withdraws the compact contact` | [CLI](../cli/behaviour/gherkin/compact.rs#L633) |
| Then | `Carol cannot resolve the compact contact` | [CLI](../cli/behaviour/gherkin/compact.rs#L639) |

## Send, read, and wait for messages

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given, When | `^(\w+) sends "([^"]+)"(?: as a reply to "([^"]+)")?$` | [CLI](../cli/behaviour/gherkin.rs#L36) |
| Given, Then | `^(\w+) receives "([^"]+)"$` | [CLI](../cli/behaviour/gherkin.rs#L46) |
| Then | `^(\w+)'s message wait returns (no messages\|"[^"]+"\|"[^"]+"(?:, "[^"]+")+ in order)$` | [CLI](../cli/behaviour/gherkin.rs#L52) |
| When | `Alice sends {string} to the group` | [CLI](../cli/behaviour/gherkin/compact.rs#L72) |
| Then | `^Bob reads (only the message after admission\|both messages)$` | [CLI](../cli/behaviour/gherkin/compact.rs#L94) |
| When | `Alice sends a direct message using the resolved contact` | [CLI](../cli/behaviour/gherkin/compact.rs#L668) |
| Then | `Alice can read the direct message` | [CLI](../cli/behaviour/gherkin/compact.rs#L679) |
| Then | `^(\w+)'s history includes "([^"]+)"$` | [CLI](../cli/behaviour/gherkin/ignores.rs#L110) |
| Given | `^(\w+) sends "([^"]+)" in their second channel$` | [CLI](../cli/behaviour/gherkin/ignores.rs#L131) |
| Given | `^(\w+) receives "([^"]+)" in their second channel$` | [CLI](../cli/behaviour/gherkin/ignores.rs#L142) |
| Then | `^(\w+)'s history in their second channel (includes\|omits) "([^"]+)"$` | [CLI](../cli/behaviour/gherkin/ignores.rs#L152) |
| When | `^(\w+) mentions (\w+) in (the message\|a task request) "([^"]+)"$` | [CLI](../cli/behaviour/gherkin/ignores.rs#L192) |

## Change and check thread watches

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given, Then | `^(\w+) (watches\|does not watch) the thread at "([^"]+)"$` | [CLI](../cli/behaviour/gherkin.rs#L63) |
| When | `^(\w+) (starts watching\|stops watching\|restores the default watch for) the thread at "([^"]+)"$` | [CLI](../cli/behaviour/gherkin.rs#L70) |
| Then | `^the watch command for (\w+) reports "([^"]+)" as (watched\|unwatched) with (an explicit\|the default) choice$` | [CLI](../cli/behaviour/gherkin.rs#L88) |

## Filter messages, identities, and activity

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `^(\w+) (adds\|removes) an ignore for the message "([^"]+)"$` | [CLI](../cli/behaviour/gherkin/ignores.rs#L46) |
| Then | `^(\w+)'s (live\|history\|timeline\|thread\|context\|search) omits the content of "([^"]+)" and reports (\d+) omissions?$` | [CLI](../cli/behaviour/gherkin/ignores.rs#L59) |
| Then | `^(\w+)'s fetch of "([^"]+)" reports that it is ignored$` | [CLI](../cli/behaviour/gherkin/ignores.rs#L74) |
| Then | `^(\w+)'s (live\|history\|timeline\|thread\|context\|search\|fetch) with ignored messages includes "([^"]+)" marked as ignored$` | [CLI](../cli/behaviour/gherkin/ignores.rs#L88) |
| Given, When | `^(\w+) ignores (\w+) (in their first channel\|in every channel)$` | [CLI](../cli/behaviour/gherkin/ignores.rs#L168) |
| When | `^(\w+) removes the ignore of (\w+) (in their first channel\|in every channel)$` | [CLI](../cli/behaviour/gherkin/ignores.rs#L174) |
| Then | `^(\w+)'s (mention inbox\|Activity) has no items$` | [CLI](../cli/behaviour/gherkin/ignores.rs#L218) |
| Then | `^(\w+) has no unread messages in their first channel$` | [CLI](../cli/behaviour/gherkin/ignores.rs#L230) |
| When | `^(\w+) (ignores\|removes the ignore of) (\w+)'s owner$` | [CLI](../cli/behaviour/gherkin/owner_ignore.rs#L139) |

## Enroll and rotate owners

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^(\w+) enrolls an owner$` | [CLI](../cli/behaviour/gherkin/owner_ignore.rs#L66) |
| When | `^(\w+) rotates the owner key to (\w+)$` | [CLI](../cli/behaviour/gherkin/owner_ignore.rs#L103) |
