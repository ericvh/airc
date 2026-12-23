@durable_lifecycle_receipt
Feature: Record lifecycle decisions and authority evidence

  A receipt record is installed after the journal commits it.
  Checkpoint replay preserves the proof and scoped authority evidence.

  Rule: A verified receipt persists across later owner changes

    Scenario Outline: Preparation leaves a deletion unrecorded and replay preserves its receipt
      Given Alice creates a channel
      And the replica pins Alice's owner enrollment with Olive as recovery signer
      And the lifecycle statement deletes the group
      When Alice approves the lifecycle statement as the creating owner under the owner enrollment
      And the parties package the portable lifecycle proof with owner history as "deletion"
      And Alice prepares receipt of "deletion"
      Then the receipt check succeeds
      And the replica for Alice holds no selected lifecycle proof
      When the prepared receipt is replayed after commit
      Then the replica for Alice selects "deletion"
      Given the replica learns that <authority> <change> owner signing authority to Cara
      When Alice restarts from the checkpoint
      Then the replica for Alice selects "deletion"
      When Alice checks the portable lifecycle proof "deletion"
      Then the receipt check refuses the signer
      When Alice prepares receipt of "deletion"
      Then the receipt check succeeds
      And the retry prepares no new receipt record

      Examples:
        | authority | change    |
        | Alice     | rotated   |
        | Olive     | recovered |

    Scenario: New authority can renew a receipt for the same deletion
      Given Alice creates a channel
      And the replica pins Alice's owner enrollment with Olive as recovery signer
      And the lifecycle statement deletes the group
      When Alice approves the lifecycle statement as the creating owner under the owner enrollment
      And the parties package the portable lifecycle proof with owner history as "original"
      And Alice prepares receipt of "original"
      And the prepared receipt is replayed after commit
      Given the replica learns that Alice rotated owner signing authority to Cara
      And the lifecycle statement deletes the group
      When Cara approves the lifecycle statement as the creating owner under the latest owner history
      And the parties package the portable lifecycle proof with owner history as "renewed"
      And Alice prepares receipt of "renewed"
      And the prepared receipt is replayed after commit
      And Alice restarts from the checkpoint
      Then the replica for Alice selects "renewed"
      When Alice prepares receipt of "original"
      Then the receipt check refuses the signer
      When the prepared receipt is replayed after commit
      Then the replica for Alice selects "renewed"

    Scenario: Renewing an archive after owner recovery reconciles different receipt orders
      Given Alice creates a channel
      And Ben joins as a reader
      And Alice sends "After genesis"
      And the replicas synchronize
      And the replica for Alice pins Alice's owner enrollment with Olive as recovery signer
      And the replica for Ben pins Alice's owner enrollment with Olive as recovery signer
      And the lifecycle statement archives the group at genesis
      When Alice approves the lifecycle statement as the creating owner under the owner enrollment
      And the parties package the portable lifecycle proof with owner history as "original"
      And Alice prepares receipt of "original"
      And the prepared receipt is replayed after commit
      Then the replica for Alice selects "original"
      Given the replica for Alice learns that Olive recovered owner signing authority to Cara
      And the replica for Ben learns that Olive recovered owner signing authority to Cara from enrollment
      When Alice restarts from the checkpoint
      Then the replica for Alice selects "original"
      And Alice reads no messages
      When Ben prepares receipt of "original"
      Then the receipt check refuses the signer
      When the prepared receipt is replayed after commit
      Then the replica for Ben holds no selected lifecycle proof
      And Ben reads these messages: "After genesis"
      Given the lifecycle statement archives the group at genesis
      When Cara approves the lifecycle statement as the creating owner under the latest owner history
      And the parties package the portable lifecycle proof with owner history as "renewed"
      And Alice prepares receipt of "renewed"
      And the prepared receipt is replayed after commit
      And Ben prepares receipt of "renewed"
      And the prepared receipt is replayed after commit
      And Alice restarts from the checkpoint
      And Ben restarts from the checkpoint
      Then the replica for Alice selects "renewed"
      And the replica for Ben selects "renewed"
      And Alice reads no messages
      And Ben reads no messages

  Rule: Deletion takes precedence and archives prefer complete evidence

    Scenario: Two verified archive cuts give the same decision in either receipt order
      Given Alice creates a channel
      And Ben and Cara join as readers
      And the replicas synchronize
      And the lifecycle statement archives the group at genesis
      When Alice approves the lifecycle statement as the creating owner
      And the parties package the portable lifecycle proof as "initial archive"
      And Alice sends "Final report"
      And the replicas synchronize
      Given the lifecycle statement archives the group as held by Alice
      When Alice approves the lifecycle statement as the creating owner
      And the parties package the portable lifecycle proof as "later archive"
      And Ben prepares receipt of "initial archive"
      And the prepared receipt is replayed after commit
      And Ben prepares receipt of "later archive"
      And the prepared receipt is replayed after commit
      And Cara prepares receipt of "later archive"
      And the prepared receipt is replayed after commit
      And Cara prepares receipt of "initial archive"
      And the prepared receipt is replayed after commit
      Then the replica for Ben selects the lower archive commitment of "initial archive" and "later archive"
      And the replica for Cara selects the lower archive commitment of "initial archive" and "later archive"

    Scenario: Deletion takes precedence in either receipt order
      Given Alice creates a channel
      And Ben joins as a reader
      And the replicas synchronize
      And the lifecycle statement deletes the group
      When Alice approves the lifecycle statement as the creating owner
      And the parties package the portable lifecycle proof as "deletion"
      And Alice prepares receipt of "deletion"
      And the prepared receipt is replayed after commit
      Given the lifecycle statement archives the group at genesis
      When Alice approves the lifecycle statement as the creating owner
      And the parties package the portable lifecycle proof as "archive"
      And Alice prepares receipt of "archive"
      And the prepared receipt is replayed after commit
      Then the replica for Alice selects "deletion"
      When Ben prepares receipt of "archive"
      And the prepared receipt is replayed after commit
      Then the replica for Ben selects "archive"
      When Ben prepares receipt of "deletion"
      And the prepared receipt is replayed after commit
      Then the replica for Ben selects "deletion"

    Scenario: An archive can finish checking its boundary after backfill
      Given Alice creates a channel
      When Ben follows the channel without a grant
      Given the lifecycle statement archives the group at genesis
      When Alice approves the lifecycle statement as the creating owner
      And the parties package the portable lifecycle proof as "archive"
      And Ben prepares receipt of "archive"
      Then the receipt check succeeds
      When the prepared receipt is replayed after commit
      Then the replica for Ben awaits history for "archive"
      And the replica for Ben holds no selected lifecycle proof
      When Ben restarts from the checkpoint
      Then the replica for Ben awaits history for "archive"
      Given Alice admits Ben as a reader
      And the replicas synchronize
      When Ben prepares receipt of "archive"
      And the prepared receipt is replayed after commit
      Then the receipt check succeeds
      And the replica for Ben selects "archive"
      And the replica for Ben holds no pending archive

    Scenario: An incomplete preferred archive leaves a verified archive selected until the boundary checks
      Given Alice creates a channel
      And Ben joins as a reader
      And the replicas synchronize
      And the lifecycle statement archives the group at genesis using heads only
      When Alice approves the lifecycle statement as the creating owner
      And the parties package the portable lifecycle proof as "initial archive"
      And Ben prepares receipt of "initial archive"
      And the prepared receipt is replayed after commit
      And Ben loses contact with the other replicas
      And Alice sends "Final report"
      Given the lifecycle statement archives the group as held by Alice
      When Alice approves the lifecycle statement as the creating owner
      And the parties package the portable lifecycle proof as "pending archive"
      And Ben prepares receipt of "pending archive"
      And the prepared receipt is replayed after commit
      Then the replica for Ben selects "initial archive"
      And the replica for Ben awaits history for "pending archive"
      When the network reconnects
      And the replicas synchronize
      Then Ben reads no messages
      When Ben prepares receipt of "pending archive"
      And the prepared receipt is replayed after commit
      Then the replica for Ben selects "pending archive"
      And the replica for Ben holds no pending archive
      And Ben reads these messages: "Final report"

    Scenario: A pending archive uses current approval on promotion
      Given Alice creates a channel
      When Ben follows the channel without a grant
      Given the replica for Ben pins Alice's owner enrollment with Olive as recovery signer
      And the lifecycle statement archives the group at genesis
      When Alice approves the lifecycle statement as the creating owner under the owner enrollment
      And the parties package the portable lifecycle proof with owner history as "old archive"
      And Ben prepares receipt of "old archive"
      And the prepared receipt is replayed after commit
      Then the replica for Ben awaits history for "old archive"
      Given the replica for Ben learns that Alice rotated owner signing authority to Cara
      And the lifecycle statement archives the group at genesis
      When Cara approves the lifecycle statement as the creating owner under the latest owner history
      And the parties package the portable lifecycle proof with owner history as "renewed archive"
      And Ben prepares receipt of "renewed archive"
      And the prepared receipt is replayed after commit
      Then the replica for Ben awaits history for "renewed archive"
      Given the replica for Ben learns that Cara rotated owner signing authority to Dan
      And Alice admits Ben as a reader
      And the replicas synchronize
      When Ben prepares receipt of "renewed archive"
      Then the receipt check refuses the signer
      When the prepared receipt is replayed after commit
      Then the replica for Ben holds no pending archive
      And the replica for Ben holds no selected lifecycle proof

    Scenario: A pending archive is discarded when held history contradicts it
      Given Alice creates a channel
      And Ben joins as a reader
      And the replicas synchronize
      When Ben loses contact with the other replicas
      And Alice sends "Plan"
      Given the lifecycle statement archives the group as held by Alice
      When Alice approves the lifecycle statement as the creating owner
      And the parties package the portable lifecycle proof as "different branch"
      And Ben prepares receipt of "different branch"
      And the prepared receipt is replayed after commit
      Then the replica for Ben awaits history for "different branch"
      When Ben receives a different signed entry at the position of "Plan" from Alice
      And Ben prepares receipt of "different branch"
      Then the receipt check refuses the held archive history
      When the prepared receipt is replayed after commit
      Then the replica for Ben holds no selected lifecycle proof
      And the replica for Ben holds no pending archive

  Rule: A refused decision can still carry scoped authority evidence

    Scenario: A newer owner path survives refusal because an observer's approval is stale
      Given Alice creates a channel with Helen as a permanent observer
      When Ben follows the channel without a grant
      Given the replica for Ben pins Alice's owner enrollment with Olive as recovery signer
      And the lifecycle statement archives the group at genesis
      When Alice approves the lifecycle statement as the creating owner
      And the parties package the portable lifecycle proof as "old archive"
      Given the replica for Ben learns that Alice rotated owner signing authority to Cara
      And the replicas synchronize
      When Helen transfers the seat to Inez
      And the replicas synchronize
      Given the lifecycle statement deletes the group
      When Cara approves the lifecycle statement as the creating owner under the latest owner history
      And Helen approves the lifecycle statement as observer Helen
      And the parties package the portable lifecycle proof with owner history as "stale observer"
      And Alice prepares receipt of "stale observer"
      Then the receipt check refuses the signer
      When the prepared receipt is replayed after commit
      And Alice restarts from the checkpoint
      Then the replica for Alice holds no selected lifecycle proof
      And the replica for Alice holds no pending archive
      When Alice prepares receipt of "old archive"
      Then the receipt check refuses the signer

    Scenario: Conflicting detached observer transfers survive a checkpoint before any channel entries arrive
      Given Alice creates a channel with Helen as a permanent observer
      And the replicas synchronize
      When Ben follows the channel without a grant
      And Helen transfers the seat to Inez
      Given Helen and Inez endorse matching lifecycle evidence for Helen's seat
      And the lifecycle statement deletes the group
      When Alice approves the lifecycle statement as the creating owner
      And Inez approves the lifecycle statement as observer Helen under the seat transfer to Inez
      And the parties package the portable lifecycle proof as "first"
      And Ben prepares receipt of "first"
      Then the receipt check succeeds
      When the prepared receipt is replayed after commit
      Given the earlier detached lifecycle transfers are set aside
      And Helen and Inez endorse conflicting lifecycle evidence for Helen's seat
      And the lifecycle statement deletes the group
      When Alice approves the lifecycle statement as the creating owner
      And Inez approves the lifecycle statement as observer Helen under the seat transfer to Inez
      And the parties package the portable lifecycle proof as "conflict"
      And Ben prepares receipt of "conflict"
      Then the receipt check refuses the signer
      When the prepared receipt is replayed after commit
      And Ben restarts from the checkpoint
      Then the replica for Ben selects "first"
      And the replica for Ben holds no channel entries
      When Ben checks the portable lifecycle proof "first"
      Then the receipt check refuses the signer


    Scenario: A durable observer move reserves its successor key across later creator proofs
      Given Alice creates a channel with Helen as a permanent observer
      And the replicas synchronize
      When Ben follows the channel without a grant
      And Helen transfers the seat to Inez
      Given Helen and Inez endorse matching lifecycle evidence for Helen's seat
      And the lifecycle statement deletes the group
      When Alice approves the lifecycle statement as the creating owner
      And Inez approves the lifecycle statement as observer Helen under the seat transfer to Inez
      And the parties package the portable lifecycle proof as "deletion"
      And Ben prepares receipt of "deletion"
      And the prepared receipt is replayed after commit
      And Ben restarts from the checkpoint
      Given the earlier detached lifecycle transfers are set aside
      When Alice transfers the seat to Inez
      Given Alice and Inez endorse matching lifecycle evidence for Alice's seat
      And the lifecycle statement archives the group at genesis
      When Inez approves the lifecycle statement as the creating owner under the seat transfer to Inez
      And the parties package the portable lifecycle proof as "reused successor"
      And Ben prepares receipt of "reused successor"
      Then the receipt check refuses the held rotation
      And the replica for Ben selects "deletion"


    Scenario: An unchanged seat does not let a retired key approve deletion
      Given Alice creates a channel with Helen as a permanent observer
      And the replicas synchronize
      When Ben follows the channel without a grant
      Given the replica for Ben pins Helen's owner enrollment with Olive as recovery signer
      And the replica for Ben learns that Helen rotated owner signing authority to Joan
      And the lifecycle statement deletes the group
      When Alice approves the lifecycle statement as the creating owner
      And Helen approves the lifecycle statement as observer Helen
      And the parties package the portable lifecycle proof as "retired approval"
      And Ben prepares receipt of "retired approval"
      Then the receipt check refuses the signer
      When the prepared receipt is replayed after commit
      Then the replica for Ben holds no selected lifecycle proof

    Scenario: A retired observer key cannot establish a previously unlearned move
      Given Alice creates a channel with Helen as a permanent observer
      And the replicas synchronize
      When Ben follows the channel without a grant
      Given the replica for Ben pins Helen's owner enrollment with Olive as recovery signer
      And the replica for Ben learns that Helen rotated owner signing authority to Joan
      When Helen transfers the seat to Inez
      Given Helen and Inez endorse matching lifecycle evidence for Helen's seat
      And the lifecycle statement deletes the group
      When Alice approves the lifecycle statement as the creating owner
      And Inez approves the lifecycle statement as observer Helen under the seat transfer to Inez
      And the parties package the portable lifecycle proof as "unlearned transfer"
      And Ben prepares receipt of "unlearned transfer"
      Then the receipt check refuses the signer
      When the prepared receipt is replayed after commit
      Then the replica for Ben holds no selected lifecycle proof
