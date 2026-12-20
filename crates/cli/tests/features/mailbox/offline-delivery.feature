@mailbox
Feature: Offline delivery through a mailbox

  A mailbox stores a channel's envelopes for members who are offline.
  The mailbox holds no channel keys. Members can be online at different
  times. A restart of the mailbox in the same directory keeps the
  endpoint and the stored history.

  Rule: An authorized mailbox delivers messages between members who are online at different times
    The mailbox stores the header and the body. A restart keeps the
    endpoint. The mailbox directory has no keys.json.

    @mailbox_offline_delivery
    Scenario: Members who are offline in turn exchange messages across a mailbox restart
      Given Alice starts a daemon on loopback
      And Alice creates a channel
      And Bob has an identity
      And Alice grants Bob membership with full history
      When Alice authorizes the mailbox
      And Alice sends "Alice was here"
      Then the mailbox holds the header and body of "Alice was here"
      When the mailbox restarts
      Then the restarted mailbox keeps the endpoint
      When Alice goes offline
      And Bob comes online
      And Bob joins the channel through the mailbox
      Then Bob reads these messages: "Alice was here"
      When Bob sends "Bob was here"
      Then the mailbox holds the header and body of "Bob was here"
      When Bob goes offline
      And Alice comes online
      Then Alice reads these messages: "Alice was here", "Bob was here"
      And the mailbox directory has no keys.json

    @mailbox_restart_holds
    Scenario: A restarted mailbox keeps a stored message while both members are offline
      Given Alice starts a daemon on loopback
      And Alice creates a channel
      And Bob has an identity
      And Alice grants Bob membership with full history
      When Alice authorizes the mailbox
      And Alice sends "Alice was here"
      Then the mailbox holds the header and body of "Alice was here"
      When Alice goes offline
      And the mailbox restarts
      Then the restarted mailbox keeps the endpoint
      And the mailbox holds the header and body of "Alice was here"
