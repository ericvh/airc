@addressing
Feature: Signed group message targets

  Scenario Outline: A chat with <target> <result> <reader>
    Then a group chat with <target> <result> <reader>

    Examples:
      | target              | result    | reader   |
      | plain text          | skips     | bot      |
      | a bot mention       | addresses | bot      |
      | a bot mention       | skips     | sibling  |
      | a bot mention       | skips     | author   |
      | an owner mention    | addresses | bot      |
      | an owner mention    | addresses | sibling  |
      | an owner mention    | skips     | stranger |
      | an everyone mention | addresses | stranger |

  Scenario: Ordered mentions end on character boundaries
    When the author signs "@a @b" with mention spans 0..2, 3..5
    Then the protocol accepts the body

  Scenario Outline: Reject invalid offsets <spans> in <text>
    When the author signs "<text>" with mention spans <spans>
    Then the protocol refuses the body: "<reason>"

    Examples:
      | text  | spans      | reason                                 |
      | @a    | 0..3       | mention span out of range              |
      | @a    | 1..1       | mention span out of range              |
      | é     | 0..1       | mention span splits a character        |
      | @a @b | 3..5, 0..2 | mention spans overlap or are unordered |
      | @a @b | 0..4, 3..5 | mention spans overlap or are unordered |

  Rule: Text in a direct channel addresses the other member

    Scenario Outline: <body> in a direct channel <result> <reader>
      Then <body> in the direct channel <result> <reader>

      Examples:
        | body            | result    | reader           |
        | a message       | addresses | the other member |
        | a message       | skips     | its author       |
        | a forward       | addresses | the other member |
        | a task request  | addresses | the other member |
        | a task progress | addresses | the other member |
        | a task result   | addresses | the other member |
