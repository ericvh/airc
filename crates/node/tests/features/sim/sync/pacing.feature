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

  @sync_pacing_pushed_entry
  Scenario: An entry pushed during catch-up is passed over until two summaries cover it
    When Ben sends a summary to Alice and the answer is lost
    And Alice sends these messages:
      | Message |
      | Live    |
    And Ben sends a summary to Alice and the answer is lost
    Then the answer carries no envelopes
    When Ben sends a summary to Alice
    Then Ben reads these messages: "Missed", "Live"

  @sync_pacing_other_windows
  Scenario: Summaries of other windows do not count towards the loss of an entry
    When Alice sends 2 × PAGE_RANGES + 2 messages, Ben receiving every other one
    And Ben sends a summary to Alice and the answer is lost
    And Ben sends a summary to Alice and the answer is lost
    Then the answer carries no envelopes
    When Ben sends a summary to Alice
    Then the answer carries envelopes
    And the replicas for Ben and Alice have the same valid entries

  @sync_pacing_subscription_pages
  Scenario: The subscription pages of one round count once towards the loss of an entry
    When Alice creates PAGE_SUBSCRIPTIONS + 1 sub-channels with a message in each
    And Ben subscribes to "*"
    And the replicas synchronize
    And Ben goes offline
    And Alice sends these messages:
      | Message     |
      | Missed next |
    And Ben comes online
    And Ben sends a summary to Alice and the answer is lost
    And Ben sends a summary to Alice and the answer is lost
    Then the answer carries no envelopes
    When Ben sends a summary to Alice
    Then the answer carries envelopes
    And Ben reads these messages: "Missed", "Missed next"

  @sync_pacing_mailbox_subchannel
  Scenario: A mailbox is sent a lost sub-channel entry again after two more summaries
    Given Alice authorizes the mailbox
    And Alice creates the sub-channel "web"
    And the replicas synchronize
    When Alice sends "In web" in sub-channel "web"
    And the mailbox sends a summary to Alice and the answer is lost
    And the mailbox sends a summary to Alice and the answer is lost
    Then the answer carries no envelopes
    When the mailbox sends a summary to Alice
    Then the mailbox holds the header and body of "In web"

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

  @sync_pacing_continued_first
  Scenario: Entries a continued page sends first are passed over until two summaries cover them
    When Alice's node ticks
    And Alice's earlier responses to Ben are still waiting
    And Ben sends a summary to Alice
    And Alice's responses to Ben leave her queue
    And Ben sends a summary to Alice and the answer is lost
    Then the answer carries no envelopes
    When Ben sends a summary to Alice
    Then the answer carries envelopes
    And Ben reads these messages: "Missed"

  @sync_pacing_replaced_page
  Scenario: A newer summary of a channel replaces the page kept for it
    When Alice's earlier responses to Ben are still waiting
    And Ben sends a summary to Alice
    And Ben receives only "Missed" from Alice
    And Ben sends a summary to Alice
    And Alice's responses to Ben leave her queue
    Then Alice has queued no envelopes for Ben

  @sync_pacing_moving_windows
  Scenario: A catch-up over more pages than a round sends, whose windows move as entries arrive, repeats no envelope
    When Alice sends 2 × PAGES_PER_SYNC × PAGE_RANGES + 2 messages, Ben receiving every other one
    And Ben and Alice stay connected for 30 seconds at 64 KiB/s
    Then Ben summarized more than PAGES_PER_SYNC distinct pages
    And a window of Ben's summaries moved
    And no envelope reached Ben twice
    And the replicas for Ben and Alice have the same valid entries

  @sync_pacing_many_subscriptions
  Scenario: A reader subscribed to more sub-channels than a page names receives each one's messages once
    When Alice creates PAGE_SUBSCRIPTIONS + 1 sub-channels with a message in each
    And Ben subscribes to "*"
    And Ben and Alice stay connected for 30 seconds at 64 KiB/s
    Then Ben summarized the subscriptions of one window on more than one page
    And no envelope reached Ben twice
    And the replicas for Ben and Alice have the same valid entries

  @sync_pacing_revocation
  Scenario: Responses continued after a revocation carry nothing the revoked reader may not read
    When Alice sends more messages than one sync response carries
    And Ben sends a summary to Alice and the answer is lost
    And Alice revokes the access of Ben
    And Alice's queued frames reach Ben alone
    And Alice sends these messages:
      | Message          |
      | After revocation |
    And Alice's responses to Ben leave her queue
    And Alice's queued frames reach Ben alone
    Then the replica for Ben does not hold "After revocation"

  @sync_pacing_stalled_peer
  Scenario: A node produces responses for a peer that reads nothing no faster than its sends time out
    When Alice sends 4 × MAX_SYNC_RESPONSE messages
    And Ben and Alice stay connected for 2 × SEND_TIMEOUT_MS milliseconds, Ben reading nothing
    Then Alice queued at most 3 × MAX_SYNC_RESPONSE envelopes for Ben

  @sync_pacing_in_transit_bound
  Scenario: A node sends a peer no further entries of a channel once those in transit reach their bound
    When Alice sends MAX_IN_TRANSIT + MAX_SYNC_RESPONSE messages
    And Ben sends a summary to Alice and the answer is lost
    And Alice's responses to Ben leave her queue MAX_IN_TRANSIT ÷ MAX_SYNC_RESPONSE - 1 times
    Then Alice has queued envelopes for Ben
    When Alice's responses to Ben leave her queue
    Then Alice has queued no envelopes for Ben

  @sync_pacing_departed_peer
  Scenario: A node forgets its pacing state for a peer that left once that state expires
    When Alice sends more messages than one sync response carries
    And Ben sends a summary to Alice and the answer is lost
    And Ben goes offline
    And IN_TRANSIT_MS milliseconds pass
    And Alice's node ticks
    Then Alice keeps pacing state for Ben
    When 1 millisecond passes
    And Alice's responses to Ben leave her queue
    Then Alice has queued no envelopes for Ben
    When Alice's node ticks
    Then Alice keeps no pacing state for Ben

  @sync_pacing_returning_peer
  Scenario: Entries in transit to a peer that returns before they expire are passed over until its summaries show them lost
    When Ben sends a summary to Alice and the answer is lost
    And Ben goes offline
    And IN_TRANSIT_MS milliseconds pass
    And Alice's node ticks
    And Ben comes online
    And Ben sends a summary to Alice and the answer is lost
    Then the answer carries no envelopes
    When Ben sends a summary to Alice
    Then the answer carries envelopes
    And Ben reads these messages: "Missed"

  @sync_bindings_until_held
  Scenario: A node stops sending its transport bindings once the peer shows it holds them
    When Alice sends a summary to Ben
    Then the summary carries no transport bindings
    When 2 minutes pass
    And Alice sends a summary to Ben
    Then the summary carries transport bindings
