Feature: Direct channels

  A direct channel has two members.
  A node can use a confirmed key from a group to open a direct channel.

  Background:
    Given Alice creates a channel
    And Ben joins as a writer

  @direct_confirmed_key
  Scenario: Ben's message supplies the confirmation that Alice needs to open a direct channel
    Given the replicas synchronize
    When Alice tries to open a direct channel with Ben
    Then the node cannot confirm the recipient's key

    When Ben sends "Ready"
    And the replicas synchronize
    And Alice tries to open a direct channel with Ben
    Then the node opens the direct channel

  @direct_privacy
  Scenario: Only the two members receive direct messages
    Given Cara joins as a writer
    And the replicas synchronize
    When Alice sends "Private report" directly to Ben
    And the replicas synchronize
    And Ben sends "Received" directly to Alice
    And the replicas synchronize
    Then Alice and Ben read these messages in order in the direct channel:
      | Message        |
      | Private report |
      | Received       |
    And the replica for Cara has no copy of the direct channel

  Rule: A peer's direct channel summary prevents unsolicited resends for 60 seconds

    @direct_idle
    Scenario: Two replicas that hold the same direct message exchange summaries without resending envelopes
      Given the replicas synchronize
      When Alice sends "Report" directly to Ben
      And the replicas synchronize
      Then Alice and Ben read these messages in the direct channel: "Report"

      When the replicas synchronize at 2 seconds after setup
      Then the replicas exchange summaries without sending envelopes

      When the replicas synchronize at 61 seconds after setup
      Then the replicas exchange summaries without sending envelopes

    @direct_missed
    Scenario: Ben receives a missed direct message on reconnect
      Given the replicas synchronize
      When Ben loses contact with the other replicas
      And Alice sends "First" directly to Ben
      And the replicas synchronize
      Then the replica for Ben has no copy of the direct channel

      When the network reconnects
      And the replicas synchronize
      Then Ben reads these messages in the direct channel: "First"

      When Ben loses contact with the other replicas
      And Alice sends "Next" directly to Ben
      And the replicas synchronize
      Then Ben reads these messages in the direct channel: "First"

      When the network reconnects
      And the replicas synchronize at 2 seconds after setup
      Then Ben reads these messages in the direct channel: "First", "Next"

    @direct_restore
    Scenario: Ben can recover a direct channel after restoring a journal that predates it
      Given the replicas synchronize
      And Ben sends "First report"
      And the replicas synchronize
      And Ben saves a copy of the journal
      When Ben sends "Second report"
      And Alice sends "Private" directly to Ben
      And the replicas synchronize
      Then Ben reads these messages in the direct channel: "Private"

      When Ben restarts from the older journal
      Then the replica for Ben has no copy of the direct channel
      When the replicas synchronize at 2 seconds after setup
      Then the replica for Ben has no copy of the direct channel
      When Ben requests sync from Alice at 60 seconds after setup and the response is lost
      Then the replica for Ben has no copy of the direct channel
      When Ben requests sync from Alice at 61 seconds after setup and the response is delivered
      Then Ben reads these messages in the direct channel: "Private"
