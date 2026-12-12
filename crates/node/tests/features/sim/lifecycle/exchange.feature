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
    When Ben checks for an archive to report to Alice
    And the replicas synchronize
    Then Alice has a report from Ben for the selected proof
    And Alice has no archive claim from Ben
    When Ben restarts from the checkpoint
    And Ben records received lifecycle evidence
    Then the replica for Ben selects "archive"
    And Ben reads these messages: "Shared report"
    When the replicas synchronize
    And Ben checks for an archive to report to Alice
    And the replicas synchronize
    Then Alice has an archive claim from Ben
    And Alice has no deletion claim from Ben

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
    And Alice has no report from Ben for the selected proof
    When Ben records received lifecycle evidence
    And the replicas synchronize
    Then Alice has a report from Ben for the selected proof
    And the replica for Ben selects "deletion"
    And Alice has no deletion claim from Ben
    When Ben sends Alice a signed deletion claim for another proof
    And Ben sends Alice a signed deletion claim for another endpoint
    And Ben sends Alice a signed deletion claim from the future
    And Ben sends Alice a signed deletion claim that has expired
    Then Alice has no deletion claim from Ben
    When Ben completes local purge and sends a deletion claim to Alice
    And the replicas synchronize
    Then Alice has a deletion claim from Ben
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

  Rule: A former member can receive deletion at a new endpoint after a holder purges history

    @former_endpoint
    Scenario: A restarted member delivers the deletion while the creating owner is offline
      Given Alice creates a channel
      And Ben joins as a writer
      And Cara joins as a reader
      And Alice sends "Opening report"
      And the replicas synchronize
      Then Ben reads these messages: "Opening report"
      And the replica for Cara shows Ben as a member
      When Ben goes offline
      And Alice revokes the access of Ben
      And the replicas synchronize
      Then the replica for Cara shows Ben as removed

      Given the lifecycle statement deletes the group
      When Alice approves the lifecycle statement as the creating owner
      And the parties package the portable lifecycle proof as "deletion"
      And Alice prepares receipt of "deletion"
      And the prepared receipt is replayed after commit
      And the replicas synchronize
      And Cara records received lifecycle evidence
      Then the replica for Cara selects "deletion"
      When Alice goes offline
      And Cara purges retired history
      And Cara restarts from the checkpoint
      And Ben comes online at a new endpoint from the checkpoint
      Then Ben reads these messages: "Opening report"
      And the replica for Ben holds no selected lifecycle proof

      When Cara starts synchronization with Ben
      Then Cara has queued no lifecycle frames for Ben

      When the replicas synchronize
      And Ben records received lifecycle evidence
      Then the replica for Ben selects "deletion"
      And Ben cannot access the deleted group's history for "Opening report"
      When the replicas synchronize
      Then Cara has a report from Ben for the selected proof
      And Cara has no deletion claim from Ben
      When Ben completes local purge and sends a deletion claim to Cara
      And the replicas synchronize
      Then Cara has a deletion claim from Ben

  Rule: A holder's latest deletion claim expires one minute after issue

    Background:
      Given Alice creates a channel
      And Ben joins as a writer
      And the replicas synchronize
      And the lifecycle statement deletes the group
      When Alice approves the lifecycle statement as the creating owner
      And the parties package the portable lifecycle proof as "deletion"
      And Alice prepares receipt of "deletion"
      And the prepared receipt is replayed after commit
      And the replicas synchronize
      And Ben records received lifecycle evidence
      And Ben completes local purge and sends a deletion claim to Alice

    Scenario: Replay does not extend the lifetime of a deletion claim
      When Alice receives Ben's deletion claim twice
      Then Alice has a deletion claim from Ben until one minute after the latest issue time

    Scenario: An older claim that arrives last does not shorten the lifetime of a newer claim
      When Alice receives Ben's deletion claims in reverse order
      Then Alice has a deletion claim from Ben until one minute after the latest issue time

    Scenario: A newer claim that arrives last extends the lifetime to its own expiry
      When Alice receives Ben's deletion claims in issue order
      Then Alice has a deletion claim from Ben until one minute after the latest issue time

  Rule: A purged holder offers deletion to members but tracking alone gives no entitlement

    @purged_exchange
    Scenario: The restarted owner offers deletion to a reader and skips a nonmember
      Given Alice creates a channel
      And Cara joins as a reader
      When Ben follows the channel without a grant
      And the replicas synchronize
      Then the replica for Alice shows Cara as a member
      When Cara goes offline

      Given the lifecycle statement deletes the group
      When Alice approves the lifecycle statement as the creating owner
      And the parties package the portable lifecycle proof as "deletion"
      And Alice prepares receipt of "deletion"
      And the prepared receipt is replayed after commit
      And Alice purges retired history
      And Alice restarts from the checkpoint
      And the replicas synchronize
      And Ben records received lifecycle evidence
      Then the replica for Ben holds no selected lifecycle proof
      When Alice starts synchronization with Ben
      Then Alice has queued no lifecycle frames for Ben

      When Cara comes online
      And the replicas synchronize
      And Cara records received lifecycle evidence
      Then the replica for Cara selects "deletion"

  Rule: Only a claim for the selected portable archive counts as an application report

    @archive_claim_selection
    Scenario: A claim for another proof of the same group cannot displace a matching claim
      Given Alice creates a channel
      And Ben joins as a reader
      And the replicas synchronize
      And the lifecycle statement archives the group as held by Alice
      When Alice approves the lifecycle statement as the creating owner
      And the parties package the portable lifecycle proof as "archive"
      And Alice prepares receipt of "archive"
      And the prepared receipt is replayed after commit
      And the replicas synchronize
      And Ben records received lifecycle evidence
      Then the replica for Ben selects "archive"
      And Alice has no archive claim from Ben

      When Ben sends Alice a signed archive claim for the selected proof
      Then Alice has an archive claim from Ben
      When Ben sends Alice a signed archive claim for another proof
      Then Alice has an archive claim from Ben
      And the replica for Alice selects "archive"
