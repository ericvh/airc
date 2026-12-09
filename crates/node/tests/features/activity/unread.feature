Feature: Unread counts and the read cursor

  The read cursor records how far a participant has read in a channel.
  Messages from other participants can increase the unread count.
  Marking a message as unread can move the cursor back before that message.
  The change applies to the channel that contains the message.

  @unread
  Scenario: A participant's own message leaves the unread count unchanged
    Given Alice creates a channel
    And Ben joins as a writer
    When the replicas synchronize
    Given Alice records the unread count
    And Ben records the unread count
    When Alice sends "Mine"
    And the replicas synchronize
    Then the unread count for Alice increases by 0
    When Ben sends "Theirs"
    And the replicas synchronize
    Then the unread count for Alice increases by 1
    And the unread count for Ben increases by 1
    When Alice marks all entries as read
    Then Alice has no unread entries

  @read_cursor
  Scenario: The read cursor moves back before the message that the reader marks as unread
    Given Alice creates a channel
    And Ben joins as a reader
    When Alice sends "one"
    And the replicas synchronize
    And Alice sends "two"
    And the replicas synchronize
    And Alice sends "three"
    And the replicas synchronize
    Then Ben reads these messages in order:
      | Message |
      | one     |
      | two     |
      | three   |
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
    When Ben sends "other" in a different channel
    And Ben marks "other" as unread
    Then the node does not move the read cursor for a message in a different channel
    And the read cursor for Ben is just before "two"
    When Ben marks all entries as read
    Then Ben has no unread entries
