# Protocol step catalog

Steps are grouped by the operation or observation they express. The
keywords show where a step can be used. Matchers are listed as registered,
with a link to the Rust binding for each runner.

## Construct bodies and set their fields or sizes

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^((?:an? )?[a-z -]+) in a (group\|direct) channel$` | [Protocol](../behaviour/main.rs) |
| Given | `^its (.+?) (?:is\|are) (.+)$` | [Protocol](../behaviour/main.rs) |
| Given | `^it has (\d+\|the most\|1 more than the most\|the default number of) ([a-z-]+)$` | [Protocol](../behaviour/main.rs) |
| Given | `^its (.+?) (?:has\|have) (\d+\|the most\|1 more than the most) bytes$` | [Protocol](../behaviour/main.rs) |

## Write a body and verify the result

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `the author writes the body` | [Protocol](../behaviour/main.rs) |
| Then | `the protocol accepts the body` | [Protocol](../behaviour/main.rs) |
| Then | `^the protocol refuses the body: "([^"]+)"$` | [Protocol](../behaviour/main.rs) |
| Then | `^the protocol refuses the body: the (.+) (?:is\|are) too large$` | [Protocol](../behaviour/main.rs) |

## Check quorum thresholds

| Keyword | Step or matcher | Binding |
|---|---|---|
| Then | `^(a majority\|two thirds\|unanimity) of (\d+) owners takes (\d+) owners$` | [Protocol](../behaviour/main.rs) |

## Prepare and encode lifecycle statements

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^the creating owner prepares (an archive\|a deletion) statement$` | [Protocol](../behaviour/lifecycle.rs) |
| When | `^a participant prepares (an archive\|a deletion) statement for a direct channel$` | [Protocol](../behaviour/lifecycle.rs) |
| When | `^a replica decodes (the canonical statement\|a statement with a newer version\|a statement with trailing bytes\|a statement above the size limit\|a statement for a direct channel)$` | [Protocol](../behaviour/lifecycle.rs) |
| Then | `^the lifecycle check (succeeds\|rejects a different statement\|rejects a different boundary\|rejects the version\|rejects the encoding\|rejects the size\|rejects the signature\|rejects the observer\|rejects the observer signer\|rejects the direct channel)$` | [Protocol](../behaviour/lifecycle.rs) |

## Verify lifecycle approvals and archive boundaries

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `the creating owner endorses the statement` | [Protocol](../behaviour/lifecycle.rs) |
| When | `^a replica checks the endorsement against (the original statement\|deletion of the same group\|deletion of another group\|an archive at a different boundary)$` | [Protocol](../behaviour/lifecycle.rs) |
| When | `a replica checks the endorsement with a changed authority head` | [Protocol](../behaviour/lifecycle.rs) |
| When | `an observer endorses the statement` | [Protocol](../behaviour/lifecycle.rs) |
| When | `a replica checks an observer approval signed by a different key` | [Protocol](../behaviour/lifecycle.rs) |
| When | `^a replica checks evidence of (the signed\|a different) archive boundary$` | [Protocol](../behaviour/lifecycle.rs) |

## Assemble and verify portable lifecycle proofs

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^a portable (archive(?: with structural ranges)?\|deletion) statement names a (self-owned\|delegated\|inconsistently delegated\|cross-suite\|hybrid) group( with two observers)?$` | [Protocol](../behaviour/lifecycle_proof.rs) |
| Given | `^the proof carries owner history (from\|through\|apart from) the genesis key$` | [Protocol](../behaviour/lifecycle_proof.rs) |
| Given | `^the proof carries (observer\|owner) seat consent to (\w+)(?: from (\w+))?$` | [Protocol](../behaviour/lifecycle_proof.rs) |
| Given | `^the (\w+) endorses the proof as (creating owner\|observer)(?: under (owner history\|a seat transfer))?( for another group)?$` | [Protocol](../behaviour/lifecycle_proof.rs) |
| When | `^a recipient verifies the proof(?: with (a substituted genesis\|a substituted boundary\|stripped structural ranges))?$` | [Protocol](../behaviour/lifecycle_proof.rs) |
| When | `^a recipient reads (a proof for another group\|a proof in a future version\|a proof with trailing bytes\|a proof larger than the limit\|a proof with reversed approvals\|a proof claiming too many approvals)$` | [Protocol](../behaviour/lifecycle_proof.rs) |
| Then | `the portable proof verifies` | [Protocol](../behaviour/lifecycle_proof.rs) |
| Then | `^portable proof verification refuses: "([^"]+)"$` | [Protocol](../behaviour/lifecycle_proof.rs) |

## Envelope signatures and commitments

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^a chat signed with the (classic\|post-quantum\|hybrid\|test) suite$` | [Protocol](../behaviour/signing.rs) |
| When | `the recipient decodes and opens the signed bytes` | [Protocol](../behaviour/signing.rs) |
| Then | `the recipient and sender see the original envelope and suite ID` | [Protocol](../behaviour/signing.rs) |
| Then | `peeking and then verifying gives the same envelope and ID` | [Protocol](../behaviour/signing.rs) |
| Then | `signing again preserves the bytes and ID` | [Protocol](../behaviour/signing.rs) |
| Then | `a different retry key changes the ID` | [Protocol](../behaviour/signing.rs) |
| Then | `both signing paths reject a different signer` | [Protocol](../behaviour/signing.rs) |
| When | `^the recipient opens (a changed payload\|a changed signature\|a signed trailing byte\|the chat with the default registry)$` | [Protocol](../behaviour/signing.rs) |
| Then | `^opening fails with (invalid signature\|noncanonical bytes\|unknown test suite)$` | [Protocol](../behaviour/signing.rs) |
| When | `the signer uses the envelope domain for a transport binding` | [Protocol](../behaviour/signing.rs) |
| Then | `the transport binding has an invalid signature` | [Protocol](../behaviour/signing.rs) |
| When | `a test suite author signs for a classic channel` | [Protocol](../behaviour/signing.rs) |
| When | `^I compute the (classic\|post-quantum\|hybrid) commitment for (two voters\|no voters\|the attachment)$` | [Protocol](../behaviour/signing.rs) |
| Then | `^the commitment bytes are ([0-9a-f]+)$` | [Protocol](../behaviour/signing.rs) |

## Introduction consent

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^Charlie and Bob explicitly trust Alice for one (classic\|post-quantum\|hybrid) introduction$` | [Protocol](../behaviour/introduction.rs) |
| Given | `^(Charlie\|Bob) (accepts without trust\|declines\|trusts another introducer\|answers another request)$` | [Protocol](../behaviour/introduction.rs) |
| Given | `Bob answers a different first approval` | [Protocol](../behaviour/introduction.rs) |
| Given | `^Alice changes the second (recipient\|nonce)$` | [Protocol](../behaviour/introduction.rs) |
| Given | `the introduction has reached its expiry` | [Protocol](../behaviour/introduction.rs) |
| When | `Alice verifies the two signed decisions` | [Protocol](../behaviour/introduction.rs) |
| Then | `^the introduction fails with "([^"]+)"$` | [Protocol](../behaviour/introduction.rs) |
| Then | `each recipient verifies only their own binding and the opposite contact` | [Protocol](../behaviour/introduction.rs) |
| Then | `a different introducer cannot replace the binding` | [Protocol](../behaviour/introduction.rs) |
| Then | `a refusal receipt binds Alice to the exact negative decision` | [Protocol](../behaviour/introduction.rs) |
| Then | `Alice needs the opposite signature for the exact binding and fresh challenge` | [Protocol](../behaviour/introduction.rs) |
| Then | `a coordinator-only version 1 confirmation cannot authorise contact release` | [Protocol](../behaviour/introduction.rs) |
| Then | `the first decision cannot start the second request` | [Protocol](../behaviour/introduction.rs) |
| Then | `Alice cannot open the intended second request with a different salt` | [Protocol](../behaviour/introduction.rs) |
| Then | `only the opposite recipient opens each relayed contact` | [Protocol](../behaviour/introduction.rs) |
| Then | `a signed choice inconsistent with the committed identity prevents disclosure` | [Protocol](../behaviour/introduction.rs) |

## Route hints in introduced contacts

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^route hints are allowed in (both requests\|the first request\|the second request)$` | [Protocol](../behaviour/introduction/route_hints.rs) |
| Given | `^(Charlie\|Bob)'s route hints are (.+)$` | [Protocol](../behaviour/introduction/route_hints.rs) |
| When | `Charlie seals the contact for Bob` | [Protocol](../behaviour/introduction/route_hints.rs) |
| When | `^Charlie's relay is relabelled as version (\d+)$` | [Protocol](../behaviour/introduction/route_hints.rs) |
| Then | `^Bob opens Charlie's contact with (the\|no) route hints$` | [Protocol](../behaviour/introduction/route_hints.rs) |
| Then | `^Charlie's relay is version (\d+)$` | [Protocol](../behaviour/introduction/route_hints.rs) |
| Then | `a changed route hint fails Charlie's signature` | [Protocol](../behaviour/introduction/route_hints.rs) |
| Then | `^the hinted contact is refused: "([^"]+)"$` | [Protocol](../behaviour/introduction/route_hints.rs) |
| Then | `^the hinted contact is refused: the (.+) (?:is\|are) too large$` | [Protocol](../behaviour/introduction/route_hints.rs) |
| Then | `^sealing fails with "([^"]+)"$` | [Protocol](../behaviour/introduction/route_hints.rs) |
| Then | `Bob cannot open Charlie's relay` | [Protocol](../behaviour/introduction/route_hints.rs) |
| Then | `^Bob cannot open Charlie's relay: "([^"]+)"$` | [Protocol](../behaviour/introduction/route_hints.rs) |
| Then | `the first decision starts the second request with route hints allowed` | [Protocol](../behaviour/introduction/route_hints.rs) |
| Given | `^Bob advertises introductions in the (classic\|post-quantum\|hybrid) suite (with\|without) route hints$` | [Protocol](../behaviour/introduction/route_hints.rs) |
| Then | `^Alice opens Bob's advertisement (with\|without) route hints$` | [Protocol](../behaviour/introduction/route_hints.rs) |
| Then | `Bob's advertisement is an introduction frame of version 1` | [Protocol](../behaviour/introduction/route_hints.rs) |
| Then | `^the (request\|advertisement) with route hints opens with route hints$` | [Protocol](../behaviour/introduction/route_hints.rs) |
| Then | `^the (request\|advertisement) with route hints signed in the version 1 domain is refused$` | [Protocol](../behaviour/introduction/route_hints.rs) |
| Then | `^the (request\|advertisement) payload followed by the byte (\d+) is refused$` | [Protocol](../behaviour/introduction/route_hints.rs) |
| Then | `^a build before route hints refuses the (request\|advertisement) with route hints$` | [Protocol](../behaviour/introduction/route_hints.rs) |
| Then | `^this build writes and opens the recorded version 1 (first request\|second request\|contact\|relay\|advertisement)$` | [Protocol](../behaviour/introduction/route_hints.rs) |

## Message addressing and profiles

| Keyword | Step or matcher | Binding |
|---|---|---|
| Then | `^a group chat with (plain text\|a bot mention\|an owner mention\|an everyone mention) (addresses\|skips) (bot\|sibling\|author\|stranger)$` | [Protocol](../behaviour/content.rs) |
| When | `^the author signs "([^"]+)" with mention spans ([0-9., ]+)$` | [Protocol](../behaviour/content.rs) |
| When | `^the author seals and reopens a (PNG\|JPEG\|WebP) avatar containing (maximum PNG\|oversized PNG\|PNG\|JPEG\|WebP) bytes$` | [Protocol](../behaviour/content.rs) |
| When | `^the author seals and reopens a status with (.+) on the (control\|content) chain$` | [Protocol](../behaviour/content.rs) |

## Delegation chains

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `^the owner signs a delegation (to itself\|across suites\|without channels\|with an empty window)$` | [Protocol](../behaviour/delegation.rs) |
| When | `^the recipient checks (0\|1\|2\|the most\|1 more than the most) delegation links at (\d+) ms (.+)$` | [Protocol](../behaviour/delegation.rs) |
| Then | `^the principal is the (owner\|owner's agent)$` | [Protocol](../behaviour/delegation.rs) |
| Then | `^chain verification refuses "([^"]+)"$` | [Protocol](../behaviour/delegation.rs) |

## Check revisions and detachable headers

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^a direct conversation using the (classic\|post-quantum\|hybrid) suite$` | [Protocol](../behaviour/revisions.rs) |
| Then | `removing the ciphertext preserves the signature and message ID` | [Protocol](../behaviour/revisions.rs) |
| Then | `the original ciphertext opens but a changed ciphertext is refused` | [Protocol](../behaviour/revisions.rs) |
| Then | `a fork between two headers at one position survives wire encoding` | [Protocol](../behaviour/revisions.rs) |
| Then | `the detachable version accepts edits and retractions and the operator version refuses both` | [Protocol](../behaviour/revisions.rs) |
| Then | `a retraction with the longest reason needs its visible target` | [Protocol](../behaviour/revisions.rs) |
| Then | `a reason one byte over the limit cannot be sealed` | [Protocol](../behaviour/revisions.rs) |
| Then | `a chat without a detachable commitment cannot use the detachable version` | [Protocol](../behaviour/revisions.rs) |
| When | `^the author edits the chat (at the original time\|at the end of the window)$` | [Protocol](../behaviour/revisions.rs) |
| When | `^the proposed edit is (.+)$` | [Protocol](../behaviour/revisions.rs) |

## Seal content and wrap epoch keys

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^the group uses the (classic\|post-quantum\|hybrid) suite$` | [Protocol](../behaviour/sealing.rs) |
| Then | `two short chats hide the text, have equal ciphertext lengths and open at their positions` | [Protocol](../behaviour/sealing.rs) |
| Then | `the first chat refuses another key, a control key, another author and another position` | [Protocol](../behaviour/sealing.rs) |
| Then | `the control chain refuses a chat and a membership operation` | [Protocol](../behaviour/sealing.rs) |
| Then | `the addressed recipient alone opens the original key bundle` | [Protocol](../behaviour/sealing.rs) |
| Then | `a changed channel, author, position or recipient prevents opening the wrap` | [Protocol](../behaviour/sealing.rs) |
| Then | `changing the first or last encapsulation byte prevents opening the wrap` | [Protocol](../behaviour/sealing.rs) |
| Then | `a signed epoch update with the most wraps fits and survives wire encoding` | [Protocol](../behaviour/sealing.rs) |
| Given | `^a run of (\d+) chats signed with the (classic\|hybrid) suite$` | [Protocol](../behaviour/runs.rs) |
| Then | `each entry of the run opens alone with the ID its sealing gave` | [Protocol](../behaviour/runs.rs) |
| When | `^the recipient opens the third entry with (the proof of the second entry\|its run's first position moved by one\|its run's count changed\|a hash of its path changed\|a changed run signature\|the proof of another run of the author)$` | [Protocol](../behaviour/runs.rs) |
| Then | `opening the run entry fails` | [Protocol](../behaviour/runs.rs) |
| Given | `^the author prepares (no entries\|two chats of version 21\|chats at positions 0 and 2\|more chats than a run holds)$` | [Protocol](../behaviour/runs.rs) |
| When | `the author seals them as a run` | [Protocol](../behaviour/runs.rs) |
| Then | `^the protocol refuses the run: "([^"]+)"$` | [Protocol](../behaviour/runs.rs) |

## Encode and decode sync datagrams

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^(an envelope batch\|a fork\|a summary\|a fetch) of a group channel$` | [Protocol](../behaviour/wire.rs) |
| Given | `^a signed chat of the (classic\|hybrid) suite$` | [Protocol](../behaviour/wire.rs) |
| Given | `^three chats of one (classic\|hybrid) author and one payload that is no envelope$` | [Protocol](../behaviour/wire.rs) |
| Given | `two hybrid key updates that share nine recipients` | [Protocol](../behaviour/wire.rs) |
| Given | `a run of eight hybrid chats` | [Protocol](../behaviour/wire.rs) |
| Given | `^a run of (the most\|1 more than the most) batch entries$` | [Protocol](../behaviour/wire.rs) |
| Given | `^(the most\|1 more than the most) whole envelopes of a batch$` | [Protocol](../behaviour/wire.rs) |
| Given | `a run of 1 more than the most batch signatures` | [Protocol](../behaviour/wire.rs) |
| Given | `a summary of sixteen hybrid authors` | [Protocol](../behaviour/wire.rs) |
| When | `^a peer encodes the message at sync (9\|10\|11)$` | [Protocol](../behaviour/wire.rs) |
| When | `a peer encodes the message at the default sync version` | [Wire](../behaviour/wire.rs) |
| When | `a peer encodes the same message at sync 9` | [Protocol](../behaviour/wire.rs) |
| When | `^a peer encodes the batch at sync (10\|11)$` | [Protocol](../behaviour/wire.rs) |
| When | `^the datagram version byte is (one below the oldest supported sync version\|one above the current sync version)$` | [Protocol](../behaviour/wire.rs) |
| When | `a peer decodes an empty datagram` | [Protocol](../behaviour/wire.rs) |
| When | `a peer tries to encode the message below the oldest supported sync version` | [Protocol](../behaviour/wire.rs) |
| When | `a peer cuts the author from the payload` | [Protocol](../behaviour/wire.rs) |
| When | `a peer encodes the summary at sync 10 and at sync 11` | [Protocol](../behaviour/wire.rs) |
| Then | `the decoded datagram is the original message` | [Protocol](../behaviour/wire.rs) |
| Then | `the datagram starts with that sync version` | [Protocol](../behaviour/wire.rs) |
| Then | `the datagram starts with sync version 11` | [Wire](../behaviour/wire.rs) |
| Then | `the decoded summary has no bare positions` | [Protocol](../behaviour/wire.rs) |
| Then | `every other field of the summary is unchanged` | [Protocol](../behaviour/wire.rs) |
| Then | `the two datagrams agree after the version byte` | [Protocol](../behaviour/wire.rs) |
| Then | `^decoding fails with "([^"]+)"$` | [Protocol](../behaviour/wire.rs) |
| Then | `encoding the datagram fails` | [Protocol](../behaviour/wire.rs) |
| Then | `the cut names the original author` | [Protocol](../behaviour/wire.rs) |
| Then | `the cut and the author key together have the payload length` | [Protocol](../behaviour/wire.rs) |
| Then | `joining the cut with the author restores the payload` | [Protocol](../behaviour/wire.rs) |
| Then | `joining a truncated cut fails` | [Protocol](../behaviour/wire.rs) |
| Then | `the sync 11 batch is shorter than the sync 10 batch by at least two author keys` | [Protocol](../behaviour/wire.rs) |
| Then | `the sync 10 batch is longer by the repeated keys` | [Protocol](../behaviour/wire.rs) |
| Then | `the decoded envelopes are the original run` | [Protocol](../behaviour/wire.rs) |
| Then | `each decoded envelope opens` | [Protocol](../behaviour/wire.rs) |
| Then | `the datagram is shorter than the payloads plus each run signature once` | [Protocol](../behaviour/wire.rs) |
| Then | `decoding the datagram succeeds` | [Protocol](../behaviour/wire.rs) |
| Then | `decoding the datagram fails` | [Protocol](../behaviour/wire.rs) |
| Then | `each author of the sync 11 summary takes at most 120 bytes` | [Protocol](../behaviour/wire.rs) |
| Then | `each author of the sync 10 summary takes more than 2000 bytes` | [Protocol](../behaviour/wire.rs) |
