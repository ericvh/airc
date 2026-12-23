@private_references
Feature: Participant references in direct messages

  A reference to a third participant in a direct message carries that
  participant's identity key only when the sender and the recipient share
  an open group with them (ADR 0078). Otherwise the reference stays text.
  The simulator records every datagram the nodes send, with its endpoints.
  Message bodies are encrypted on the network, so the decoded copy is the
  check for disclosure inside the message.

  Background:
    Given Alice creates a channel
    And Bob joins as a writer

  Scenario Outline: A reference names Charlie to Bob only where Bob shares a group with him
    Given <members> share a group "evidence"
    And the replicas synchronize
    When the network records every datagram
    And Alice sends "Charlie can review this" directly to Bob with a reference to Charlie
    And Alice and Bob synchronize alone
    Then Bob reads these messages in the direct channel: "Charlie can review this"
    And Bob's copy of "Charlie can review this" refers to <referenced>
    And the recorded datagrams show this of Charlie:
      | Observation                       | Datagrams |
      | addressed to or from the endpoint | none      |
      | carrying the identity key         | none      |
      | carrying the author name          | none      |
      | carrying the endpoint             | none      |

    Examples:
      | members                | referenced |
      | Alice and Charlie      | nobody     |
      | Charlie and Alice      | nobody     |
      | Alice, Bob and Charlie | Charlie    |

  Scenario: The recorder finds Charlie's identity key and endpoint in a plaintext admission
    When the network records every datagram
    And Alice, Bob and Charlie share a group "evidence"
    And the replicas synchronize
    Then the recorded datagrams show this of Charlie:
      | Observation                       | Datagrams |
      | addressed to or from the endpoint | some      |
      | carrying the identity key         | some      |
