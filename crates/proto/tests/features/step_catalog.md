# Protocol step catalog

Steps are grouped by the operation or observation they express. The
keywords show where a step can be used. Matchers are listed as registered,
with a link to the Rust binding for each runner.

## Construct bodies and set their fields or sizes

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^((?:an? )?[a-z -]+) in a (group\|direct) channel$` | [Protocol](../behaviour/main.rs#L32) |
| Given | `^its (.+?) (?:is\|are) (.+)$` | [Protocol](../behaviour/main.rs#L37) |
| Given | `^it has (\d+\|the most\|1 more than the most\|the default number of) ([a-z-]+)$` | [Protocol](../behaviour/main.rs#L46) |
| Given | `^its (.+?) (?:has\|have) (\d+\|the most\|1 more than the most) bytes$` | [Protocol](../behaviour/main.rs#L55) |

## Write a body and verify the result

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `the author writes the body` | [Protocol](../behaviour/main.rs#L64) |
| Then | `the protocol accepts the body` | [Protocol](../behaviour/main.rs#L69) |
| Then | `^the protocol refuses the body: "([^"]+)"$` | [Protocol](../behaviour/main.rs#L76) |
| Then | `^the protocol refuses the body: the (.+) (?:is\|are) too large$` | [Protocol](../behaviour/main.rs#L85) |

## Check quorum thresholds

| Keyword | Step or matcher | Binding |
|---|---|---|
| Then | `^(a majority\|two thirds\|unanimity) of (\d+) owners takes (\d+) owners$` | [Protocol](../behaviour/main.rs#L93) |

## Prepare and encode lifecycle statements

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^the creating owner prepares (an archive\|a deletion) statement$` | [Protocol](../behaviour/lifecycle.rs#L84) |
| When | `^a participant prepares (an archive\|a deletion) statement for a direct channel$` | [Protocol](../behaviour/lifecycle.rs#L232) |
| When | `^a replica decodes (the canonical statement\|a statement with a newer version\|a statement with trailing bytes\|a statement above the size limit\|a statement for a direct channel)$` | [Protocol](../behaviour/lifecycle.rs#L256) |
| Then | `^the lifecycle check (succeeds\|rejects a different statement\|rejects a different boundary\|rejects the version\|rejects the encoding\|rejects the size\|rejects the signature\|rejects the observer\|rejects the observer signer\|rejects the direct channel)$` | [Protocol](../behaviour/lifecycle.rs#L283) |

## Verify lifecycle approvals and archive boundaries

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `the creating owner endorses the statement` | [Protocol](../behaviour/lifecycle.rs#L106) |
| When | `^a replica checks the endorsement against (the original statement\|deletion of the same group\|deletion of another group\|an archive at a different boundary)$` | [Protocol](../behaviour/lifecycle.rs#L121) |
| When | `a replica checks the endorsement with a changed authority head` | [Protocol](../behaviour/lifecycle.rs#L154) |
| When | `an observer endorses the statement` | [Protocol](../behaviour/lifecycle.rs#L177) |
| When | `a replica checks an observer approval signed by a different key` | [Protocol](../behaviour/lifecycle.rs#L197) |
| When | `^a replica checks evidence of (the signed\|a different) archive boundary$` | [Protocol](../behaviour/lifecycle.rs#L245) |

## Assemble and verify portable lifecycle proofs

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^a portable (archive(?: with structural ranges)?\|deletion) statement names a (self-owned\|delegated\|inconsistently delegated\|cross-suite\|hybrid) group( with two observers)?$` | [Protocol](../behaviour/lifecycle_proof.rs#L93) |
| Given | `^the proof carries owner history (from\|through\|apart from) the genesis key$` | [Protocol](../behaviour/lifecycle_proof.rs#L195) |
| Given | `^the proof carries (observer\|owner) seat consent to (\w+)(?: from (\w+))?$` | [Protocol](../behaviour/lifecycle_proof.rs#L245) |
| Given | `^the (\w+) endorses the proof as (creating owner\|observer)(?: under (owner history\|a seat transfer))?( for another group)?$` | [Protocol](../behaviour/lifecycle_proof.rs#L280) |
| When | `^a recipient verifies the proof(?: with (a substituted genesis\|a substituted boundary\|stripped structural ranges))?$` | [Protocol](../behaviour/lifecycle_proof.rs#L332) |
| When | `^a recipient reads (a proof for another group\|a proof in a future version\|a proof with trailing bytes\|a proof larger than the limit\|a proof with reversed approvals\|a proof claiming too many approvals)$` | [Protocol](../behaviour/lifecycle_proof.rs#L359) |
| Then | `the portable proof verifies` | [Protocol](../behaviour/lifecycle_proof.rs#L412) |
| Then | `^portable proof verification refuses: "([^"]+)"$` | [Protocol](../behaviour/lifecycle_proof.rs#L417) |
