Feature: Stateless rules of quorum operations
  A quorum operation is a control entry. A scenario names a limit and does
  not state its value. Messages 1 to 4 and identities 1 to 4 are in
  ascending order.
  The protocol refuses a body when the author cannot write it and a reader
  cannot open an entry that holds it, both for the reason that the
  scenario states.

  Rule: A quorum operation names entries of the suite of the channel

    Scenario Outline: The protocol accepts <operation>
      Given <operation> in a group channel
      When the author writes the body
      Then the protocol accepts the body

      Examples:
        | operation                  |
        | a quorum declaration       |
        | a quorum request           |
        | a quorum proposal          |
        | quorum evidence            |
        | a quorum certificate piece |

    Scenario Outline: The protocol refuses <operation> whose <field> is a message of another suite
      Given <operation> in a group channel
      And its <field> is a message of another suite
      When the author writes the body
      Then the protocol refuses the body: "quorum reference uses another suite"

      Examples:
        | operation                  | field               |
        | a quorum declaration       | roster              |
        | a quorum request           | contract            |
        | a quorum request           | renewed lease       |
        | a quorum request           | released lease      |
        | a quorum proposal          | contract            |
        | a quorum proposal          | electorate epoch    |
        | a quorum proposal          | preceding candidate |
        | a quorum proposal          | witnesses           |
        | a quorum certificate piece | contract            |
        | a quorum certificate piece | electorate epoch    |
        | a quorum certificate piece | preceding candidate |

  Rule: The decision of a quorum proposal names entries and a holder of the suite of the channel

    Scenario Outline: The protocol accepts a quorum proposal whose decision is <decision>
      Given a quorum proposal in a group channel
      And its decision is <decision>
      When the author writes the body
      Then the protocol accepts the body

      Examples:
        | decision          |
        | a grant           |
        | an extension      |
        | an end            |
        | a reconfiguration |

    Scenario: The protocol accepts a quorum proposal to end a lease that its holder released
      Given a quorum proposal in a group channel
      And its decision is an end
      And its release is a message of the channel
      When the author writes the body
      Then the protocol accepts the body

    Scenario Outline: The protocol refuses a quorum proposal whose decision is <decision> and whose <field> is <value>
      Given a quorum proposal in a group channel
      And its decision is <decision>
      And its <field> is <value>
      When the author writes the body
      Then the protocol refuses the body: "<reason>"

      Examples:
        | decision          | field     | value                       | reason                              |
        | a grant           | request   | a message of another suite  | quorum reference uses another suite |
        | a grant           | holder    | identity 1 of another suite | quorum holder uses another suite    |
        | an extension      | grant     | a message of another suite  | quorum reference uses another suite |
        | an extension      | request   | a message of another suite  | quorum reference uses another suite |
        | an end            | grant     | a message of another suite  | quorum reference uses another suite |
        | an end            | release   | a message of another suite  | quorum reference uses another suite |
        | a reconfiguration | ACL heads | a message of another suite  | quorum reference uses another suite |
        | a reconfiguration | roster    | a message of another suite  | quorum reference uses another suite |

  Rule: A reconfiguration is in a group channel and names one ACL head or more, in ascending order, each one time

    Scenario: The protocol accepts a reconfiguration whose ACL heads are message 1, message 2
      Given a quorum proposal in a group channel
      And its decision is a reconfiguration
      And its ACL heads are message 1, message 2
      When the author writes the body
      Then the protocol accepts the body

    Scenario Outline: The protocol refuses a reconfiguration whose ACL heads are <heads>
      Given a quorum proposal in a group channel
      And its decision is a reconfiguration
      And its ACL heads are <heads>
      When the author writes the body
      Then the protocol refuses the body: "invalid electorate ACL heads"

      Examples:
        | heads                |
        | none                 |
        | message 2, message 1 |
        | message 1, message 1 |

    Scenario: The protocol refuses a reconfiguration in a direct channel
      Given a quorum proposal in a direct channel
      And its decision is a reconfiguration
      When the author writes the body
      Then the protocol refuses the body: "invalid electorate ACL heads"

  Rule: The witnesses of a quorum proposal are in ascending order, each one time, and no more than the largest number of witnesses

    Scenario: The protocol accepts a quorum proposal whose witnesses are message 1, message 2
      Given a quorum proposal in a group channel
      And its witnesses are message 1, message 2
      When the author writes the body
      Then the protocol accepts the body

    Scenario Outline: The protocol refuses a quorum proposal whose witnesses are <witnesses>
      Given a quorum proposal in a group channel
      And its witnesses are <witnesses>
      When the author writes the body
      Then the protocol refuses the body: "quorum witness IDs must be sorted and unique"

      Examples:
        | witnesses            |
        | message 2, message 1 |
        | message 1, message 1 |

    Scenario: The protocol accepts a quorum proposal with the most witnesses
      Given a quorum proposal in a group channel
      And it has the most witnesses
      When the author writes the body
      Then the protocol accepts the body

    Scenario: The protocol refuses a quorum proposal with 1 more than the most witnesses
      Given a quorum proposal in a group channel
      And it has 1 more than the most witnesses
      When the author writes the body
      Then the protocol refuses the body: the quorum witnesses are too large

  Rule: An electorate of owners names one owner or more of the suite of the channel, in ascending order, each one time, and no more than the largest number of owners

    Scenario: The protocol accepts a quorum declaration whose owners are identity 1, identity 2
      Given a quorum declaration in a group channel
      And its owners are identity 1, identity 2
      When the author writes the body
      Then the protocol accepts the body

    Scenario Outline: The protocol refuses a quorum declaration whose owners are <owners>
      Given a quorum declaration in a group channel
      And its owners are <owners>
      When the author writes the body
      Then the protocol refuses the body: "invalid owner electorate"

      Examples:
        | owners                      |
        | none                        |
        | identity 2, identity 1      |
        | identity 1, identity 1      |
        | identity 1 of another suite |

    Scenario: The protocol accepts a quorum declaration with the most owners
      Given a quorum declaration in a group channel
      And it has the most owners
      When the author writes the body
      Then the protocol accepts the body

    Scenario: The protocol refuses a quorum declaration with 1 more than the most owners
      Given a quorum declaration in a group channel
      And it has 1 more than the most owners
      When the author writes the body
      Then the protocol refuses the body: the electorate owners are too large

  Rule: A quorum and a token have a name of one byte to the largest name size

    Scenario Outline: The protocol accepts <operation> whose <field> has <size> bytes
      Given <operation> in a group channel
      And its <field> has <size> bytes
      When the author writes the body
      Then the protocol accepts the body

      Examples:
        | operation            | field | size     |
        | a quorum declaration | name  | 1        |
        | a quorum declaration | name  | the most |
        | a quorum request     | token | 1        |
        | a quorum request     | token | the most |

    Scenario Outline: The protocol refuses <operation> whose <field> is ""
      Given <operation> in a group channel
      And its <field> is ""
      When the author writes the body
      Then the protocol refuses the body: "<reason>"

      Examples:
        | operation            | field | reason             |
        | a quorum declaration | name  | empty quorum name  |
        | a quorum request     | token | empty quorum token |

    Scenario: The protocol refuses a quorum proposal to grant a token without a name
      Given a quorum proposal in a group channel
      And its decision is a grant
      And its token is ""
      When the author writes the body
      Then the protocol refuses the body: "empty quorum token"

    Scenario Outline: The protocol refuses <operation> whose <field> has 1 more than the most bytes
      Given <operation> in a group channel
      And its <field> has 1 more than the most bytes
      When the author writes the body
      Then the protocol refuses the body: the <what> is too large

      Examples:
        | operation            | field | what         |
        | a quorum declaration | name  | quorum name  |
        | a quorum request     | token | quorum token |

  Rule: Only a quorum request to acquire a token can ask for automatic renewal

    Scenario: The protocol accepts a request to acquire a token with automatic renewal
      Given a quorum request in a group channel
      And its automatic renewal is yes
      When the author writes the body
      Then the protocol accepts the body

    Scenario Outline: The protocol refuses a request about <field> with automatic renewal
      Given a quorum request in a group channel
      And its <field> is a message of the channel
      And its automatic renewal is yes
      When the author writes the body
      Then the protocol refuses the body: "only an acquire request can auto-renew"

      Examples:
        | field          |
        | renewed lease  |
        | released lease |

  Rule: A quorum of leases has from one slot to the largest number of slots, a lease duration from the shortest to the longest, and a margin that is shorter

    Scenario Outline: The protocol accepts a quorum declaration whose <field> is <value>
      Given a quorum declaration in a group channel
      And its <field> is <value>
      When the author writes the body
      Then the protocol accepts the body

      Examples:
        | field  | value         |
        | lease  | the shortest  |
        | lease  | the longest   |
        | margin | its lease - 1 |

    Scenario Outline: The protocol refuses a quorum declaration whose <field> is <value>
      Given a quorum declaration in a group channel
      And its <field> is <value>
      When the author writes the body
      Then the protocol refuses the body: "invalid quorum lease parameters"

      Examples:
        | field  | value            |
        | lease  | the shortest - 1 |
        | lease  | the longest + 1  |
        | margin | its lease        |

    Scenario Outline: The protocol accepts a quorum declaration with <slots> slots
      Given a quorum declaration in a group channel
      And it has <slots> slots
      When the author writes the body
      Then the protocol accepts the body

      Examples:
        | slots    |
        | 1        |
        | the most |

    Scenario Outline: The protocol refuses a quorum declaration with <slots> slots
      Given a quorum declaration in a group channel
      And it has <slots> slots
      When the author writes the body
      Then the protocol refuses the body: "invalid quorum lease parameters"

      Examples:
        | slots                |
        | 0                    |
        | 1 more than the most |

  Rule: Quorum evidence and a quorum certificate piece hold from one statement to the largest number of statements

    Scenario Outline: The protocol accepts <operation> with the most statements
      Given <operation> in a group channel
      And it has the most statements
      When the author writes the body
      Then the protocol accepts the body

      Examples:
        | operation                  |
        | quorum evidence            |
        | a quorum certificate piece |

    Scenario Outline: The protocol refuses <operation> without statements
      Given <operation> in a group channel
      And it has 0 statements
      When the author writes the body
      Then the protocol refuses the body: "<reason>"

      Examples:
        | operation                  | reason                         |
        | quorum evidence            | empty quorum evidence          |
        | a quorum certificate piece | empty quorum certificate piece |

    Scenario Outline: The protocol refuses <operation> with 1 more than the most statements
      Given <operation> in a group channel
      And it has 1 more than the most statements
      When the author writes the body
      Then the protocol refuses the body: the <what> is too large

      Examples:
        | operation                  | what                     |
        | quorum evidence            | quorum evidence          |
        | a quorum certificate piece | quorum certificate piece |

  Rule: A quorum statement names a signer and entries of the suite of its channel

    Scenario: The protocol accepts a quorum statement
      Given a quorum statement in a group channel
      When the author writes the body
      Then the protocol accepts the body

    Scenario: The protocol accepts a quorum statement that acknowledges a candidate of the channel
      Given a quorum statement in a group channel
      And its acknowledged candidate is a message of the channel
      When the author writes the body
      Then the protocol accepts the body

    Scenario Outline: The protocol refuses a quorum statement whose <field> is <value>
      Given a quorum statement in a group channel
      And its <field> is <value>
      When the author writes the body
      Then the protocol refuses the body: "<reason>"

      Examples:
        | field                  | value                       | reason                              |
        | signer                 | the author of another suite | quorum signer uses another suite    |
        | contract               | a message of another suite  | quorum reference uses another suite |
        | electorate epoch       | a message of another suite  | quorum reference uses another suite |
        | preceding candidate    | a message of another suite  | quorum reference uses another suite |
        | acknowledged candidate | a message of another suite  | quorum reference uses another suite |

  Rule: A majority is more than half of the owners, two thirds is more than two thirds of them, and unanimity is each owner

    Scenario Outline: <threshold> of <owners> owners takes <required> owners
      Then <threshold> of <owners> owners takes <required> owners

      Examples:
        | threshold  | owners | required |
        | a majority | 1      | 1        |
        | a majority | 2      | 2        |
        | a majority | 3      | 2        |
        | a majority | 4      | 3        |
        | a majority | 5      | 3        |
        | two thirds | 1      | 1        |
        | two thirds | 2      | 2        |
        | two thirds | 3      | 3        |
        | two thirds | 4      | 3        |
        | two thirds | 6      | 5        |
        | two thirds | 7      | 5        |
        | two thirds | 9      | 7        |
        | unanimity  | 1      | 1        |
        | unanimity  | 4      | 4        |
