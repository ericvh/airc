# Runtime step catalog

Steps are grouped by the operation or observation they express. The
keywords show where a step can be used. Matchers are listed as registered,
with a link to the Rust binding for each runner.

## Set send limits and queue datagrams

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `the driver has a send limit of {int}` | [Runtime](../behaviour/outbox.rs) |
| When | `^the driver queues (datagram [0-9]+\|datagrams [0-9]+(?:, [0-9]+)* and [0-9]+)( to one peer)?(, each of the bytes in flight per peer)?$` | [Runtime](../behaviour/outbox.rs) |
| Then | `^the driver has admitted (datagram [0-9]+\|datagrams [0-9]+(?:, [0-9]+)* and [0-9]+ in order)$` | [Runtime](../behaviour/outbox.rs) |
| Then | `^(datagrams are\|no datagrams are) waiting$` | [Runtime](../behaviour/outbox.rs) |
| Then | `^(no\|one\|[0-9]+) datagrams? (?:has\|have) been dropped$` | [Runtime](../behaviour/outbox.rs) |

## Finish sends and clear waiting datagrams

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `^the transport finishes sending (datagram [0-9]+\|datagrams [0-9]+(?:, [0-9]+)* and [0-9]+)$` | [Runtime](../behaviour/outbox.rs) |
| When | `the driver checks the queue for sends it can start` | [Runtime](../behaviour/outbox.rs) |
| When | `the driver clears the waiting datagrams` | [Runtime](../behaviour/outbox.rs) |
| Then | `the send of datagram {int} is still in progress` | [Runtime](../behaviour/outbox.rs) |

## Observe send deadlines and cancellation

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `^the clock reaches (just before \|halfway to )?the send deadline for datagram ([0-9]+)$` | [Runtime](../behaviour/outbox.rs) |
| Then | `the send of datagram {int} is cancelled` | [Runtime](../behaviour/outbox.rs) |

## Journal files and rehearsal

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^the journal is (missing\|current\|version \d+)$` | [Runtime](../behaviour/journal.rs) |
| When | `I rehearse the journal upgrade` | [Runtime](../behaviour/journal.rs) |
| Then | `^rehearsal finds (no journal\|the current version\|version \d+)$` | [Runtime](../behaviour/journal.rs) |
| Then | `^rehearsal predicts (no backup\|journal\.db\.v\d+)$` | [Runtime](../behaviour/journal.rs) |
| Then | `the journal is unchanged with no upgrade copy or scratch directory` | [Runtime](../behaviour/journal.rs) |
| Given | `^a rehearsal directory with (a held lock\|an unlocked file\|no lock file)$` | [Runtime](../behaviour/journal.rs) |
| When | `I clean up stale rehearsals` | [Runtime](../behaviour/journal.rs) |
| Then | `^the rehearsal directory is (kept\|removed)$` | [Runtime](../behaviour/journal.rs) |
| When | `I open the journal` | [Runtime](../behaviour/journal.rs) |
| Then | `the journal opens at the current version` | [Runtime](../behaviour/journal.rs) |
| Then | `the backup keeps journal version {int}` | [Runtime](../behaviour/journal.rs) |
| Given | `^a journal containing (an invalid record\|a corrupt suffix\|a flat file\|a legacy sibling)$` | [Runtime](../behaviour/journal.rs) |
| Then | `^opening reports a (malformed journal\|store error)$` | [Runtime](../behaviour/journal.rs) |
| When | `^the driver records (an envelope\|a fork\|a renewal\|all three kinds together\|nothing)$` | [Runtime](../behaviour/journal.rs) |
| Then | `the journal tail has {int} record(s)` | [Runtime](../behaviour/journal.rs) |
| Then | `the journal tail matches the driver records in order` | [Runtime](../behaviour/journal.rs) |
| When | `the journal refuses the second write of the next mixed batch` | [Runtime](../behaviour/journal.rs) |
| Then | `the driver reports the refused write` | [Runtime](../behaviour/journal.rs) |

## Recorded history

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^journal (\d+) with checkpoint (\d+) and a later message( saved in its row)?$` | [Runtime](../behaviour/journal/history.rs) |
| Then | `the original checkpoint and one later message survive` | [Runtime](../behaviour/journal/history.rs) |
| Then | `the envelopes have versions 22, 21 and 21` | [Runtime](../behaviour/journal/history.rs) |
| Then | `the old vote repeats and a competing vote is refused` | [Runtime](../behaviour/journal/history.rs) |
| When | `I checkpoint the restored node` | [Runtime](../behaviour/journal/history.rs) |
| Then | `the journal holds a current checkpoint` | [Runtime](../behaviour/journal/history.rs) |
| When | `I pin an owner and learn its recovery after a checkpoint` | [Runtime](../behaviour/journal/history.rs) |
| Then | `the recovered owner and replica survive restart` | [Runtime](../behaviour/journal/history.rs) |
| Given | `a driver recording a new group` | [Runtime](../behaviour/journal/history.rs) |
| When | `the driver records {int} messages beyond the minimum interval per round for {int} rounds with a restart after each` | [Runtime](../behaviour/journal/history.rs) |
| Then | `the database stays below three times the held bytes and the WAL within one MiB` | [Runtime](../behaviour/journal/history.rs) |
| When | `the driver sets the retention cutoff to {int}` | [Runtime](../behaviour/journal/history.rs) |
| Then | `the restored retention cutoff is {int}` | [Runtime](../behaviour/journal/history.rs) |
| When | `the driver records two chats with a retention cutoff of {int} between them` | [Runtime](../behaviour/journal/history.rs) |
| Then | `both chats after the cutoff survive in order` | [Runtime](../behaviour/journal/history.rs) |
| When | `^the driver records up to one before the (minimum\|proportional) checkpoint interval$` | [Runtime](../behaviour/journal/history.rs) |
| Then | `all messages since the checkpoint remain in the tail` | [Runtime](../behaviour/journal/history.rs) |
| When | `the driver records one more chat` | [Runtime](../behaviour/journal/history.rs) |
| When | `the driver records a chat with its ID` | [Runtime](../behaviour/journal/history.rs) |
| Then | `the journal tail names the chat's row` | [Runtime](../behaviour/journal/history.rs) |
| Then | `the chat's row leaves out its author's key, which a row of the channel holds` | [Runtime](../behaviour/journal/history.rs) |
| Then | `the next checkpoint writes no row for the chat` | [Runtime](../behaviour/journal/history.rs) |
| Then | `the chat survives` | [Runtime](../behaviour/journal/history.rs) |
| When | `SQLite refuses to clear the tail on the next chat` | [Runtime](../behaviour/journal/history.rs) |
| Then | `the driver reports the checkpoint failure` | [Runtime](../behaviour/journal/history.rs) |
| Then | `reopening recovers the preceding checkpoint and tail` | [Runtime](../behaviour/journal/history.rs) |
| When | `a reader blocks compaction of a new checkpoint` | [Runtime](../behaviour/journal/history.rs) |
| Then | `background compaction eventually truncates the WAL after the reader leaves` | [Runtime](../behaviour/journal/history.rs) |

## Checkpoint privacy

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `a checkpoint containing a sealed chat` | [Runtime](../behaviour/journal/removal.rs) |
| Then | `the journal contains the chat ciphertext` | [Runtime](../behaviour/journal/removal.rs) |
| When | `the author retracts the chat through the driver` | [Runtime](../behaviour/journal/removal.rs) |
| When | `I finish compaction` | [Runtime](../behaviour/journal/removal.rs) |
| When | `I close the journal` | [Runtime](../behaviour/journal/removal.rs) |
| Then | `no 16-byte sequence of the ciphertext remains in the database or WAL` | [Runtime](../behaviour/journal/removal.rs) |
| Then | `only the message header survives restart` | [Runtime](../behaviour/journal/removal.rs) |
| Given | `journal 28 with a clear moderation notice` | [Runtime](../behaviour/journal/removal.rs) |
| Then | `^the clear reason is (present\|absent) in the live journal$` | [Runtime](../behaviour/journal/removal.rs) |
| When | `I replace the clear notices twice` | [Runtime](../behaviour/journal/removal.rs) |
| Then | `the sealed checkpoint restores the original notice` | [Runtime](../behaviour/journal/removal.rs) |
| Then | `the old backup alone contains the clear reason after copying` | [Runtime](../behaviour/journal/removal.rs) |

## Copy journal files at power loss during deletion

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `a journal holding a message in a group to delete and in an unrelated group` | [Runtime](../behaviour/journal/power_loss.rs) |
| When | `the owner deletes the group through the driver while a reader holds the database` | [Runtime](../behaviour/journal/power_loss.rs) |
| When | `the reader leaves and I finish compaction` | [Runtime](../behaviour/journal/power_loss.rs) |
| Given | `^copies of the database (.+) with the log (.+) cut at (.+)$` | [Runtime](../behaviour/journal/power_loss.rs) |
| When | `I reopen each copy` | [Runtime](../behaviour/journal/power_loss.rs) |
| When | `I resume cleanup in each copy` | [Runtime](../behaviour/journal/power_loss.rs) |
| Then | `every copy keeps the unrelated group` | [Runtime](../behaviour/journal/power_loss.rs) |
| Then | `every copy that inspection reports deleted holds the tombstone` | [Runtime](../behaviour/journal/power_loss.rs) |
| Then | `^the group is open in (no\|some\|all) copies and deleted in (no\|some\|all) copies$` | [Runtime](../behaviour/journal/power_loss.rs) |
| Then | `^cleanup is pending in (no\|some\|all) deleted copies and complete in (no\|some\|all)$` | [Runtime](../behaviour/journal/power_loss.rs) |
| Then | `every open copy reads the message and accepts the same proof again` | [Runtime](../behaviour/journal/power_loss.rs) |
| Then | `every deleted copy refuses reads of the group and accepts the same proof again` | [Runtime](../behaviour/journal/power_loss.rs) |
| Then | `no copy with cleanup complete holds a 16-byte sequence of the deleted ciphertext` | [Runtime](../behaviour/journal/power_loss.rs) |
| Then | `no copy holds a 16-byte sequence of the deleted ciphertext` | [Runtime](../behaviour/journal/power_loss.rs) |

## Coordinate an introduction

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `Alice starts an introduction for Charlie then Bob expiring at 100 ms` | [Runtime](../behaviour/journal/introduction.rs) |
| Given | `^(Charlie\|Bob) (accepts\|declines\|accepts without trust) at (\d+) ms$` | [Runtime](../behaviour/journal/introduction.rs) |
| When | `^(Charlie\|Bob) (accepts\|declines\|accepts without trust) at (\d+) ms$` | [Runtime](../behaviour/journal/introduction.rs) |
| When | `Alice checkpoints, compacts and restarts at {int} ms` | [Runtime](../behaviour/journal/introduction.rs) |
| Then | `^only (Charlie\|Bob) has a pending request$` | [Runtime](../behaviour/journal/introduction.rs) |
| Then | `both recipients verify the committed bindings` | [Runtime](../behaviour/journal/introduction.rs) |
| Then | `^the exchange remains (declined\|withdrawn\|expired\|committed with delivery closed)$` | [Runtime](../behaviour/journal/introduction.rs) |
| Then | `the coordinator requires explicit trust` | [Runtime](../behaviour/journal/introduction.rs) |
| Given | `the journal refuses the next introduction update` | [Runtime](../behaviour/journal/introduction.rs) |
| Then | `the failed write yields no bindings` | [Runtime](../behaviour/journal/introduction.rs) |
| Then | `the journal and WAL contain neither recipient key nor the first request nonce` | [Runtime](../behaviour/journal/introduction.rs) |
| When | `Alice repeats the start with the original inputs at {int} ms` | [Runtime](../behaviour/journal/introduction.rs) |
| When | `the journal places Alice on a signing hold` | [Runtime](../behaviour/journal/introduction.rs) |
| When | `Alice releases the signing hold` | [Runtime](../behaviour/journal/introduction.rs) |
| Then | `the hold prevents issuing bindings` | [Runtime](../behaviour/journal/introduction.rs) |
| When | `Alice resumes the introduction at {int} ms` | [Runtime](../behaviour/journal/introduction.rs) |
| When | `Charlie's withdrawal wins while Bob's approval is being saved` | [Runtime](../behaviour/journal/introduction.rs) |
| Then | `a changed recipient or deadline cannot reuse the exchange key` | [Runtime](../behaviour/journal/introduction.rs) |
| Then | `another exchange cannot resume a copied row` | [Runtime](../behaviour/journal/introduction.rs) |
| Given | `the same journal holds Charlie's request behind a page of unrelated rows` | [Runtime](../behaviour/journal/introduction.rs) |
| When | `both participants lose their handles and reopen the journal` | [Runtime](../behaviour/journal/introduction.rs) |
| Then | `Charlie can find only the request and Alice only the exchange` | [Runtime](../behaviour/journal/introduction.rs) |
| Then | `neither saved handle can recreate a missing row` | [Runtime](../behaviour/journal/introduction.rs) |

## Decide and recover a private introduction

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `Charlie saves a private request from Alice` | [Runtime](../behaviour/journal/recipient.rs) |
| Given | `^Charlie saves a (Classic\|Post-Quantum\|Hybrid) request from Alice$` | [Runtime](../behaviour/journal/recipient.rs) |
| When | `Charlie silently dismisses the request` | [Runtime](../behaviour/journal/recipient.rs) |
| When | `Charlie declines the saved request` | [Runtime](../behaviour/journal/recipient.rs) |
| Then | `reopening or accepting the request cannot change the closed response` | [Runtime](../behaviour/journal/recipient.rs) |
| Then | `Charlie cannot approve with a different trusted key` | [Runtime](../behaviour/journal/recipient.rs) |
| Then | `Charlie cannot offer a private identity on the primary endpoint` | [Runtime](../behaviour/journal/recipient.rs) |
| When | `Charlie's journal refuses to save the approval` | [Runtime](../behaviour/journal/recipient.rs) |
| Then | `Charlie still has a pending request after restart` | [Runtime](../behaviour/journal/recipient.rs) |
| Given | `Charlie is a delegated agent` | [Runtime](../behaviour/journal/recipient.rs) |
| Then | `Charlie must have the owner's permission for this request and contact` | [Runtime](../behaviour/journal/recipient.rs) |
| Then | `the agent can retry the same decision after restart without a second permission` | [Runtime](../behaviour/journal/recipient.rs) |
| Given | `Charlie approves using Cedar and Alice obtains both approvals` | [Runtime](../behaviour/journal/recipient.rs) |
| When | `Charlie withdraws locally before receiving the binding` | [Runtime](../behaviour/journal/recipient.rs) |
| Then | `a stale withdrawal cannot claim to have closed a committed exchange` | [Runtime](../behaviour/journal/recipient/receipt.rs) |
| Then | `restoring Alice before the withdrawal cannot make Bob release his contact` | [Runtime](../behaviour/journal/recipient/receipt.rs) |
| Then | `Alice refuses delivery after Charlie restores the earlier approval` | [Runtime](../behaviour/journal/recipient/receipt.rs) |
| Then | `Alice refuses Charlie's earlier answer to Bob's new challenge` | [Runtime](../behaviour/journal/recipient/receipt.rs) |
| Then | `a signing hold or a concurrent block stops Charlie answering Alice` | [Runtime](../behaviour/journal/recipient/receipt.rs) |
| Then | `Alice cannot confirm at the deadline or after restart with an earlier clock` | [Runtime](../behaviour/journal/recipient/receipt.rs) |
| Then | `Alice records expiry while held and cannot resume delivery after clock reversal` | [Runtime](../behaviour/journal/recipient/receipt.rs) |
| Then | `a hold delays the receipt and each refusal needs its own proof` | [Runtime](../behaviour/journal/recipient/receipt.rs) |
| Given | `Alice has sent Bob the second request and awaits his decision` | [Runtime](../behaviour/journal/recipient/receipt.rs) |
| Then | `each failed journal write leaves the refusal safe to retry after restart` | [Runtime](../behaviour/journal/recipient/receipt.rs) |
| Then | `Alice can prove closure to Charlie but cannot confirm Bob's request` | [Runtime](../behaviour/journal/recipient/receipt.rs) |
| When | `Alice upgrades a version 35 journal closed by Charlie's withdrawal and restarts` | [Runtime](../behaviour/journal/recipient/receipt.rs) |
| When | `Alice and Charlie upgrade their pending journals from version 35` | [Runtime](../behaviour/journal/recipient/receipt.rs) |
| Then | `the restarted recipient refuses the late binding and can retry the withdrawal` | [Runtime](../behaviour/journal/recipient.rs) |
| Then | `an earlier confirmation does not answer a fresh challenge after restart` | [Runtime](../behaviour/journal/recipient.rs) |
| Then | `the wrong binding cannot authorise a release` | [Runtime](../behaviour/journal/recipient.rs) |
| When | `Charlie observes the exclusive deadline` | [Runtime](../behaviour/journal/recipient.rs) |
| Then | `a fresh confirmation cannot revive expired consent after restart` | [Runtime](../behaviour/journal/recipient.rs) |
| When | `both recipients restart and exchange their sealed contacts twice` | [Runtime](../behaviour/journal/recipient.rs) |
| When | `the local handoffs are lost and both recipients restart without redelivery` | [Runtime](../behaviour/journal/recipient.rs) |
| Then | `Bob knows only Cedar's chosen contact and Cedar knows Bob's` | [Runtime](../behaviour/journal/recipient.rs) |
| Then | `Bob and Cedar can read their new direct message but Alice and Charlie cannot` | [Runtime](../behaviour/journal/recipient.rs) |
| When | `Charlie withdraws while signing is held` | [Runtime](../behaviour/journal/recipient.rs) |
| When | `Charlie blocks Alice and restarts` | [Runtime](../behaviour/journal/recipient.rs) |
| Then | `a new request from Alice is blocked without recording it` | [Runtime](../behaviour/journal/recipient.rs) |
| Then | `a new request from Dana can still be considered` | [Runtime](../behaviour/journal/recipient.rs) |
| When | `Charlie blocks Alice while the sealed contact is being saved` | [Runtime](../behaviour/journal/recipient.rs) |
| Then | `the blocked recipient cannot release a contact after restart` | [Runtime](../behaviour/journal/recipient.rs) |

## Share route hints in an introduction

Route hints and Shares take `none` or a quoted list of relay URLs.

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^Alice introduces Charlie then Bob in requests of version (1\|2)$` | [Runtime](../behaviour/journal/recipient/hints.rs) |
| When | `the recipients accept with these choices:` (Recipient, Identity, Shares) | [Runtime](../behaviour/journal/recipient/hints.rs) |
| When | `both recipients exchange their contacts` | [Runtime](../behaviour/journal/recipient/hints.rs) |
| When | `both recipients restart and recover the contacts they received` | [Runtime](../behaviour/journal/recipient/hints.rs) |
| Then | `these relays were released:` (Sender, Relay version) | [Runtime](../behaviour/journal/recipient/hints.rs) |
| Then | `the recipients hold these contacts:` (Recipient, Contact of, Route hints) | [Runtime](../behaviour/journal/recipient/hints.rs) |
| Then | `^Cedar's installed contact keeps the route hints (.+)$` | [Runtime](../behaviour/journal/recipient/hints.rs) |
| Then | `Charlie cannot share route hints even with his owner's permission` | [Runtime](../behaviour/journal/recipient/hints.rs) |
| Then | `^Charlie's retried acceptance must share (.+)$` | [Runtime](../behaviour/journal/recipient/hints.rs) |
| Then | `the journals hold the rows the previous build wrote for this exchange` | [Runtime](../behaviour/journal/recipient/hints.rs) |
| Given | `the journals that the previous build wrote for this exchange at version 40` | [Runtime](../behaviour/journal/recipient/hints.rs) |
| When | `the recipients and Alice open their journals` | [Runtime](../behaviour/journal/recipient/hints.rs) |
| Then | `each journal is at the current version with its rows unchanged and a copy of version 40` | [Runtime](../behaviour/journal/recipient/hints.rs) |
