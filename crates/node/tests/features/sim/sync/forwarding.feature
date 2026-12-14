Feature: Forwarding stored entries

  A node passes each entry it stores on to its other peers that may read
  it. Entries stored in one event share frames, and an entry from a peer
  is passed on only while it is new: a returning member's catch-up
  reaches each other peer through that peer's own sync (ADR 0089).

  Background:
    Given Alice creates a channel
    And these participants join the channel:
      | Participant | Role   |
      | Ben         | reader |
      | Cara        | reader |
    And the replicas synchronize

  @forwarding_shared_frames
  Scenario: Entries written together leave in shared frames
    When Alice sends these messages:
      | Message |
      | One     |
      | Two     |
      | Three   |
    And Alice's queued frames reach Ben alone
    Then the answer carries 3 envelopes in 1 frame
    And Ben reads these messages:
      | Message |
      | One     |
      | Two     |
      | Three   |

  @forwarding_new_entry
  Scenario: A new entry from a peer is passed on
    When Alice sends these messages:
      | Message |
      | Fresh   |
    And Alice's queued frames reach Ben alone
    Then Ben has queued envelopes for Cara

  @forwarding_old_entry
  Scenario: An entry that arrives after the relay window is not passed on
    When Alice sends these messages:
      | Message |
      | Late    |
    And the relay window passes
    And Alice's queued frames reach Ben alone
    Then Ben reads these messages: "Late"
    And Ben has queued no envelopes for Cara
