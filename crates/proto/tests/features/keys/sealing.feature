@sealing
Feature: Sealed content and epoch keys

  Rule: Content needs the correct key, chain and log position

    Scenario Outline: Open padded messages with the <suite> suite
      Given the group uses the <suite> suite
      Then two short chats hide the text, have equal ciphertext lengths and open at their positions
      And the first chat refuses another key, a control key, another author and another position
      And the control chain refuses a chat and a membership operation

      Examples:
        | suite        |
        | classic      |
        | post-quantum |
        | hybrid       |

  Rule: A key wrap authenticates the channel, author, position and recipient

    Scenario Outline: Recover the original <suite> key bundle
      Given the group uses the <suite> suite
      Then the addressed recipient alone opens the original key bundle
      And a changed channel, author, position or recipient prevents opening the wrap
      And changing the first or last encapsulation byte prevents opening the wrap

      Examples:
        | suite        |
        | classic      |
        | post-quantum |
        | hybrid       |

    Scenario: The largest hybrid update fits in an envelope
      Given the group uses the hybrid suite
      Then a signed epoch update with the most wraps fits and survives wire encoding
