Feature: Return of a message body after moderation loses effect

  A replica removes a message body when it applies moderation.
  The replica can get the body again if a revocation invalidates the moderation.

  @restored_retraction
  Scenario: A replica recovers the body when a concurrent revocation invalidates the moderation
    Given Alice creates a channel
    And these participants join the channel:
      | Participant | Role   |
      | Dana        | admin  |
      | Walt        | writer |
      | Pat         | reader |
    And the replicas synchronize
    And Walt sends "Meeting report"
    And the replicas synchronize
    When Dana and Walt lose contact with the other replicas
    And Dana asks the node to retract "Meeting report"
    Then the node reports moderation
    When Alice revokes the access of Dana
    And the replicas synchronize
    Then the replicas hold these parts of the messages:
      | Replica | Message        | Parts           |
      | Walt    | Meeting report | Header only     |
      | Pat     | Meeting report | Header and body |

    When the network reconnects
    And the replicas synchronize
    Then the replica for Walt holds the header and body of "Meeting report"
    And Walt reads "Meeting report" in "Meeting report"
