@deletion_isolation
Feature: Deny history access after a durable deletion

  The issuing replica cannot serve deleted history while purge is pending.
  A peer that has yet to receive the proof still holds its earlier history.

  Scenario: A durable deletion denies held history and previously staged transfers
    Given Alice creates a channel
    And Ben joins as a reader
    And Alice sends "Last report"
    And the replicas synchronize
    When Alice saves single and multipart history archives
    And Alice queues an answer to Ben's fetch for "Last report"
    And Ben loses contact with the other replicas
    And Alice sends "Held only by Alice"
    Then Alice reads these messages: "Last report", "Held only by Alice"
    And Ben reads these messages: "Last report"
    Given the lifecycle statement deletes the group
    When Alice approves the lifecycle statement as the creating owner
    And the parties package the portable lifecycle proof as "deletion"
    And Alice prepares receipt of "deletion"
    And the prepared receipt is replayed after commit
    Then Alice cannot access the deleted group's history for "Last report"
    When the network reconnects
    And the replicas synchronize
    Then the queued history answer cannot be sent
    When Alice restarts from the checkpoint
    Then Alice cannot access the deleted group's history for "Last report"
    And the replica for Alice selects "deletion"
    And Ben reads these messages: "Last report"

  Rule: A member must stop serving and importing history when it records deletion

    @member_deletion
    Scenario: A member cancels a queued reply and refuses saved archives through purge and restart
      Given Alice creates a channel
      And Ben joins as a writer
      And Cara joins as a reader
      And Alice sends "Final report"
      And the replicas synchronize
      When Ben saves single and multipart history archives

      Given the lifecycle statement deletes the group
      When Alice approves the lifecycle statement as the creating owner
      And the parties package the portable lifecycle proof as "deletion"
      And Alice prepares receipt of "deletion"
      And the prepared receipt is replayed after commit
      And the replicas synchronize
      Then the replica for Ben holds no selected lifecycle proof
      And Ben reads these messages: "Final report"

      When Ben queues an answer to Cara's fetch for "Final report"
      And Ben records received lifecycle evidence
      Then the queued history answer cannot be sent
      And the replica for Ben selects "deletion"
      And Ben cannot access the deleted group's history for "Final report"
      When Ben purges retired history
      Then Ben cannot access the deleted group's history for "Final report"
      When Ben restarts from the checkpoint
      Then the replica for Ben selects "deletion"
      And Ben cannot access the deleted group's history for "Final report"

  Rule: Journal replay opens no keys of a group whose deletion the journal holds

    The replay reads the whole journal for deletions before it replays the
    first record. A replay that stops before the deletion leaves the group
    unread.

    @deleted_group_journal_replay
    Scenario: A replay that stops before the deletion opens none of the group's entries
      Given Alice creates a channel
      And Alice sends "Before deletion"
      Then Alice reads these messages: "Before deletion"
      Given the lifecycle statement deletes the group
      When Alice approves the lifecycle statement as the creating owner
      And the parties package the portable lifecycle proof as "deletion"
      And Alice prepares receipt of "deletion"
      And Alice restarts from the journal followed by a malformed record and the prepared receipt
      Then the journal replay stops at the malformed record
      And the replica for Alice holds no selected lifecycle proof
      And Alice reads no messages

    @deleted_group_journal_replay
    Scenario: A complete replay applies the deletion it reads ahead
      Given Alice creates a channel
      And Alice sends "Before deletion"
      Given the lifecycle statement deletes the group
      When Alice approves the lifecycle statement as the creating owner
      And the parties package the portable lifecycle proof as "deletion"
      And Alice prepares receipt of "deletion"
      And Alice restarts from the journal followed by the prepared receipt
      Then the journal replay succeeds
      And the replica for Alice selects "deletion"
      And Alice cannot access the deleted group's history for "Before deletion"
