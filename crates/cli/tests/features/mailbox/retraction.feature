@mailbox_retraction
Feature: Retraction in the journal of a mailbox

  A mailbox holds encrypted messages and no channel keys.
  It reads the target of a retraction from the envelope header.
  It uses the channel membership to check the authority of the retractor.

  Rule: A mailbox that applies an authorized retraction keeps the header and erases the body

    Scenario: An admin retracts the message of a writer who is offline
      Given Alice starts a daemon on loopback
      And Alice creates a channel
      And Bob joins as a writer
      And Alice authorizes the mailbox
      And Bob sends "Unwanted report"
      And the mailbox holds the header and body of "Unwanted report"
      When Bob goes offline
      And Alice retracts "Unwanted report"
      Then the mailbox holds only the header of "Unwanted report"
      And no part of the body is in the mailbox database or its write-ahead log
