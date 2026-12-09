Feature: Moderation between operators

  An admin can enable operator retraction for a channel.
  The policy lets operators moderate eligible messages from readers and writers.
  Each operator keeps protection from retraction by another operator.

  @operators
  Scenario: An operator can hide a message from the writer and both operator messages remain
    Given Noor creates a channel
    And these participants join the channel:
      | Participant | Role     |
      | Pat         | operator |
      | Blair       | operator |
      | Ren         | writer   |
    And the replicas synchronize
    And Pat sends "Morning report"
    And Blair sends "Evening report"
    And Ren sends "Work report"
    And the replicas synchronize
    When Noor enables operator retraction
    And Pat asks the node to hide "Evening report"
    Then the node rejects the retraction request
    When Blair asks the node to hide "Morning report"
    Then the node rejects the retraction request
    When Blair asks the node to hide "Work report"
    Then the node reports moderation
    When the replicas synchronize
    Then the replicas for Pat and Blair have the message bodies for these messages:
      | Message        |
      | Morning report |
      | Evening report |
    And the replicas for Pat and Blair have no message body for "Work report"
