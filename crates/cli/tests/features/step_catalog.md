# CLI step catalog

Steps are grouped by the operation or observation they express. The
keywords show where a step can be used. Matchers are listed as registered,
with a link to the Rust binding for each runner.

## CLI process steps

[Bindings](../cli/behaviour/gherkin.rs) use named participants from the
scenario. [Thread watching](threads/watching.feature) and
[private ignores](ignores/private-chat.feature) start a pair.
[Compact invitations](compact/key-sharing.feature) start hybrid daemons.

| Example | Phase | Effect |
|---|---|---|
| `Bob restarts the daemon` | When | Stop and start the same participant with the same state directory and ordinary loopback options. |
| `Alice goes offline` | When | Stop Alice's daemon and leave it stopped. |
| `Alice sends "Review"` | Given, When | Save the returned message ID under a unique body. Add `as a reply to "Root"` to name the parent. |
| `Bob receives "Review"` | Given, Then | Wait for the saved ID and exact body in Bob's history. |

After `Bob and Alice share a second channel`, append
`in their second channel` to either message step to select that channel.
Message labels are unique across both channels.

Restart leaves route updates, retries and reads to the following steps.
Restoring a backup replaces state. Requiring peer authentication changes
startup options. Both have separate steps.

## Daemon lifecycle, backups, and restore

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `^(\w+) restarts the daemon$` | [CLI](../cli/behaviour/gherkin.rs#L132) |
| Given | `Alice, Bob and Carol run hybrid daemons` | [CLI](../cli/behaviour/gherkin/compact.rs#L29) |
| When | `Bob restarts before the old full pin is removed` | [CLI](../cli/behaviour/gherkin/compact.rs#L316) |
| When | `^(Alice\|Bob) backs up the hybrid daemon$` | [CLI](../cli/behaviour/gherkin/compact.rs#L450) |
| When | `^(Alice\|Bob) restores the backed-up hybrid daemon$` | [CLI](../cli/behaviour/gherkin/compact.rs#L457) |
| When | `Alice restarts after the failed append` | [CLI](../cli/behaviour/gherkin/compact.rs#L528) |
| When | `^(\w+) goes offline$` | [CLI](../cli/behaviour/gherkin.rs#L137) |
| When | `^(\w+) restores the daemon from a backup$` | [CLI](../cli/behaviour/gherkin/ignores.rs#L218) |

## Create channels and establish access

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^(\w+) and (\w+) share a channel$` | [CLI](../cli/behaviour/gherkin.rs#L39) |
| Given | `Alice creates a hybrid group` | [CLI](../cli/behaviour/gherkin/compact.rs#L38) |
| When | `Alice grants Bob membership using the resolved contact` | [CLI](../cli/behaviour/gherkin/compact.rs#L625) |
| Given | `^(\w+) and (\w+) share a second channel$` | [CLI](../cli/behaviour/gherkin/ignores.rs#L110) |
| When | `^(\w+) joins through (\w+)$` | [CLI](../cli/behaviour/gherkin/ignores.rs#L209) |
| When | `^(\w+) admits (\w+) as a writer$` | [CLI](../cli/behaviour/gherkin/owner_ignore.rs#L129) |

## Issue invitations and set their terms

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `^Alice issues a (one-use compact\|full\|compact) invitation(?: lasting ([0-9]+) seconds)?(?: with (new\|full) history)?$` | [CLI](../cli/behaviour/gherkin/compact.rs#L46) |
| Then | `the compact invitation fits in 320 characters` | [CLI](../cli/behaviour/gherkin/compact.rs#L122) |
| When | `the invitation expires in five seconds` | [CLI](../cli/behaviour/gherkin/compact.rs#L213) |
| When | `Bob presents the compact invitation with a later advertised expiry` | [CLI](../cli/behaviour/gherkin/compact.rs#L227) |

## Redeem invitations and observe admission

| Keyword | Step or matcher | Binding |
|---|---|---|
| Then | `^Alice's roster lists Bob(?: with (new\|full) history)?$` | [CLI](../cli/behaviour/gherkin/compact.rs#L76) |
| When | `^(Bob\|Carol) redeems the (?:compact\|full) invitation(?: again)?$` | [CLI](../cli/behaviour/gherkin/compact.rs#L149) |
| Then | `^(Bob\|Carol) (?:becomes\|remains) a member$` | [CLI](../cli/behaviour/gherkin/compact.rs#L169) |
| Then | `^Bob's channel list reports ([a-z_]+(?: or [a-z_]+)?) without the invitation$` | [CLI](../cli/behaviour/gherkin/compact.rs#L248) |
| Then | `Bob discards the expired full invitation` | [CLI](../cli/behaviour/gherkin/compact.rs#L265) |
| When | `^(Bob\|Carol) presents the (?:same compact\|full) invitation$` | [CLI](../cli/behaviour/gherkin/compact.rs#L340) |
| When | `Bob and Carol redeem the compact invitation concurrently` | [CLI](../cli/behaviour/gherkin/compact.rs#L345) |
| Then | `exactly one holder becomes a member` | [CLI](../cli/behaviour/gherkin/compact.rs#L363) |
| When | `both holders present the compact invitation again` | [CLI](../cli/behaviour/gherkin/compact.rs#L389) |
| Then | `only the admitted holder can redeem it` | [CLI](../cli/behaviour/gherkin/compact.rs#L394) |
| Then | `the issuer refuses compact redemption` | [CLI](../cli/behaviour/gherkin/compact.rs#L438) |

## Check peer authentication and dial routes

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `the invitation names an address outside Bob's transport policy` | [CLI](../cli/behaviour/gherkin/compact.rs#L180) |
| When | `the compact invitation also names an unused local route` | [CLI](../cli/behaviour/gherkin/compact.rs#L187) |
| Then | `Bob saves only Alice's authenticated route` | [CLI](../cli/behaviour/gherkin/compact.rs#L201) |
| Given | `Alice starts requiring peer authentication` | [CLI](../cli/behaviour/gherkin/compact.rs#L277) |
| When | `^(Alice\|Bob) pins (Alice\|Bob\|Carol)'s fingerprint(?: for (Alice\|Bob)'s endpoint)?$` | [CLI](../cli/behaviour/gherkin/compact.rs#L284) |
| When | `Bob pins Alice's full key` | [CLI](../cli/behaviour/gherkin/compact.rs#L303) |
| When | `^(Alice\|Bob) and Carol update (Alice\|Bob)'s direct route$` | [CLI](../cli/behaviour/gherkin/compact.rs#L329) |
| Then | `Bob's daemon reports a peer pin conflict and leaves the channel untracked` | [CLI](../cli/behaviour/gherkin/compact.rs#L412) |
| Then | `Bob's daemon refuses the peer proof` | [CLI](../cli/behaviour/gherkin/compact.rs#L429) |

## Retry a failed join and manage pending state

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `Alice releases the signing hold` | [CLI](../cli/behaviour/gherkin/compact.rs#L407) |
| When | `Alice's journal refuses the compact redemption update` | [CLI](../cli/behaviour/gherkin/compact.rs#L487) |
| Then | `Bob receives no successful redemption` | [CLI](../cli/behaviour/gherkin/compact.rs#L501) |
| Then | `the failed redemption leaves no grant record or use debit` | [CLI](../cli/behaviour/gherkin/compact.rs#L509) |
| Then | `Bob can cancel the pending join` | [CLI](../cli/behaviour/gherkin/compact.rs#L648) |
| When | `Bob cancels the pending join` | [CLI](../cli/behaviour/gherkin/compact.rs#L662) |
| Then | `Bob cannot resume the cancelled invitation` | [CLI](../cli/behaviour/gherkin/compact.rs#L672) |
| Then | `cancelling the same join has no effect` | [CLI](../cli/behaviour/gherkin/compact.rs#L678) |
| Then | `Bob's backup keeps the pending invitation in a private journal` | [CLI](../cli/behaviour/gherkin/compact.rs#L700) |
| Then | `Bob's live compact state no longer holds the retry credential` | [CLI](../cli/behaviour/gherkin/compact.rs#L718) |

## Issue, resolve, and withdraw contacts

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `^Bob issues a compact contact(?: lasting ([0-9]+) seconds)?$` | [CLI](../cli/behaviour/gherkin/compact.rs#L536) |
| When | `Alice presents the compact contact with a later advertised expiry` | [CLI](../cli/behaviour/gherkin/compact.rs#L545) |
| When | `Alice resolves the compact contact` | [CLI](../cli/behaviour/gherkin/compact.rs#L556) |
| When | `^Alice presents the contact with a fingerprint for a different (signing key\|KEM key)$` | [CLI](../cli/behaviour/gherkin/compact.rs#L562) |
| Then | `Alice's daemon refuses to resolve the contact` | [CLI](../cli/behaviour/gherkin/compact.rs#L596) |
| Then | `the resolved contact identifies Bob` | [CLI](../cli/behaviour/gherkin/compact.rs#L603) |
| When | `Bob withdraws the compact contact` | [CLI](../cli/behaviour/gherkin/compact.rs#L613) |
| Then | `Carol cannot resolve the compact contact` | [CLI](../cli/behaviour/gherkin/compact.rs#L619) |

## Send, read, and wait for messages

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given, When | `^(\w+) sends "([^"]+)"(?: as a reply to "([^"]+)")?( in their second channel)?$` | [CLI](../cli/behaviour/gherkin.rs#L53) |
| Given, Then | `^(\w+) receives "([^"]+)"( in their second channel)?$` | [CLI](../cli/behaviour/gherkin.rs#L68) |
| Then | `^(\w+)'s message wait returns (no messages\|"[^"]+"\|"[^"]+"(?:, "[^"]+")+ in order)$` | [CLI](../cli/behaviour/gherkin.rs#L75) |
| When | `Alice sends {string} to the group` | [CLI](../cli/behaviour/gherkin/compact.rs#L67) |
| Then | `^Bob reads (only the message after admission\|both messages)$` | [CLI](../cli/behaviour/gherkin/compact.rs#L94) |
| When | `Alice sends a direct message using the resolved contact` | [CLI](../cli/behaviour/gherkin/compact.rs#L631) |
| Then | `Alice can read the direct message` | [CLI](../cli/behaviour/gherkin/compact.rs#L642) |
| Then | `^(\w+)'s history( in their second channel)? (includes\|omits) "([^"]+)"$` | [CLI](../cli/behaviour/gherkin/ignores.rs#L122) |
| When | `^(\w+) mentions (\w+) in (the message\|a task request) "([^"]+)"$` | [CLI](../cli/behaviour/gherkin/ignores.rs#L158) |

## Change and check thread watches

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given, Then | `^(\w+) (watches\|does not watch) the thread at "([^"]+)"$` | [CLI](../cli/behaviour/gherkin.rs#L86) |
| When | `^(\w+) (starts watching\|stops watching\|restores the default watch for) the thread at "([^"]+)"$` | [CLI](../cli/behaviour/gherkin.rs#L93) |
| Then | `^the watch command for (\w+) reports "([^"]+)" as (watched\|unwatched) with (an explicit\|the default) choice$` | [CLI](../cli/behaviour/gherkin.rs#L111) |

## Filter messages, identities, and activity

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `^(\w+) (adds\|removes) an ignore for the message "([^"]+)"$` | [CLI](../cli/behaviour/gherkin/ignores.rs#L46) |
| Then | `^(\w+)'s (live\|history\|timeline\|thread\|context\|search) omits the content of "([^"]+)" and reports (\d+) omissions?$` | [CLI](../cli/behaviour/gherkin/ignores.rs#L59) |
| Then | `^(\w+)'s fetch of "([^"]+)" reports that it is ignored$` | [CLI](../cli/behaviour/gherkin/ignores.rs#L74) |
| Then | `^(\w+)'s (live\|history\|timeline\|thread\|context\|search\|fetch) with ignored messages includes "([^"]+)" marked as ignored$` | [CLI](../cli/behaviour/gherkin/ignores.rs#L88) |
| Given, When | `^(\w+) (ignores\|removes the ignore of) (\w+) (in their first channel\|in every channel)$` | [CLI](../cli/behaviour/gherkin/ignores.rs#L138) |
| Then | `^(\w+)'s (mention inbox\|Activity) has no items$` | [CLI](../cli/behaviour/gherkin/ignores.rs#L184) |
| Then | `^(\w+) has no unread messages in their first channel$` | [CLI](../cli/behaviour/gherkin/ignores.rs#L196) |
| When | `^(\w+) (ignores\|removes the ignore of) (\w+)'s owner$` | [CLI](../cli/behaviour/gherkin/owner_ignore.rs#L139) |

## Enroll and rotate owners

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^(\w+) enrolls an owner$` | [CLI](../cli/behaviour/gherkin/owner_ignore.rs#L66) |
| When | `^(\w+) rotates the owner key to (\w+)$` | [CLI](../cli/behaviour/gherkin/owner_ignore.rs#L103) |
