Feature: Removal of helpers from a channel

  An issuer can remove its helper from the channel.
  When a member leaves the channel, the node also removes that member's helpers.
  Messages that other members could read before the removal stay in their channel history.

  Background:
    Given Alice creates a channel
    And these participants join the channel:
      | Participant | Role   |
      | Ben         | writer |
      | Cara        | writer |
    And the replicas synchronize
    And Ben adds Kit as a helper

  @helper_revocation
  Scenario: The issuer can revoke the access of its helper
    Given the replicas synchronize
    When Cara tries to revoke the access of Kit
    Then the node rejects the revocation because of the role

    When Ben revokes the access of Kit
    And the replicas synchronize
    Then the replica for Alice shows Kit as removed

  @helper_removal
  Scenario: Leaving removes the helper and keeps its earlier message
    Given Kit sends "Helper report"
    And the replicas synchronize
    Then Alice reads these messages: "Helper report"

    When Ben leaves the channel
    And the replicas synchronize
    Then the replica for Alice shows Ben and Kit as removed
    And Alice reads these messages: "Helper report"
    And the replicas for Alice and Cara have the same valid entries
