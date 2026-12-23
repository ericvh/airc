@envelope @versions
Feature: Versions of an envelope
  The version of an envelope is a part of the wire contract, so a scenario
  states its number. The author seals a body, signs the entry in the
  version that the scenario names, and a reader opens both. A reader checks
  a sealed body against the version after decryption.
  The protocol refuses a body in a version when the author cannot write it
  and a reader cannot open an entry that holds it, both for the reason that
  the scenario states. The version also selects the form of the recipients
  of a key update, so a reader cannot decode the other form.

  Rule: Outside a run, the body selects the version that the author writes

    Scenario Outline: The author writes <body> of a <channel> channel in version <version>
      Given <body> in a <channel> channel
      Then the author writes it in version <version>

      Examples:
        | body                         | channel | version |
        | a message                    | group   | 21      |
        | a reaction                   | group   | 21      |
        | an attachment piece          | group   | 21      |
        | an edit                      | group   | 21      |
        | a retraction                 | group   | 21      |
        | a moderation notice          | direct  | 21      |
        | a channel policy             | group   | 21      |
        | a task request               | group   | 17      |
        | a task progress              | group   | 17      |
        | a task result                | group   | 17      |
        | a task cancellation          | group   | 17      |
        | a forward                    | group   | 17      |
        | a card                       | group   | 17      |
        | a status                     | group   | 17      |
        | a key request                | group   | 17      |
        | a contract declaration       | group   | 17      |
        | a quorum declaration         | group   | 17      |
        | a sub-channel creation       | group   | 17      |
        | a sub-channel edit           | group   | 17      |
        | a sub-channel mention notice | group   | 17      |
        | a genesis                    | group   | 17      |
        | a grant                      | group   | 17      |
        | a removal                    | group   | 17      |
        | a leave                      | group   | 17      |
        | a rekey                      | group   | 17      |
        | a rekey                      | direct  | 17      |
        | a mailbox authorization      | group   | 17      |
        | a seat rotation              | group   | 17      |
        | a demotion                   | group   | 18      |
        | history keys                 | group   | 19      |
        | a forge change               | group   | 20      |
        | a guide publication          | group   | 20      |
        | a sub-channel forge edit     | group   | 20      |

    Scenario: The author writes a rekey that names its recipients by their fingerprints in version 22
      Given a rekey in a group channel
      And its recipients are named by their fingerprints
      Then the author writes it in version 22

  Rule: Each version admits a fixed set of bodies

    Scenario Outline: The protocol accepts <body> in version <version>
      Given <body> in a group channel
      When the author writes the body in version <version>
      Then the protocol accepts the body

      Examples:
        | body                     | version |
        | a message                | 15      |
        | a grant                  | 15      |
        | a sub-channel creation   | 15      |
        | a sub-channel edit       | 15      |
        | a quorum declaration     | 15      |
        | a forward                | 16      |
        | a message                | 17      |
        | a reaction               | 17      |
        | an attachment piece      | 17      |
        | a forward                | 17      |
        | a genesis                | 17      |
        | a sub-channel edit       | 17      |
        | a demotion               | 18      |
        | history keys             | 19      |
        | a forge change           | 20      |
        | a guide publication      | 20      |
        | a sub-channel forge edit | 20      |
        | a message                | 21      |
        | an edit                  | 21      |
        | a retraction             | 21      |
        | a channel policy         | 21      |
        | a message                | 23      |
        | a reaction               | 23      |
        | an attachment piece      | 23      |
        | an edit                  | 23      |
        | a retraction             | 23      |
        | a channel policy         | 23      |

    Scenario Outline: The protocol refuses <body> in version <version>
      Given <body> in a group channel
      When the author writes the body in version <version>
      Then the protocol refuses the body: "body is not of the envelope version"

      Examples:
        | body                     | version |
        | a forward                | 15      |
        | a demotion               | 15      |
        | history keys             | 15      |
        | a forge change           | 15      |
        | a guide publication      | 15      |
        | a sub-channel forge edit | 15      |
        | an edit                  | 15      |
        | a retraction             | 15      |
        | a channel policy         | 15      |
        | a message                | 16      |
        | a genesis                | 16      |
        | a demotion               | 17      |
        | history keys             | 17      |
        | a forge change           | 17      |
        | a guide publication      | 17      |
        | a sub-channel forge edit | 17      |
        | an edit                  | 17      |
        | a retraction             | 17      |
        | a channel policy         | 17      |
        | a genesis                | 18      |
        | a grant                  | 18      |
        | a message                | 19      |
        | a sub-channel edit       | 20      |
        | a message                | 20      |
        | a forward                | 21      |
        | a leave                  | 21      |
        | a sub-channel creation   | 21      |
        | a forward                | 23      |
        | a status                 | 23      |

    Scenario Outline: The protocol accepts a moderation notice in version <version>
      Given a moderation notice in a direct channel
      When the author writes the body in version <version>
      Then the protocol accepts the body

      Examples:
        | version |
        | 21      |
        | 23      |

  Rule: The operator role is in version 17 and not in version 15

    Scenario Outline: The protocol accepts <body> whose <field> is operator in version 17
      Given <body> in a group channel
      And its <field> is operator
      When the author writes the body in version 17
      Then the protocol accepts the body

      Examples:
        | body                 | field           |
        | a grant              | role            |
        | a quorum declaration | electorate role |

    Scenario Outline: The protocol refuses <body> whose <field> is operator in version 15
      Given <body> in a group channel
      And its <field> is operator
      When the author writes the body in version 15
      Then the protocol refuses the body: "body is not of the envelope version"

      Examples:
        | body                 | field           |
        | a grant              | role            |
        | a quorum declaration | electorate role |

  Rule: Only a key update of version 22 names its recipients by the fingerprints of their keys

    Scenario Outline: The protocol refuses <body> in version 22
      Given <body> in a group channel
      When the author writes the body in version 22
      Then the protocol refuses the body: "recipients are named in version 22 alone"

      Examples:
        | body      |
        | a leave   |
        | a message |

    Scenario Outline: A rekey with recipients named by their <form> cannot be in version <version>
      Given a rekey in a group channel
      And its recipients are named by their <form>
      Then the author cannot write it in version <version>: "recipients are named in version 22 alone"
      And a reader cannot decode it from an entry of version <version>

      Examples:
        | form         | version |
        | keys         | 22      |
        | fingerprints | 15      |
        | fingerprints | 17      |

    Scenario: The protocol refuses a direct channel rekey that names its recipients by their fingerprints
      Given a rekey in a direct channel
      And its recipients are named by their fingerprints
      When the author writes the body in version 22
      Then the protocol refuses the body: "body is not of the envelope version"

  Rule: An envelope of any other version does not verify

    Scenario Outline: The protocol refuses a message in <version>
      Given a message in a group channel
      When the author writes the body in <version>
      Then the protocol refuses the body: "unsupported envelope version"

      Examples:
        | version                       |
        | the version after the newest  |
        | the version before the oldest |
