Feature: Pacing sync responses of large entries

  A peer has at most 64 KiB in flight, or one larger datagram, so a live
  push waits only for the datagram on the link, never behind queued
  responses, whatever the size of the entries they carry (ADR 0086). A key
  update for many hybrid recipients is such an entry.

  Background:
    Given Alice creates a hybrid channel
    And these participants join the channel:
      | Participant | Role   |
      | Ben         | reader |
    And the replicas synchronize
    When Ben goes offline
    And Alice admits 70 readers who stay offline
    And Alice revokes the access of Reader1
    And Ben comes online

  @sync_pacing_large_entries
  Scenario: A pushed message overtakes responses of entries larger than the bytes a peer may have in flight
    Then Alice holds an entry of more than 100 KiB
    When Ben and Alice stay connected for 30 seconds at 512 KiB/s, Alice sending "Live" after 1 second
    Then no datagram of envelopes was sent before a pushed message queued ahead of it
    And responses carried no envelope to Ben twice
    And the replicas for Ben and Alice have the same valid entries
    And Ben reads these messages: "Live"
