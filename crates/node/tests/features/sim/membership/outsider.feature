Feature: Access without a channel grant

  A node can request synchronization for a known channel.
  It must have an authorized identity to receive member entries.

  @outsider_history
  Scenario: A replica without a member receives no channel entries
    Given Alice creates a channel
    And Alice sends "Private report"
    When Eve follows the channel without a grant
    And the replicas synchronize
    Then Alice reads these messages: "Private report"
    And the replica for Eve holds no channel entries
