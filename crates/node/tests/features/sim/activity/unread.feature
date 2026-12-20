Feature: Unread counts and the read cursor

  The read cursor records how far a participant has read in a channel.
  Messages from other participants can increase the unread count.
  A card counts unless it keeps the display name of its author's earlier card.
  A count stays right when a later entry changes whether an earlier one counts: a reply that shows a hidden message again, a retraction, or a body restored after it was pruned.
  Marking a message as unread can move the cursor back before that message.
  The change applies to the channel that contains the message.

  @unread
  Scenario: A participant's own message leaves the unread count unchanged
    Given Alice creates a channel
    And Ben joins as a writer
    And the replicas synchronize
    And Alice and Ben record the unread count
    When Alice sends "Mine"
    Then the unread count stays the same for Alice

    When Ben sends "Theirs"
    And the replicas synchronize
    Then the unread count increases by 1 for Alice and Ben

  @unread
  Scenario: A card that keeps its author's display name is not unread
    Given Alice creates a channel
    And Ben joins as a writer
    And the replicas synchronize
    And Alice records the unread count
    When Ben publishes a card named "Ben"
    And the replicas synchronize
    Then the unread count increases by 1 for Alice

    When Alice records the unread count
    And Ben publishes a card named "Ben"
    And the replicas synchronize
    Then the unread count stays the same for Alice

    When Ben publishes a card named "Benjamin"
    And the replicas synchronize
    Then the unread count increases by 1 for Alice

  @read_cursor
  Scenario: Marking a message as unread can move the read cursor back
    Given Alice creates a channel
    And Ben joins as a reader
    And these participants send messages:
      | Participant | Message |
      | Alice       | one     |
      | Alice       | two     |
      | Alice       | three   |
    And the replicas synchronize
    When Ben marks all entries as read
    Then Ben has no unread entries

    When Ben marks "two" as unread
    Then the read cursor for Ben is just before "two"
    And Ben reads these messages after the cursor in order:
      | Message |
      | two     |
      | three   |
    When Ben marks "three" as unread
    Then the read cursor for Ben is just before "two"
    When Ben creates a private channel "other"
    And Ben sends "other" in channel "other"
    And Ben marks "other" as unread
    Then the node does not move the read cursor for a message in a different channel
    And the read cursor for Ben is just before "two"
    When Ben marks all entries as read
    Then Ben has no unread entries

  @unread_reply_to_hidden
  Scenario: A reply to a hidden message shows it again in the count
    Given Alice creates a channel
    And these participants join the channel:
      | Participant | Role   |
      | Ben         | writer |
      | Cara        | reader |
    And the replicas synchronize
    And Ben sends "Old report"
    And the replicas synchronize
    When Alice asks the node to hide "Old report"
    Then the node reports moderation
    When the replicas synchronize
    And Cara records the unread count
    And Ben sends "Reply" as a reply to "Old report"
    And the replicas synchronize
    Then the unread count increases by 2 for Cara

  @unread_pruned_retraction
  Scenario: A retraction shows a pruned message's placeholder in the count
    Given Alice creates a channel
    And Cara joins as a reader
    And Alice sends "Old report"
    And the replicas synchronize at 1 second after setup
    And Dan joins as a reader
    And the replicas synchronize at 2 seconds after setup
    And Cara keeps history from 3 seconds after setup
    And Cara records the unread count
    When Alice asks the node to retract "Old report"
    And the replicas synchronize
    Then the unread count increases by 1 for Cara

  @unread_pruned_restored
  Scenario: A pruned message restored after a count
    Given Alice creates a channel
    And Cara joins as a reader
    And Alice sends "Old report"
    And the replicas synchronize at 1 second after setup
    And Dan joins as a reader
    And the replicas synchronize at 2 seconds after setup
    And Cara keeps history from 3 seconds after setup
    And Cara records the unread count
    And Cara keeps history from 0 seconds after setup
    And the replicas synchronize
    Then the unread count increases by 1 for Cara
