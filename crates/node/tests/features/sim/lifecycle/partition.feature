@lifecycle_partition
Feature: Exchange competing lifecycle proofs after a partition

  The member and the keyless mailbox reconnect without the creating owner.
  Each holds a different proof signed by that owner.

  Background:
    Given Alice creates a channel
    And Ben joins as a reader
    And Alice authorizes the mailbox
    And Alice sends "Opening report"
    And the replicas synchronize
    Then Ben reads these messages: "Opening report"
    And the mailbox holds the header and body of "Opening report"

  Rule: Both holders select the archive with the lower statement commitment

    Scenario Outline: The mailbox holds the <mailbox> and the member holds the <member>
      Given the lifecycle statement archives the group as held by Alice
      When Alice approves the lifecycle statement as the creating owner
      And the parties package the portable lifecycle proof as "first archive"
      And Alice sends "Final report"
      And the replicas synchronize
      Then Ben reads these messages: "Opening report", "Final report"
      And the mailbox holds the header and body of "Final report"
      Given the lifecycle statement archives the group as held by Alice
      When Alice approves the lifecycle statement as the creating owner
      And the parties package the portable lifecycle proof as "second archive"
      And Ben loses contact with the other replicas
      And Ben prepares receipt of "<member>"
      And the prepared receipt is replayed after commit
      And Alice prepares receipt of "<mailbox>"
      And the prepared receipt is replayed after commit
      And the replicas synchronize
      And the mailbox records received lifecycle evidence
      And Ben records received lifecycle evidence
      Then the mailbox selects "<mailbox>"
      And the replica for Ben selects "<member>"
      And Ben reads "Final report" exactly when "second archive" is selected
      When Alice goes offline
      And the network reconnects
      And the replicas synchronize
      And the mailbox records received lifecycle evidence
      And Ben records received lifecycle evidence
      Then the mailbox selects the lower archive commitment of "first archive" and "second archive"
      And the replica for Ben selects the lower archive commitment of "first archive" and "second archive"
      And Ben reads "Final report" exactly when "second archive" is selected
      When the mailbox restarts from the checkpoint
      And Ben restarts from the checkpoint
      Then the mailbox selects the lower archive commitment of "first archive" and "second archive"
      And the replica for Ben selects the lower archive commitment of "first archive" and "second archive"
      And Ben reads "Final report" exactly when "second archive" is selected

      Examples:
        | mailbox        | member         |
        | first archive  | second archive |
        | second archive | first archive  |

  Rule: A portable archive supersedes a heads-only archive after backfill

    Scenario: The mailbox supplies the missing history with the owner offline
      Given the lifecycle statement archives the group as held by Alice using heads only
      When Alice approves the lifecycle statement as the creating owner
      And the parties package the portable lifecycle proof as "heads only"
      And Ben loses contact with the other replicas
      And Ben prepares receipt of "heads only"
      And the prepared receipt is replayed after commit
      And Alice sends "Final report"
      And the replicas synchronize
      Given the lifecycle statement archives the group as held by Alice
      When Alice approves the lifecycle statement as the creating owner
      And the parties package the portable lifecycle proof as "extended archive"
      And Alice prepares receipt of "extended archive"
      And the prepared receipt is replayed after commit
      And the replicas synchronize
      And the mailbox records received lifecycle evidence
      Then the mailbox selects "extended archive"
      And the replica for Ben selects "heads only"
      When Alice goes offline
      And the network reconnects
      And the replicas synchronize
      And Ben records received lifecycle evidence
      Then the replica for Ben awaits history for "extended archive"
      And the replica for Ben selects "heads only"
      And Ben reads these messages: "Opening report"
      When Ben restarts from the checkpoint
      Then the replica for Ben awaits history for "extended archive"
      And the replica for Ben selects "heads only"
      When the replicas synchronize
      Then Ben reads these messages: "Opening report"
      When Ben records received lifecycle evidence
      Then the replica for Ben selects "extended archive"
      And the replica for Ben holds no pending archive
      And Ben reads these messages: "Opening report", "Final report"

  Rule: Both holders select deletion over an archive

    Scenario Outline: The mailbox holds the <mailbox> and the member holds the <member>
      Given the lifecycle statement archives the group as held by Alice
      When Alice approves the lifecycle statement as the creating owner
      And the parties package the portable lifecycle proof as "first archive"
      Given the lifecycle statement deletes the group
      When Alice approves the lifecycle statement as the creating owner
      And the parties package the portable lifecycle proof as "deletion"
      And Ben loses contact with the other replicas
      And Ben prepares receipt of "<member>"
      And the prepared receipt is replayed after commit
      And Alice prepares receipt of "<mailbox>"
      And the prepared receipt is replayed after commit
      And the replicas synchronize
      And the mailbox records received lifecycle evidence
      And Ben records received lifecycle evidence
      Then the mailbox selects "<mailbox>"
      And the replica for Ben selects "<member>"
      When Alice goes offline
      And <holder> purges retired history
      And <holder> restarts from the checkpoint
      And the network reconnects
      And the replicas synchronize
      And the mailbox records received lifecycle evidence
      And Ben records received lifecycle evidence
      Then the mailbox selects "deletion"
      And the replica for Ben selects "deletion"
      And Ben cannot access the deleted group's history for "Opening report"
      And the mailbox cannot export "Opening report"
      When the mailbox restarts from the checkpoint
      And Ben restarts from the checkpoint
      Then the mailbox selects "deletion"
      And the replica for Ben selects "deletion"
      And Ben cannot access the deleted group's history for "Opening report"
      And the mailbox cannot export "Opening report"

      Examples:
        | mailbox       | member        | holder      |
        | first archive | deletion      | Ben         |
        | deletion      | first archive | the mailbox |

    Scenario: A restarted mailbox delivers deletion before a member can finish archive backfill
      When Ben loses contact with the other replicas
      And Alice sends "Final report"
      And the replicas synchronize
      Then the mailbox holds the header and body of "Final report"
      And Ben reads these messages: "Opening report"

      Given the lifecycle statement archives the group as held by Alice
      When Alice approves the lifecycle statement as the creating owner
      And the parties package the portable lifecycle proof as "archive"
      And Ben prepares receipt of "archive"
      And the prepared receipt is replayed after commit
      Then the replica for Ben awaits history for "archive"
      And the replica for Ben holds no selected lifecycle proof

      Given the lifecycle statement deletes the group
      When Alice approves the lifecycle statement as the creating owner
      And the parties package the portable lifecycle proof as "deletion"
      And Alice prepares receipt of "deletion"
      And the prepared receipt is replayed after commit
      And the replicas synchronize
      And the mailbox records received lifecycle evidence
      Then the mailbox selects "deletion"
      When Alice goes offline
      And the mailbox purges retired history
      And the mailbox restarts from the checkpoint
      Then the mailbox selects "deletion"
      And the mailbox cannot export "Final report"
      When Ben restarts from the checkpoint
      Then the replica for Ben awaits history for "archive"
      And the replica for Ben holds no selected lifecycle proof
      And Ben reads these messages: "Opening report"

      When the network reconnects
      And the replicas synchronize
      And Ben records received lifecycle evidence
      Then the replica for Ben selects "deletion"
      And the replica for Ben holds no pending archive
      And Ben cannot access the deleted group's history for "Opening report"
      When Ben restarts from the checkpoint
      Then the replica for Ben selects "deletion"
      And the replica for Ben holds no pending archive
      And Ben cannot access the deleted group's history for "Opening report"
