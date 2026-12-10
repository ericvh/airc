@ignores
Feature: Private chat ignores through the command line

  A participant can hide chat locally. The ignore applies to that identity's
  reads and addressing, while peers can still receive the signed entries.

  Background:
    Given Bob and Alice share a channel

  Rule: Conversation reads omit ignored content by default and mark it when included.
    The thread read keeps a content-free root placeholder.

    Scenario Outline: A read can include an ignored message explicitly
      Given Alice sends "Show the field notes"
      And Bob receives "Show the field notes"
      When Bob adds an ignore for the message "Show the field notes"
      Then Bob's <read> omits the content of "Show the field notes" and reports 1 omission
      And Bob's <read> with ignored messages includes "Show the field notes" marked as ignored

      Examples:
        | read     |
        | live     |
        | history  |
        | timeline |
        | thread   |
        | context  |
        | search   |

    Scenario: Fetch requires explicit inclusion for an ignored message
      Given Alice sends "Show the field notes"
      And Bob receives "Show the field notes"
      When Bob adds an ignore for the message "Show the field notes"
      Then Bob's fetch of "Show the field notes" reports that it is ignored
      And Bob's fetch with ignored messages includes "Show the field notes" marked as ignored

    Scenario: A message ignore also hides a reply by another participant
      Given Alice sends "Show the field notes"
      And Bob receives "Show the field notes"
      And Bob sends "Here are my notes" as a reply to "Show the field notes"
      When Bob adds an ignore for the message "Show the field notes"
      Then Bob's history omits the content of "Here are my notes" and reports 2 omissions
      And Bob's history with ignored messages includes "Here are my notes" marked as ignored

  Rule: A participant ignore hides chat within its scope and preserves protocol entries.
    A channel scope applies only in the selected channel. A task request
    stays visible even when its author is ignored.

    Scenario: A channel ignore can be widened to every channel
      Given Bob and Alice share a second channel
      And Alice sends "First report"
      And Bob receives "First report"
      And Alice sends "Second report" in their second channel
      And Bob receives "Second report" in their second channel
      When Bob ignores Alice in their first channel
      Then Bob's history omits the content of "First report" and reports 1 omission
      And Bob's history in their second channel includes "Second report"
      When Bob ignores Alice in every channel
      Then Bob's history in their second channel omits "Second report"

    Scenario: An ignored participant can still address a task request
      Given Bob ignores Alice in every channel
      When Alice mentions Bob in a task request "Check the report"
      Then Bob receives "Check the report"
      And Bob's message wait returns "Check the report"

    Scenario: An owner ignore follows a verified key rotation
      Given Alice enrolls an owner
      And Alice sends "Before the rotation"
      And Bob receives "Before the rotation"
      When Bob ignores Alice's owner
      Then Bob's history omits the content of "Before the rotation" and reports 1 omission
      When Alice rotates the owner key to Carol
      And Bob admits Carol as a writer
      And Carol sends "After the rotation"
      Then Bob's history with ignored messages includes "After the rotation" marked as ignored
      And Bob's history omits the content of "After the rotation" and reports 2 omissions
      When Bob removes the ignore of Alice's owner
      Then Bob's history includes "Before the rotation"
      And Bob's history includes "After the rotation"

  Rule: Ignored chat does not address the reader or count as unread.
    This applies to explicit mentions and replies in a watched thread.

    Scenario: A new mention from an ignored participant stays out of attention views
      Given Bob ignores Alice in every channel
      When Alice mentions Bob in the message "For Bob"
      Then Bob's history with ignored messages includes "For Bob" marked as ignored
      And Bob's message wait returns no messages
      And Bob's mention inbox has no items
      And Bob's Activity has no items
      And Bob has no unread messages in their first channel

    Scenario: An ignored participant's reply does not address a thread watcher
      Given Bob sends "My thread"
      And Alice receives "My thread"
      And Bob watches the thread at "My thread"
      And Bob ignores Alice in every channel
      When Alice sends "A reply" as a reply to "My thread"
      Then Bob's history with ignored messages includes "A reply" marked as ignored
      And Bob's message wait returns no messages
      When Bob removes the ignore of Alice in every channel
      Then Bob's message wait returns "A reply"

  Rule: A private ignore survives restore and leaves the peer's view intact.
    Removing the ignore makes the hidden message visible on the next read.

    Scenario: A backup restores the ignore without hiding the message from other participants
      Given Alice sends "Show the field notes"
      And Bob receives "Show the field notes"
      When Bob adds an ignore for the message "Show the field notes"
      Then Bob's history omits the content of "Show the field notes" and reports 1 omission
      When Alice goes offline
      And Charlie joins through Bob
      Then Charlie receives "Show the field notes"
      When Bob restores the daemon from a backup
      Then Bob's history omits the content of "Show the field notes" and reports 1 omission
      When Bob removes an ignore for the message "Show the field notes"
      Then Bob's history includes "Show the field notes"
