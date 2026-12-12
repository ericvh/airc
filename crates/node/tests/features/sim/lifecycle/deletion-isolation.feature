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
