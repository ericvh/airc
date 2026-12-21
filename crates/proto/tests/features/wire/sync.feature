@wire
Feature: Sync datagrams

  A peer writes a sync message as a datagram. The first byte is the sync
  version. This build writes sync 11, reads sync 9 to 11, and refuses
  other versions. Sync 9 is sync 10 without a summary's bare positions.
  Sync 11 carries each author's key once in an envelope batch and names
  each summary author by fingerprint. The receiver puts the keys back, so
  payloads, IDs and signatures stay the same.

  Rule: A datagram of a supported version decodes to the message it encoded

    Scenario Outline: <message> survives encoding at sync <version>
      Given <message> of a group channel
      When a peer encodes the message at sync <version>
      Then the decoded datagram is the original message
      And the datagram starts with that sync version

      Examples:
        | message           | version |
        | an envelope batch | 11      |
        | a fork            | 11      |
        | a summary         | 11      |
        | an envelope batch | 10      |
        | a fork            | 10      |
        | a summary         | 10      |
        | an envelope batch | 9       |
        | a fork            | 9       |
        | a summary         | 9       |

    Scenario: Sync 9 drops the bare positions of a summary
      Given a summary of a group channel
      When a peer encodes the message at sync 9
      Then the decoded summary has no bare positions
      And every other field of the summary is unchanged

    Scenario Outline: Sync 9 and sync 10 encode <message> the same after the version byte
      Given <message> of a group channel
      When a peer encodes the message at sync 10
      And a peer encodes the same message at sync 9
      Then the two datagrams agree after the version byte

      Examples:
        | message           |
        | a fork            |
        | an envelope batch |

    Scenario Outline: The default encoder writes <message> at sync 11
      Given <message> of a group channel
      When a peer encodes the message at the default sync version
      Then the datagram starts with sync version 11
      And the decoded datagram is the original message

      Examples:
        | message           |
        | an envelope batch |
        | a fork            |
        | a summary         |
        | a fetch           |

  Rule: This build refuses a datagram of an unsupported version

    Scenario Outline: Refuse <message> when its version is <bound>
      Given <message> of a group channel
      When a peer encodes the message at the default sync version
      And the datagram version byte is <bound>
      Then decoding fails with "unsupported wire version"

      Examples:
        | message           | bound                                       |
        | an envelope batch | one below the oldest supported sync version |
        | an envelope batch | one above the current sync version          |
        | a fork            | one below the oldest supported sync version |
        | a fork            | one above the current sync version          |
        | a summary         | one below the oldest supported sync version |
        | a summary         | one above the current sync version          |

    Scenario: Refuse an empty datagram
      When a peer decodes an empty datagram
      Then decoding fails with "empty datagram"

    Scenario Outline: Refuse encoding <message> below the oldest supported version
      Given <message> of a group channel
      When a peer tries to encode the message below the oldest supported sync version
      Then encoding the datagram fails

      Examples:
        | message           |
        | an envelope batch |
        | a fork            |
        | a summary         |

  Rule: A payload cut of its author joins back to the original bytes

    Scenario Outline: Cut and join a <suite> envelope payload
      Given a signed chat of the <suite> suite
      When a peer cuts the author from the payload
      Then the cut names the original author
      And the cut and the author key together have the payload length
      And joining the cut with the author restores the payload
      And joining a truncated cut fails

      Examples:
        | suite   |
        | classic |
        | hybrid  |

  Rule: A sync 11 batch carries each repeated key once

    Scenario Outline: A <suite> batch of one author carries the author key once
      Given three chats of one <suite> author and one payload that is no envelope
      When a peer encodes the batch at sync 11
      Then the decoded datagram is the original message
      And the sync 11 batch is shorter than the sync 10 batch by at least two author keys

      Examples:
        | suite   |
        | classic |
        | hybrid  |

    Scenario: A hybrid batch of key updates carries each repeated key once
      Given two hybrid key updates that share nine recipients
      When a peer encodes the batch at sync 11
      Then the decoded datagram is the original message
      And the sync 10 batch is longer by the repeated keys

    Scenario: A hybrid run carries its signature once
      Given a run of eight hybrid chats
      When a peer encodes the batch at sync 11
      Then the decoded envelopes are the original run
      And each decoded envelope opens
      And the datagram is shorter than the payloads plus each run signature once

  Rule: A sync 11 batch bounds the signatures and entries it holds

    Scenario: A run of the most entries is accepted
      Given a run of the most batch entries
      When a peer encodes the batch at sync 11
      Then decoding the datagram succeeds

    Scenario: A run of one more than the most entries is refused
      Given a run of 1 more than the most batch entries
      When a peer encodes the batch at sync 11
      Then decoding the datagram fails

    Scenario: The most whole envelopes are accepted
      Given the most whole envelopes of a batch
      When a peer encodes the batch at sync 11
      Then decoding the datagram succeeds

    Scenario: One more than the most whole envelopes is refused
      Given 1 more than the most whole envelopes of a batch
      When a peer encodes the batch at sync 11
      Then decoding the datagram fails

    Scenario: Sync 10 refuses a run of one more than the most signatures
      Given a run of 1 more than the most batch signatures
      When a peer encodes the batch at sync 10
      Then decoding the datagram fails

  Rule: A sync 11 summary names each author by fingerprint

    Scenario: Sixteen hybrid authors cost less at sync 11 than at sync 10
      Given a summary of sixteen hybrid authors
      When a peer encodes the summary at sync 10 and at sync 11
      Then each author of the sync 11 summary takes at most 120 bytes
      And each author of the sync 10 summary takes more than 2000 bytes
