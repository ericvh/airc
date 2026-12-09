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
    And the replicas synchronize
    When Noor enables operator retraction
    Then the node gives these results for retraction requests:
      | Participant | Message        | Request | Result     |
      | Pat         | Evening report | hide    | Rejected   |
      | Blair       | Morning report | hide    | Rejected   |
      | Blair       | Work report    | hide    | Moderation |

    When the replicas synchronize
    Then the message bodies have these states:
      | Replica | Message        | Body    |
      | Pat     | Morning report | Present |
      | Blair   | Morning report | Present |
      | Pat     | Evening report | Present |
      | Blair   | Evening report | Present |
      | Pat     | Work report    | Absent  |
      | Blair   | Work report    | Absent  |
