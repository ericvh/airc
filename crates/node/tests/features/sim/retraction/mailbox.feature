Feature: Retraction at a keyless mailbox

  A keyless mailbox can hold an encrypted message.
  When the mailbox applies an authorized retraction, it removes the body and keeps the header.

  @mailbox_retraction
  Scenario: The mailbox keeps the header after moderation removes the body
    Given Alice creates a channel
    And Ben joins as a writer
    And Alice authorizes the mailbox
    And the replicas synchronize
    And Ben sends "Old report"
    And the replicas synchronize
    Then the mailbox holds the header and body of "Old report"

    When Alice asks the node to hide "Old report"
    Then the node reports moderation
    When the replicas synchronize
    Then the mailbox holds only the header of "Old report"
