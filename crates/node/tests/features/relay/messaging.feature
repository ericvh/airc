Feature: Messages through a relay

  A relay connects endpoints that have no direct addresses.
  Channel history depends on the access of each reader.
  A direct message reaches its recipient in a separate channel.

  @relay_messages
  Scenario: A relay delivers channel history and private messages
    Given Alice, Ben and Helen use the relay
    And Ben and Helen know Alice's relay address
    And Alice creates a channel with Helen as an observer
    And Alice sends "Earlier report" in the channel
    And Alice admits Ben as a writer with access to new messages
    And Alice sends "Welcome" in the channel
    When Ben and Helen follow the channel
    Then Ben reads these messages in the group channel:
      | Message |
      | Welcome |
    And Helen reads these messages in the group channel:
      | Message        |
      | Earlier report |
      | Welcome        |

    When Ben sends "Build complete" in the channel
    Then Alice and Helen read these messages in the group channel:
      | Message        |
      | Earlier report |
      | Welcome        |
      | Build complete |

    When Ben sends "Private report" directly to Alice
    Then Alice reads these messages in the direct channel:
      | Message        |
      | Private report |
    And the replica for Helen has no copy of the direct channel
