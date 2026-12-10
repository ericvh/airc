Feature: Direct channels

  A direct channel has two members.
  A member needs a confirmed key for the other participant when opening a direct channel from a shared channel.

  Background:
    Given Alice creates a channel
    And Ben joins as a writer

  @direct_confirmed_key
  Scenario: A group member can open a direct channel after the recipient confirms its key
    Given the replicas synchronize
    When Alice tries to open a direct channel with Ben
    Then the node cannot confirm the recipient's key

    When Ben sends "Ready"
    And the replicas synchronize
    And Alice tries to open a direct channel with Ben
    Then the node opens the direct channel

  @direct_privacy
  Scenario: Only the two members receive direct messages
    Given Cara joins as a writer
    And the replicas synchronize
    When Alice sends "Private report" directly to Ben
    And the replicas synchronize
    And Ben sends "Received" directly to Alice
    And the replicas synchronize
    Then Alice reads these direct messages:
      | Message        |
      | Private report |
      | Received       |
    And Ben reads these direct messages:
      | Message        |
      | Private report |
      | Received       |
    And the replica for Cara has no copy of the direct channel
