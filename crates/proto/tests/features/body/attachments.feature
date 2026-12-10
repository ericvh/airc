Feature: Stateless rules of attachment pieces
  An attachment travels as pieces. Each piece is one body. A scenario
  names a limit and does not state its value.
  The protocol refuses a body when the author cannot write it and a reader
  cannot open an entry that holds it, both for the reason that the
  scenario states.

  Rule: A piece names the hash of its attachment in the suite of the channel

    Scenario: The protocol accepts a piece with a hash of the channel
      Given an attachment piece in a group channel
      When the author writes the body
      Then the protocol accepts the body

    Scenario: The protocol refuses a piece with a hash of another suite
      Given an attachment piece in a group channel
      And its hash is a hash of another suite
      When the author writes the body
      Then the protocol refuses the body: "invalid attachment piece"

  Rule: A piece holds from one byte to the piece size, and a piece of the piece size goes in one entry

    Scenario Outline: The protocol accepts a piece with <size> bytes
      Given an attachment piece in a group channel
      And it has <size> bytes
      When the author writes the body
      Then the protocol accepts the body

      Examples:
        | size     |
        | 1        |
        | the most |

    Scenario: The protocol refuses a piece without bytes
      Given an attachment piece in a group channel
      And it has 0 bytes
      When the author writes the body
      Then the protocol refuses the body: "invalid attachment piece"

    Scenario: The protocol refuses a piece with 1 more than the most bytes
      Given an attachment piece in a group channel
      And it has 1 more than the most bytes
      When the author writes the body
      Then the protocol refuses the body: the attachment piece is too large

  Rule: The index of a piece is less than the number of pieces of the largest attachment

    Scenario: The protocol accepts the index of the last piece of the largest attachment
      Given an attachment piece in a group channel
      And its index is the number of pieces of the largest attachment - 1
      When the author writes the body
      Then the protocol accepts the body

    Scenario: The protocol refuses the index after the last piece of the largest attachment
      Given an attachment piece in a group channel
      And its index is the number of pieces of the largest attachment
      When the author writes the body
      Then the protocol refuses the body: "invalid attachment piece"
