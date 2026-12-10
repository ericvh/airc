Feature: Message edits before and after retraction

  An author can correct the text of a message while the channel permits edits.
  A reader sees the correction when the replica receives the edit.
  If a moderator retracts the message, the replica discards the body.
  The author cannot restore that body with another edit.

  @edit_then_retract
  Scenario: A reader sees the correction, then retraction prevents another edit
    Given Mara creates a channel
    And these participants join the channel:
      | Participant | Role   |
      | Eli         | writer |
      | Rue         | reader |
    And the replicas synchronize
    And Eli sends "Meeting time"
    And the replicas synchronize
    When Eli changes the text of "Meeting time" to "Corrected meeting time"
    Then the node accepts the edit
    When the replicas synchronize
    Then Rue reads "Corrected meeting time" in "Meeting time"

    When Mara asks the node to retract "Meeting time"
    Then the node reports moderation
    When the replicas synchronize
    Then the replicas hold these parts of the messages:
      | Replica | Message      | Parts           |
      | Rue     | Meeting time | Header only     |
      | Eli     | Meeting time | Header only     |

    When Eli changes the text of "Meeting time" to "Restored meeting time"
    Then the node rejects the edit because of the retraction
