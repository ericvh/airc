@lifecycle_receipt
Feature: Verify lifecycle authority when a portable proof arrives

  A replica compares the carried authority with the owner history and
  permanent seat rotations it already knows.

  Rule: A replica can check a proof for a group it tracks

    Scenario: An invitee can check authority before receiving the genesis
      Given Alice's agent Aide creates a channel
      And the lifecycle statement archives the group at genesis
      When Ben follows the channel without a grant
      And Alice approves the lifecycle statement as the creating owner
      And the parties package the portable lifecycle proof
      And Ben checks the portable lifecycle proof
      Then the receipt check succeeds
      And the replica for Ben holds no channel entries

    Scenario: A keyless mailbox can check the required approvals
      Given Alice creates a channel with Helen as a permanent observer
      And Alice authorizes the mailbox
      And the lifecycle statement deletes the group
      When Alice approves the lifecycle statement as the creating owner
      And Helen approves the lifecycle statement as observer Helen
      And the parties package the portable lifecycle proof
      And the mailbox checks the portable lifecycle proof
      Then the receipt check succeeds

    Scenario: A proof cannot create a tracked group
      Given Alice creates a channel
      And the lifecycle statement deletes the group
      When Alice approves the lifecycle statement as the creating owner
      And the parties package the portable lifecycle proof
      And a new replica checks the portable lifecycle proof
      Then the receipt check requires a known group

    Scenario: A group proof does not apply to a direct channel
      Given Alice creates a channel
      And Ben joins as a writer
      And the replicas synchronize
      And the lifecycle statement deletes the group
      When Alice approves the lifecycle statement as the creating owner
      And the parties package the portable lifecycle proof
      And Alice sends "Direct" directly to Ben
      And Alice checks the portable lifecycle proof for the direct channel
      Then the receipt check refuses another group
      And Alice's lifecycle status of the direct channel requires a group

  Rule: The carried owner path must agree with later trusted evidence

    Scenario: A proof can extend the recipient's pinned owner path
      Given Alice creates a channel
      When Ben follows the channel without a grant
      Given the replica for Ben pins Alice's owner enrollment with Olive as recovery signer
      And the replica learns that Alice rotated owner signing authority to Cara
      And the lifecycle statement deletes the group
      When Cara approves the lifecycle statement as the creating owner under the latest owner history
      And the parties package the portable lifecycle proof with owner history
      And Ben checks the portable lifecycle proof
      Then the receipt check succeeds

    Scenario Outline: A carried owner path cannot roll back a key change
      Given Alice creates a channel
      When Ben follows the channel without a grant
      Given the replica for Ben pins Alice's owner enrollment with Olive as recovery signer
      And the lifecycle statement deletes the group
      When Alice approves the lifecycle statement as the creating owner under the owner enrollment
      And the parties package the portable lifecycle proof with owner history
      And Ben checks the portable lifecycle proof
      Then the receipt check succeeds
      Given the replica for Ben learns that <signer> <change> owner signing authority to Cara
      When Ben checks the portable lifecycle proof
      Then the receipt check refuses the signer

      Examples:
        | signer | change    |
        | Alice  | rotated   |
        | Olive  | recovered |

    Scenario: A different enrollment cannot replace the recipient's owner pin
      Given Alice creates a channel
      When Ben follows the channel without a grant
      Given the replica for Ben pins Alice's owner enrollment with Olive as recovery signer
      And the replica pins Alice's owner enrollment with Peggy as recovery signer
      And the lifecycle statement deletes the group
      When Alice approves the lifecycle statement as the creating owner under the owner enrollment
      And the parties package the portable lifecycle proof with owner history
      And Alice checks the portable lifecycle proof
      Then the receipt check succeeds
      When Ben checks the portable lifecycle proof
      Then the receipt check finds conflicting owner pins

    Scenario: Competing rotations under one enrollment dispute a proof
      Given Alice creates a channel
      When Ben follows the channel without a grant
      Given the replica for Ben pins Alice's owner enrollment with Olive as recovery signer
      And the replica for Ben learns that Alice rotated owner signing authority to Cara
      And the lifecycle statement deletes the group
      When Cara approves the lifecycle statement as the creating owner under the latest owner history
      And the parties package the portable lifecycle proof with owner history
      And Ben checks the portable lifecycle proof
      Then the receipt check succeeds
      Given the replica for Ben learns that Alice rotated owner signing authority to Dan from enrollment
      When Ben checks the portable lifecycle proof
      Then the receipt check refuses the signer

    Scenario: Independent recovery can resolve competing ordinary rotations at receipt
      Given Alice creates a channel
      When Ben follows the channel without a grant
      Given the replica for Ben pins Alice's owner enrollment with Olive as recovery signer
      And the replica for Ben learns that Alice rotated owner signing authority to Cara
      And the replica for Ben learns that Alice rotated owner signing authority to Dan from enrollment
      And the replica learns that Olive recovered owner signing authority to Erin from enrollment
      And the lifecycle statement deletes the group
      When Erin approves the lifecycle statement as the creating owner under the latest owner history
      And the parties package the portable lifecycle proof with owner history
      And Ben checks the portable lifecycle proof
      Then the receipt check succeeds

    Scenario: A trusted retirement withdraws an observer's approval
      Given Alice creates a channel with Helen as a permanent observer
      And the replica pins Helen's owner enrollment with Olive as recovery signer
      And the lifecycle statement deletes the group
      When Alice approves the lifecycle statement as the creating owner
      And Helen approves the lifecycle statement as observer Helen
      And the parties package the portable lifecycle proof
      And Alice checks the portable lifecycle proof
      Then the receipt check succeeds
      Given the replica learns that Helen rotated owner signing authority to Inez
      When Alice checks the portable lifecycle proof
      Then the receipt check refuses the signer

  Rule: Detached seat evidence must agree with accepted rotations

    Scenario: An observer successor can prove authority before its rotation envelope arrives
      Given Alice creates a channel with Helen as a permanent observer
      And the replicas synchronize
      When Helen transfers the seat to Inez
      Given Helen and Inez endorse matching lifecycle evidence for Helen's seat
      And the lifecycle statement deletes the group
      When Alice approves the lifecycle statement as the creating owner
      And Inez approves the lifecycle statement as observer Helen under the seat transfer to Inez
      And the parties package the portable lifecycle proof
      And Alice checks the portable lifecycle proof
      Then the receipt check succeeds
      When the replicas synchronize
      And Alice checks the portable lifecycle proof
      Then the receipt check succeeds

    Scenario: A replacement observer renews deletion for replicas with different seat histories
      Given Alice creates a channel with Helen as a permanent observer
      And the replicas synchronize
      And the lifecycle statement deletes the group
      When Alice approves the lifecycle statement as the creating owner
      And Helen approves the lifecycle statement as observer Helen
      And the parties package the portable lifecycle proof as "original"
      And Helen transfers the seat to Inez
      And the replicas synchronize
      And Alice checks the portable lifecycle proof "original"
      Then the receipt check refuses the signer

      When Ben follows the channel without a grant
      And Ben prepares receipt of "original"
      Then the receipt check succeeds
      When the prepared receipt is replayed after commit
      Then the replica for Ben selects "original"
      And the replica for Ben holds no channel entries

      Given Helen and Inez endorse matching lifecycle evidence for Helen's seat
      And the lifecycle statement deletes the group
      When Alice approves the lifecycle statement as the creating owner
      And Inez approves the lifecycle statement as observer Helen under the seat transfer to Inez
      And the parties package the portable lifecycle proof as "renewed"
      And Alice prepares receipt of "renewed"
      Then the receipt check succeeds
      When the prepared receipt is replayed after commit
      And Ben prepares receipt of "renewed"
      Then the receipt check succeeds
      When the prepared receipt is replayed after commit
      And Alice restarts from the checkpoint
      And Ben restarts from the checkpoint
      Then the replica for Alice selects "renewed"
      And the replica for Ben selects "renewed"
      When Ben checks the portable lifecycle proof "original"
      Then the receipt check refuses the signer

    Scenario: A verified owner path can establish continuity of a held creator rotation
      Given Alice creates a channel
      And the replica pins Alice's owner enrollment with Olive as recovery signer
      When Alice transfers the seat to Cara
      Given the replica learns that Alice rotated owner signing authority to Cara
      And the lifecycle statement deletes the group
      When Cara approves the lifecycle statement as the creating owner under the latest owner history
      And the parties package the portable lifecycle proof with owner history
      And Alice checks the portable lifecycle proof
      Then the receipt check succeeds

    Scenario: Different scoped and global successors dispute the creator's authority
      Given Alice creates a channel
      And the replica pins Alice's owner enrollment with Olive as recovery signer
      When Alice transfers the seat to Ben
      Given Alice and Ben endorse matching lifecycle evidence for Alice's seat
      And the lifecycle statement deletes the group
      When Ben approves the lifecycle statement as the creating owner under the seat transfer to Ben
      And the parties package the portable lifecycle proof
      And Alice checks the portable lifecycle proof
      Then the receipt check succeeds
      Given the replica learns that Alice rotated owner signing authority to Cara
      When Alice checks the portable lifecycle proof
      Then the receipt check refuses the signer

    Scenario: Detached consent cannot replace the ID of a held rotation
      Given Alice creates a channel with Helen as a permanent observer
      And the replicas synchronize
      When Helen transfers the seat to Inez
      Given Helen and Inez endorse conflicting lifecycle evidence for Helen's seat
      And the replicas synchronize
      And the lifecycle statement deletes the group
      When Alice approves the lifecycle statement as the creating owner
      And Inez approves the lifecycle statement as observer Helen under the seat transfer to Inez
      And the parties package the portable lifecycle proof
      And Alice checks the portable lifecycle proof
      Then the receipt check refuses the held rotation

    Scenario: A forked permanent rotation disputes approval under the old key
      Given Alice creates a channel with Helen as a permanent observer
      And the replicas synchronize
      And the lifecycle statement deletes the group
      When Alice approves the lifecycle statement as the creating owner
      And Helen approves the lifecycle statement as observer Helen
      And the parties package the portable lifecycle proof
      And Alice checks the portable lifecycle proof
      Then the receipt check succeeds
      When Helen transfers the seat to Inez
      And Alice learns of a competing rotation from Helen to Joan
      And Alice checks the portable lifecycle proof
      Then the receipt check refuses the signer
      When Alice checks the lifecycle approvals
      Then the lifecycle authority check refuses the signer

    Scenario: A fork invalidates a previously verified rotation proof
      Given Alice creates a channel with Helen as a permanent observer
      And the replicas synchronize
      When Helen transfers the seat to Inez
      Given Helen and Inez endorse matching lifecycle evidence for Helen's seat
      And the replicas synchronize
      And the lifecycle statement deletes the group
      When Alice approves the lifecycle statement as the creating owner
      And Inez approves the lifecycle statement as observer Helen under the seat transfer to Inez
      And the parties package the portable lifecycle proof
      And Alice checks the portable lifecycle proof
      Then the receipt check succeeds
      When Alice learns of a competing rotation from Helen to Joan
      And Alice checks the portable lifecycle proof
      Then the receipt check refuses the held rotation

    Scenario: A content-only fork leaves authority at the original seat
      Given Alice creates a channel
      And Ben joins as a reader
      And the replicas synchronize
      And Alice sends "Plan"
      And the replicas synchronize
      And the lifecycle statement deletes the group
      When Alice approves the lifecycle statement as the creating owner
      And the parties package the portable lifecycle proof
      And Ben receives a different signed entry at the position of "Plan" from Alice
      Then the replica for Ben knows Alice's log has forked
      When Ben checks the portable lifecycle proof
      Then the receipt check succeeds
