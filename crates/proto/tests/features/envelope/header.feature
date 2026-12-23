@envelope @header
Feature: Stateless rules of the header of an entry
  The author signs one entry of its log. A reader opens the signed
  envelope and its sealed body. Messages 1 to 4 are references to other
  entries, in ascending order. An ACL reference names a membership
  operation. A scenario names a limit and does not state its value.
  The protocol refuses an entry when the author cannot sign it and a reader
  cannot open it, both for the reason that the scenario states.

  Rule: An entry names the previous entry of its author, except at log position 0

    Scenario Outline: The protocol accepts an entry at log position <position> with the previous entry <previous>
      Given a group channel entry with a message
      And the entry's log position is <position>
      And the entry's previous entry is <previous>
      When the author signs the entry
      Then the protocol accepts the entry

      Examples:
        | position               | previous  |
        | 0                      | none      |
        | 1                      | message 1 |
        | the largest number - 1 | message 1 |

    Scenario Outline: The protocol refuses an entry at log position <position> with the previous entry <previous>
      Given a group channel entry with a message
      And the entry's log position is <position>
      And the entry's previous entry is <previous>
      When the author signs the entry
      Then the protocol refuses the entry: "<reason>"

      Examples:
        | position           | previous  | reason                               |
        | 0                  | message 1 | prev must be absent exactly at seq 0 |
        | 1                  | none      | prev must be absent exactly at seq 0 |
        | the largest number | message 1 | log position is too large            |

  Rule: An entry after log position 0 can name the previous control entry of its author

    Scenario Outline: The protocol accepts an entry at log position 1 with the previous control entry <control>
      Given a group channel entry with a message
      And the entry's log position is 1
      And the entry's previous entry is message 1
      And the entry's previous control entry is <control>
      When the author signs the entry
      Then the protocol accepts the entry

      Examples:
        | control   |
        | none      |
        | message 1 |
        | message 2 |

    Scenario: The protocol refuses an entry at log position 0 with a previous control entry
      Given a group channel entry with a message
      And the entry's previous control entry is message 1
      When the author signs the entry
      Then the protocol refuses the entry: "control_prev must be absent at seq 0"

  Rule: Parents and ACL references are in ascending order, each one time

    Scenario Outline: The protocol accepts an entry whose <field> are message 1, message 2
      Given a group channel entry with a message
      And the entry's <field> are message 1, message 2
      When the author signs the entry
      Then the protocol accepts the entry

      Examples:
        | field          |
        | parents        |
        | ACL references |

    Scenario Outline: The protocol refuses an entry whose <field> are <references>
      Given a group channel entry with a message
      And the entry's <field> are <references>
      When the author signs the entry
      Then the protocol refuses the entry: "<reason>"

      Examples:
        | field          | references           | reason                             |
        | parents        | message 2, message 1 | parents are not strictly ascending |
        | parents        | message 1, message 1 | parents are not strictly ascending |
        | ACL references | message 2, message 1 | auth is not strictly ascending     |
        | ACL references | message 1, message 1 | auth is not strictly ascending     |

  Rule: An entry has no more parents and ACL references than the largest number of each

    Scenario Outline: The protocol accepts an entry with the most <field>
      Given a group channel entry with a message
      And the entry has the most <field>
      When the author signs the entry
      Then the protocol accepts the entry

      Examples:
        | field          |
        | parents        |
        | ACL references |

    Scenario Outline: The protocol refuses an entry with 1 more than the most <field>
      Given a group channel entry with a message
      And the entry has 1 more than the most <field>
      When the author signs the entry
      Then the protocol refuses the entry: the <what> are too large

      Examples:
        | field          | what    |
        | parents        | parents |
        | ACL references | auth    |

  Rule: The parents do not repeat the previous entry

    Scenario Outline: The protocol <result> an entry after message 1 whose parent is <parent>
      Given a group channel entry with a message
      And the entry's log position is 1
      And the entry's previous entry is message 1
      And the entry's parents are <parent>
      When the author signs the entry
      Then the protocol <outcome>

      Examples:
        | parent    | result  | outcome                                       |
        | message 2 | accepts | accepts the entry                             |
        | message 1 | refuses | refuses the entry: "prev repeated in parents" |

  Rule: Each reference in a header is of the suite of the channel

    Scenario Outline: The protocol refuses an entry whose <field> is a message of another suite
      Given a group channel entry with a message
      And the entry's log position is 1
      And the entry's previous entry is message 1
      And the entry's <field> is a message of another suite
      When the author signs the entry
      Then the protocol refuses the entry: "message reference uses another suite"

      Examples:
        | field                  |
        | previous entry         |
        | previous control entry |
        | parents                |
        | ACL references         |
        | sub-channel            |

  Rule: A group channel entry has ACL references, and a genesis and a direct channel entry have none

    Scenario Outline: The protocol accepts a <channel> channel entry with <body> whose ACL references are <references>
      Given a <channel> channel entry with <body>
      And the entry's ACL references are <references>
      When the author signs the entry
      Then the protocol accepts the entry

      Examples:
        | channel | body      | references |
        | group   | a message | message 1  |
        | group   | a leave   | message 1  |
        | group   | a genesis | none       |
        | direct  | a message | none       |
        | direct  | a rekey   | none       |

    Scenario Outline: The protocol refuses a <channel> channel entry with <body> whose ACL references are <references>
      Given a <channel> channel entry with <body>
      And the entry's ACL references are <references>
      When the author signs the entry
      Then the protocol refuses the entry: "auth must be empty in direct channels and on the genesis, and present otherwise"

      Examples:
        | channel | body      | references |
        | group   | a message | none       |
        | group   | a leave   | none       |
        | group   | a genesis | message 1  |
        | direct  | a message | message 1  |
        | direct  | a rekey   | message 1  |

  Rule: Only content of a group channel can be in a sub-channel

    Scenario: The author signs the sub-channel of an entry
      Given a group channel entry with a message
      And the entry's sub-channel is message 1
      When the author signs the entry
      Then the protocol accepts the entry
      And the same entry without the sub-channel has another ID

    Scenario Outline: The protocol refuses a <channel> channel entry with <body> in a sub-channel
      Given a <channel> channel entry with <body>
      And the entry's sub-channel is message 1
      When the author signs the entry
      Then the protocol refuses the entry: "sub-channel tag outside group content"

      Examples:
        | channel | body                   |
        | direct  | a message              |
        | group   | a leave                |
        | group   | a key request          |
        | group   | a sub-channel creation |
        | group   | a retraction           |

  Rule: A genesis is entry 0 of its creator in the channel that it gives

    Scenario Outline: The protocol refuses a genesis entry whose <field> is <value>
      Given a group channel entry with a genesis
      And the entry's <field> is <value>
      When the author signs the entry
      Then the protocol refuses the entry: "<reason>"

      Examples:
        | field   | value                 | reason                                  |
        | channel | another group channel | genesis does not hash to the channel ID |
        | author  | another identity      | genesis is not the creator's entry 0    |

    Scenario: The protocol refuses a genesis at log position 1
      Given a group channel entry with a genesis
      And the entry's log position is 1
      And the entry's previous entry is message 1
      When the author signs the entry
      Then the protocol refuses the entry: "genesis is not the creator's entry 0"
