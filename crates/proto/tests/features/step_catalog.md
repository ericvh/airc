# Protocol step catalog

Steps are grouped by the operation or observation they express. The
keywords show where a step can be used. Matchers are listed as registered,
with a link to the Rust binding for each runner.

## Construct bodies and set their fields or sizes

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^((?:an? )?[a-z -]+) in a (group\|direct) channel$` | [Protocol](../behaviour/main.rs#L30) |
| Given | `^its (.+?) (?:is\|are) (.+)$` | [Protocol](../behaviour/main.rs#L35) |
| Given | `^it has (\d+\|the most\|1 more than the most\|the default number of) ([a-z-]+)$` | [Protocol](../behaviour/main.rs#L44) |
| Given | `^its (.+?) (?:has\|have) (\d+\|the most\|1 more than the most) bytes$` | [Protocol](../behaviour/main.rs#L53) |

## Write a body and verify the result

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `the author writes the body` | [Protocol](../behaviour/main.rs#L62) |
| Then | `the protocol accepts the body` | [Protocol](../behaviour/main.rs#L67) |
| Then | `^the protocol refuses the body: "([^"]+)"$` | [Protocol](../behaviour/main.rs#L74) |
| Then | `^the protocol refuses the body: the (.+) (?:is\|are) too large$` | [Protocol](../behaviour/main.rs#L83) |

## Check quorum thresholds

| Keyword | Step or matcher | Binding |
|---|---|---|
| Then | `^(a majority\|two thirds\|unanimity) of (\d+) owners takes (\d+) owners$` | [Protocol](../behaviour/main.rs#L91) |

## Prepare and encode lifecycle statements

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^the creating owner prepares (an archive\|a deletion) statement$` | [Protocol](../behaviour/lifecycle.rs#L80) |
| When | `^a participant prepares (an archive\|a deletion) statement for a direct channel$` | [Protocol](../behaviour/lifecycle.rs#L228) |
| When | `^a replica decodes (the canonical statement\|a statement with a newer version\|a statement with trailing bytes\|a statement above the size limit\|a statement for a direct channel)$` | [Protocol](../behaviour/lifecycle.rs#L252) |
| Then | `^the lifecycle check (succeeds\|rejects a different statement\|rejects a different boundary\|rejects the version\|rejects the encoding\|rejects the size\|rejects the signature\|rejects the observer\|rejects the observer signer\|rejects the direct channel)$` | [Protocol](../behaviour/lifecycle.rs#L279) |

## Verify lifecycle approvals and archive boundaries

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `the creating owner endorses the statement` | [Protocol](../behaviour/lifecycle.rs#L102) |
| When | `^a replica checks the endorsement against (the original statement\|deletion of the same group\|deletion of another group\|an archive at a different boundary)$` | [Protocol](../behaviour/lifecycle.rs#L117) |
| When | `a replica checks the endorsement with a changed authority head` | [Protocol](../behaviour/lifecycle.rs#L150) |
| When | `an observer endorses the statement` | [Protocol](../behaviour/lifecycle.rs#L173) |
| When | `a replica checks an observer approval signed by a different key` | [Protocol](../behaviour/lifecycle.rs#L193) |
| When | `^a replica checks evidence of (the signed\|a different) archive boundary$` | [Protocol](../behaviour/lifecycle.rs#L241) |
