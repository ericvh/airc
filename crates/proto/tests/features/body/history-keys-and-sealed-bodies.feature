Feature: Stateless rules of history keys and sealed bodies
  The author prepares a body that the protocol accepts, changes the fields
  that the scenario names, and writes the body as an entry of its log.
  The protocol refuses a body when the author cannot write it and a reader
  cannot open an entry that holds it, both for the reason that the
  scenario states.

  Rule: History keys name another channel as their source and a cutover of the suite of the source

    Scenario: The protocol accepts history keys of another group channel
      Given history keys in a group channel
      When the author writes the body
      Then the protocol accepts the body

    Scenario Outline: The protocol refuses history keys whose <field> is <value>
      Given history keys in a group channel
      And its <field> is <value>
      When the author writes the body
      Then the protocol refuses the body: "invalid history key delivery"

      Examples:
        | field   | value                      |
        | source  | the channel                |
        | cutover | a cutover of another suite |

  Rule: History keys hold a wrap for an identity of the suite of the channel

    Scenario Outline: The protocol refuses history keys whose <field> is <value>
      Given history keys in a group channel
      And its <field> is <value>
      When the author writes the body
      Then the protocol refuses the body: "invalid history key delivery"

      Examples:
        | field             | value                             |
        | recipient         | identity 1 of another suite       |
        | encapsulation     | an encapsulation of another suite |
        | wrapped keys size | 0                                 |

  Rule: A sealed body that is not detachable names an epoch of the suite of the channel and holds ciphertext

    Scenario: The protocol accepts a sealed body with ciphertext
      Given a sealed body in a group channel
      When the author writes the body
      Then the protocol accepts the body

    Scenario Outline: The protocol refuses a sealed body whose <field> is <value>
      Given a sealed body in a group channel
      And its <field> is <value>
      When the author writes the body
      Then the protocol refuses the body: "<reason>"

      Examples:
        | field           | value                     | reason                               |
        | epoch           | an epoch of another suite | message reference uses another suite |
        | ciphertext size | 0                         | empty sealed body                    |
