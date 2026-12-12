@lifecycle_exchange
Feature: Exchange lifecycle decisions on authenticated group routes

  Scenario: An offline member records the archive before fetching its history
    Given Alice creates a channel
    And Ben joins as a writer
    And the replicas synchronize
    When Ben loses contact with the other replicas
    And Alice sends "Shared report"
    Given the lifecycle statement archives the group as held by Alice
    When Alice approves the lifecycle statement as the creating owner
    And the parties package the portable lifecycle proof as "archive"
    And Alice prepares receipt of "archive"
    And the prepared receipt is replayed after commit
    And the network reconnects
    And the replicas synchronize
    Then the replica for Ben holds no selected lifecycle proof
    And Ben reads no messages
    When Ben records received lifecycle evidence
    Then the replica for Ben awaits history for "archive"
    When the replicas synchronize
    And Ben restarts from the checkpoint
    And Ben records received lifecycle evidence
    Then the replica for Ben selects "archive"
    And Ben reads these messages: "Shared report"

  Scenario: A restarted holder offers a deletion to an offline former member
    Given Alice creates a channel
    And Ben joins as a writer
    And the replicas synchronize
    When Ben loses contact with the other replicas
    And Alice revokes the access of Ben
    Given the lifecycle statement deletes the group
    When Alice approves the lifecycle statement as the creating owner
    And the parties package the portable lifecycle proof as "deletion"
    And Alice prepares receipt of "deletion"
    And the prepared receipt is replayed after commit
    And Alice restarts from the checkpoint
    And the network reconnects
    And the replicas synchronize
    Then the replica for Ben holds no selected lifecycle proof
    When Ben records received lifecycle evidence
    Then the replica for Ben selects "deletion"
    When Ben restarts from the checkpoint
    Then the replica for Ben selects "deletion"

  Scenario: Tracking a group does not authorize reading its lifecycle proof
    Given Alice creates a channel
    When Ben follows the channel without a grant
    And the replicas synchronize
    And Alice revokes the access of Ben
    Given the lifecycle statement deletes the group
    When Alice approves the lifecycle statement as the creating owner
    And the parties package the portable lifecycle proof as "deletion"
    And Alice prepares receipt of "deletion"
    And the prepared receipt is replayed after commit
    And the replicas synchronize
    And Ben records received lifecycle evidence
    Then the replica for Ben holds no selected lifecycle proof
    And the replica for Ben holds no pending archive
