Feature: Retraction after removal from a channel

  A former member loses the authority to retract messages in the channel.
  Messages from before the removal can stay readable to other members.

  @retraction_after_removal
  Scenario: A removed writer cannot retract an earlier message
    Given Alice creates a channel
    And Ben joins as a writer
    And the replicas synchronize
    And Ben sends "Meeting notes"
    And the replicas synchronize

    When Alice revokes the access of Ben
    And the replicas synchronize
    And Ben asks the node to retract "Meeting notes"
    Then the node rejects the retraction request because there is no usable key
    When the replicas synchronize
    Then Alice reads these messages: "Meeting notes"
