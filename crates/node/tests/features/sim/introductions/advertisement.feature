Feature: Introduction capabilities state route-hint support

  An identity advertises a capability for introductions on each route to a participant it shares a channel with. Version 2 of the capability states that it can open a contact with route hints (ADR 0094). A build that predates version 2 drops it, so a node also sends version 1. The receiver keeps the later one as the route.

  @introduction_advertisement
  Scenario: Each advertisement sends version 2 then version 1
    Given Alice creates a channel
    And these participants join the channel:
      | Participant | Role   |
      | Ben         | writer |
    And the replicas synchronize
    When Alice advertises introductions to Ben
    Then these advertisements arrive in order:
      | Sender | Capability version |
      | Alice  | 2                  |
      | Alice  | 1                  |
