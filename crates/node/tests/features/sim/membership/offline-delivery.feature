Feature: Delivery through a mailbox

  An authorized mailbox can receive a message while the recipient is offline.
  The recipient can receive it when the sender is offline.

  @mailbox_offline_delivery
  Scenario: A mailbox delivers a message between members who are online at different times
    Given Alice creates a channel
    And Ben joins as a reader
    And Alice authorizes the mailbox
    And the replicas synchronize
    When Ben goes offline
    And Alice sends "Shift report"
    And the replicas synchronize
    Then the mailbox holds the header and body of "Shift report"

    When Alice goes offline
    And Ben comes online
    And the replicas synchronize
    Then Ben reads these messages: "Shift report"
