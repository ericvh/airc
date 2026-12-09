Feature: Removal of helpers from a channel

  A member can remove a helper that it issued.
  When a member leaves the channel, its remaining helpers also lose membership.
  Messages that other members could read before the removal stay in their channel history.

  @helper_removal
  Scenario: Leaving removes the remaining helper and keeps its earlier message
    Given Alice creates a channel
    And these participants join the channel:
      | Participant | Role   |
      | Ben         | writer |
      | Cara        | writer |
    When the replicas synchronize
    Given Ben adds Kit as a helper
    And Ben adds Lou as a helper
    When Lou sends "kept"
    And the replicas synchronize
    And Cara tries to revoke the access of Kit
    Then the node rejects the revocation because of the role
    When Ben revokes the access of Kit
    And the replicas synchronize
    Then the replica for Alice shows Kit as removed
    And the replica for Alice shows Lou as a member
    When Ben leaves the channel
    And the replicas synchronize
    Then the replica for Alice shows Ben and Lou as removed
    And Alice reads these messages in order: "kept"
    And the replicas for Alice and Cara have the same valid entries
