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
    And these participants send messages:
      | Participant | Message        |
      | Pat         | Morning report |
      | Blair       | Evening report |
      | Ren         | Work report    |
    When Noor enables operator retraction
    And the replicas synchronize
    And these participants make retraction requests and get these results:
      | Participant | Message        | Request | Result     |
      | Pat         | Evening report | hide    | Rejected   |
      | Blair       | Morning report | hide    | Rejected   |
      | Blair       | Work report    | hide    | Moderation |
    And the replicas synchronize
    Then the replicas hold these parts of the messages:
      | Replica | Message        | Parts           |
      | Pat     | Morning report | Header and body |
      | Blair   | Morning report | Header and body |
      | Pat     | Evening report | Header and body |
      | Blair   | Evening report | Header and body |
      | Pat     | Work report    | Header only     |
      | Blair   | Work report    | Header only     |
