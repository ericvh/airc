Feature: Signing hold after a journal restore

  Restoring an older journal stops the node from signing new messages.
  The node can sign again after a peer supplies the missing entries.
  The owner can release the hold if the peers do not have the missing entries.

  Background:
    Given Alice creates a channel
    And Ben joins as a writer
    And the replicas synchronize
    And Ben sends "First report"
    And the replicas synchronize
    And Ben saves a copy of the journal

  @signing_hold_peer_release
  Scenario: The node can sign after it receives the missing entry
    Given Ben sends "Second report"
    And the replicas synchronize
    When Ben restarts from the older journal
    And Ben tries to send "Third report"
    Then the node rejects the send request because signing is on hold
    When the replicas synchronize
    Then Ben reads these messages: "First report", "Second report"
    When Ben sends "Third report"
    And the replicas synchronize
    Then Alice reads these messages: "First report", "Second report", "Third report"

  @signing_hold_owner_release
  Scenario: The owner releases the hold when the missing entry is unavailable
    When Alice goes offline
    And Ben sends "Lost report"
    And the replicas synchronize
    And Ben restarts from the older journal
    And Alice comes online
    And the replicas synchronize
    And Ben tries to send "New report"
    Then the node rejects the send request because signing is on hold
    And Alice reads these messages: "First report"
    When Ben releases the signing hold
    And Ben sends "New report"
    And the replicas synchronize
    Then Alice reads these messages: "First report", "New report"
