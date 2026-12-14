Feature: Pacing sync responses

  A node sends a peer each entry once while it may still be in transit,
  answers no faster than its earlier responses leave, and does not ask a
  peer for what its own recent round already asked. Fork evidence is not
  paced (ADR 0086).

  Background:
    Given Alice creates a channel
    And these participants join the channel:
      | Participant | Role   |
      | Ben         | reader |
    And the replicas synchronize
    When Ben goes offline
    And Alice sends these messages:
      | Message |
      | Missed  |
    And Ben comes online

  @sync_pacing_lost_answer
  Scenario: An entry whose answer was lost is sent again after two more summaries
    When Ben sends a summary to Alice and the answer is lost
    And Ben sends a summary to Alice and the answer is lost
    Then the answer carries no envelopes
    When Ben sends a summary to Alice
    Then the answer carries envelopes
    And Ben reads these messages: "Missed"

  @sync_pacing_backlog
  Scenario: A node answers without envelopes while its earlier responses wait to be sent
    When Alice's earlier responses to Ben are still waiting
    And Ben sends a summary to Alice
    Then the answer carries no envelopes
    When Alice's earlier responses to Ben have been sent
    And Ben sends a summary to Alice
    Then Ben reads these messages: "Missed"

  @sync_pacing_counter_summary
  Scenario: A node that recently started a round with a peer sends it no summary of its own
    When Alice sends a summary to Ben
    And Ben sends a summary to Alice
    Then the answer carries no summary of its own

  @sync_pacing_first_contact
  Scenario: A round that summarized nothing does not stop the node answering with its own summary
    When 61 minutes pass
    And Alice sends a summary to Ben and the answer is lost
    And Ben sends a summary to Alice
    Then the answer carries a summary of its own

  @sync_pacing_fork_witness
  Scenario: A fork witness is sent while earlier responses wait
    When Ben receives a different signed entry at the position of "Missed" from Alice
    And Alice's earlier responses to Ben are still waiting
    And Ben sends a summary to Alice
    Then the answer carries envelopes
    And the replica for Ben knows Alice's log has forked

  @sync_bindings_until_held
  Scenario: A node stops sending its transport bindings once the peer shows it holds them
    When Alice sends a summary to Ben
    Then the summary carries no transport bindings
    When 2 minutes pass
    And Alice sends a summary to Ben
    Then the summary carries transport bindings
