@signing
Feature: Signed chat envelopes

  Rule: The author and the recipient agree on content and identity

    Scenario Outline: Verify a <suite> chat across the wire
      Given a chat signed with the <suite> suite
      When the recipient decodes and opens the signed bytes
      Then the recipient and sender see the original envelope and suite ID
      And peeking and then verifying gives the same envelope and ID
      And signing again preserves the bytes and ID
      And a different retry key changes the ID
      And both signing paths reject a different signer

      Examples:
        | suite        |
        | classic      |
        | test         |
        | post-quantum |
        | hybrid       |

  Rule: Verification binds the bytes, domain and suite

    Scenario Outline: Refuse <input> under <suite>
      Given a chat signed with the <suite> suite
      When the recipient opens <input>
      Then opening fails with <reason>

      Examples:
        | suite        | input                              | reason             |
        | classic      | a changed payload                  | invalid signature  |
        | classic      | a changed signature                | invalid signature  |
        | post-quantum | a changed signature                | invalid signature  |
        | hybrid       | a changed signature                | invalid signature  |
        | classic      | a signed trailing byte             | noncanonical bytes |
        | test         | the chat with the default registry | unknown test suite |

    Scenario: A chat signature cannot sign a transport binding
      Given a chat signed with the classic suite
      When the signer uses the envelope domain for a transport binding
      Then the transport binding has an invalid signature

    Scenario: A channel pins the suite of each author
      When a test suite author signs for a classic channel
      Then the protocol refuses the body: "author key is not of the channel suite"
