@revisions
Feature: Signed chat revisions

  Rule: A detachable chat keeps its signed header without the ciphertext

    Scenario Outline: Detach a <suite> message
      Given a direct conversation using the <suite> suite
      Then removing the ciphertext preserves the signature and message ID
      And the original ciphertext opens but a changed ciphertext is refused
      And a fork between two headers at one position survives wire encoding

      Examples:
        | suite        |
        | classic      |
        | post-quantum |
        | hybrid       |

  Rule: A revision requires a detachable envelope with the matching retraction target

    Scenario: Edits and retractions use the detachable version
      Given a direct conversation using the classic suite
      Then the detachable version accepts edits and retractions and the operator version refuses both
      And a retraction with the longest reason needs its visible target
      And a reason one byte over the limit cannot be sealed
      And a chat without a detachable commitment cannot use the detachable version

  Rule: Only the original author can edit a chat in the same stream within the inclusive window

    Background:
      Given a direct conversation using the classic suite

    Scenario Outline: Both boundaries belong to the window
      When the author edits the chat <time>
      Then the protocol accepts the body

      Examples:
        | time                   |
        | at the original time   |
        | at the end of the window |

    Scenario Outline: Reject an edit <change>
      When the proposed edit is <change>
      Then the protocol refuses the body: "<reason>"

      Examples:
        | change                       | reason                                  |
        | one millisecond too early    | edit is outside the edit window          |
        | one millisecond too late     | edit is outside the edit window          |
        | for a reaction               | only a chat message can be edited        |
        | for a different message      | edit names another entry                 |
        | by a different author        | only the original's author can edit it   |
        | in another channel           | edit is outside the original's stream    |
        | in another sub-channel       | edit is outside the original's stream    |
        | a chat instead of an edit    | entry is not an edit                     |
