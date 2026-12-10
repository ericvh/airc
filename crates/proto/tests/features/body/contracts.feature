Feature: Stateless rules of contract operations
  A contract gives leases on named tokens. Its operations are control
  entries. A scenario names a limit and does not state its value.
  The protocol refuses a body when the author cannot write it and a reader
  cannot open an entry that holds it, both for the reason that the
  scenario states.

  Rule: A contract operation names entries and identities of the suite of the channel

    Scenario Outline: The protocol accepts <operation>
      Given <operation> in a group channel
      When the author writes the body
      Then the protocol accepts the body

      Examples:
        | operation              |
        | a contract declaration |
        | a lease request        |
        | a lease grant          |
        | a lease extension      |

    Scenario Outline: The protocol refuses <operation> whose <field> is <value>
      Given <operation> in a group channel
      And its <field> is <value>
      When the author writes the body
      Then the protocol refuses the body: "<reason>"

      Examples:
        | operation              | field        | value                       | reason                               |
        | a contract declaration | arbiter      | identity 1 of another suite | arbiter uses another suite           |
        | a lease request        | contract     | a message of another suite  | message reference uses another suite |
        | a lease grant          | entry author | identity 1 of another suite | invalid contract entry position      |
        | a lease extension      | entry author | identity 1 of another suite | invalid contract entry position      |

  Rule: A contract and a token have a name

    Scenario Outline: The protocol refuses <operation> whose <field> is ""
      Given <operation> in a group channel
      And its <field> is ""
      When the author writes the body
      Then the protocol refuses the body: "empty name"

      Examples:
        | operation              | field |
        | a contract declaration | name  |
        | a lease request        | token |

  Rule: A lease grant and a lease extension name an entry before the last log position

    Scenario Outline: The protocol accepts <operation> for the entry before the last log position
      Given <operation> in a group channel
      And its entry log position is the last - 1
      When the author writes the body
      Then the protocol accepts the body

      Examples:
        | operation         |
        | a lease grant     |
        | a lease extension |

    Scenario Outline: The protocol refuses <operation> for the entry at the last log position
      Given <operation> in a group channel
      And its entry log position is the last
      When the author writes the body
      Then the protocol refuses the body: "invalid contract entry position"

      Examples:
        | operation         |
        | a lease grant     |
        | a lease extension |

  Rule: A contract has from one slot to the largest number of slots

    Scenario Outline: The protocol accepts a contract declaration with <slots> slots
      Given a contract declaration in a group channel
      And it has <slots> slots
      When the author writes the body
      Then the protocol accepts the body

      Examples:
        | slots    |
        | 1        |
        | the most |

    Scenario Outline: The protocol refuses a contract declaration with <slots> slots
      Given a contract declaration in a group channel
      And it has <slots> slots
      When the author writes the body
      Then the protocol refuses the body: "slots out of range"

      Examples:
        | slots                |
        | 0                    |
        | 1 more than the most |

  Rule: The lease duration of a contract is from the shortest to the longest

    Scenario Outline: The protocol accepts a contract declaration whose lease is <lease>
      Given a contract declaration in a group channel
      And its lease is <lease>
      When the author writes the body
      Then the protocol accepts the body

      Examples:
        | lease        |
        | the shortest |
        | the longest  |

    Scenario Outline: The protocol refuses a contract declaration whose lease is <lease>
      Given a contract declaration in a group channel
      And its lease is <lease>
      When the author writes the body
      Then the protocol refuses the body: "lease duration or margin out of range"

      Examples:
        | lease            |
        | the shortest - 1 |
        | the longest + 1  |

  Rule: The margin of a contract is shorter than its lease duration

    Scenario: The protocol accepts a margin that is 1 ms shorter than the lease
      Given a contract declaration in a group channel
      And its margin is its lease - 1
      When the author writes the body
      Then the protocol accepts the body

    Scenario: The protocol refuses a margin that is as long as the lease
      Given a contract declaration in a group channel
      And its margin is its lease
      When the author writes the body
      Then the protocol refuses the body: "lease duration or margin out of range"

  Rule: Each lease operation names a contract and entries of the suite of the channel

    Scenario Outline: The protocol accepts <operation>
      Given <operation> in a group channel
      When the author writes the body
      Then the protocol accepts the body

      Examples:
        | operation       |
        | a lease renewal |
        | a lease release |
        | a lease end     |

    Scenario Outline: The protocol refuses <operation> whose <field> is a message of another suite
      Given <operation> in a group channel
      And its <field> is a message of another suite
      When the author writes the body
      Then the protocol refuses the body: "message reference uses another suite"

      Examples:
        | operation         | field    |
        | a lease grant     | contract |
        | a lease grant     | entry    |
        | a lease extension | contract |
        | a lease extension | grant    |
        | a lease extension | entry    |
        | a lease renewal   | contract |
        | a lease renewal   | grant    |
        | a lease release   | contract |
        | a lease release   | request  |
        | a lease end       | contract |
        | a lease end       | grant    |

  Rule: The name of a contract and of a token is not larger than the largest name size

    Scenario Outline: The protocol accepts <operation> whose <field> has the most bytes
      Given <operation> in a group channel
      And its <field> has the most bytes
      When the author writes the body
      Then the protocol accepts the body

      Examples:
        | operation              | field |
        | a contract declaration | name  |
        | a lease request        | token |

    Scenario Outline: The protocol refuses <operation> whose <field> has 1 more than the most bytes
      Given <operation> in a group channel
      And its <field> has 1 more than the most bytes
      When the author writes the body
      Then the protocol refuses the body: the <what> is too large

      Examples:
        | operation              | field | what          |
        | a contract declaration | name  | contract name |
        | a lease request        | token | token         |
