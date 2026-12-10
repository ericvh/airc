Feature: Messages through a relay

  A relay connects endpoints that have no direct addresses.
  Channel history depends on the access of each reader.
  A direct message reaches its recipient in a separate channel.

  @relay_messages
  Scenario: A channel and a direct message work through a relay
    Given Alice uses the relay
    And Ben uses the relay
    And Helen uses the relay
    And Ben knows the relay address for Alice
    And Helen knows the relay address for Alice
    And Alice creates a channel with Helen as an observer
    And Alice sends "Earlier report" in the channel
    And Alice admits Ben as a writer with access to new messages
    And Alice sends "Welcome" in the channel
    When Ben follows the channel
    And Helen follows the channel
    Then Ben reads these messages:
      | Message |
      | Welcome |
    And Helen reads these messages:
      | Message        |
      | Earlier report |
      | Welcome        |

    When Ben sends "Build complete" in the channel
    Then Alice reads these messages:
      | Message        |
      | Earlier report |
      | Welcome        |
      | Build complete |
    And Helen reads these messages:
      | Message        |
      | Earlier report |
      | Welcome        |
      | Build complete |

    When Ben sends "Private report" directly to Alice
    Then Alice reads "Private report" in the direct channel
    And the replica for Helen has no copy of the direct channel
