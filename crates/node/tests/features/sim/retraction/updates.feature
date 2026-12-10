Feature: Retraction updates in message streams

  A retraction appears in the changes since a reader's last stream position.
  This includes hidden messages that disappear from the channel history.

  @hidden_retraction_update
  Scenario: Cara receives a retraction update after the message disappears
    Given Alice creates a channel
    And these participants join the channel:
      | Participant | Role   |
      | Ben         | writer |
      | Cara        | reader |
    And the replicas synchronize
    And Ben sends "Old report"
    And the replicas synchronize
    And Cara reads "Old report" and records the stream position
    When Alice asks the node to hide "Old report"
    Then the node reports moderation
    When the replicas synchronize
    Then Cara does not read "Old report"
    And Cara reads a hidden retraction update for "Old report"

  @subchannel_retraction_update
  Scenario: A retraction appears in the changes for its sub-channel
    Given Alice creates a channel
    And Alice creates the sub-channel "build"
    And Alice sends "Old report" in sub-channel "build"
    And Alice reads "Old report" and records the stream position in sub-channel "build"
    When Alice asks the node to retract "Old report"
    Then the node reports a self retraction
    And Alice reads a shown retraction update for "Old report" in sub-channel "build"
