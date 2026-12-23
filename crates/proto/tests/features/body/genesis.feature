Feature: Stateless rules of a genesis
  The genesis is entry 0 of the creator of a group channel. The author
  of a scenario is the creator. Identities 1 to 4 are in ascending order.
  A scenario names a limit and does not state its value.
  The protocol refuses a body when the author cannot write it and a reader
  cannot open an entry that holds it, both for the reason that the
  scenario states.

  Rule: The creator and the observers have KEM keys of the suite of the channel

    Scenario Outline: The protocol refuses a genesis whose <field> is a KEM key of another suite
      Given a genesis in a group channel
      And its observers are identity 1
      And its <field> is a KEM key of another suite
      When the author writes the body
      Then the protocol refuses the body: "creator and observers must use the channel suite and be distinct"

      Examples:
        | field            |
        | creator KEM key  |
        | observer KEM key |

  Rule: The observers are identities of the suite of the channel, in ascending order, each one time, without the creator

    Scenario Outline: The protocol accepts a genesis whose observers are <observers>
      Given a genesis in a group channel
      And its observers are <observers>
      When the author writes the body
      Then the protocol accepts the body

      Examples:
        | observers              |
        | none                   |
        | identity 1             |
        | identity 1, identity 2 |

    Scenario Outline: The protocol refuses a genesis whose observers are <observers>
      Given a genesis in a group channel
      And its observers are <observers>
      When the author writes the body
      Then the protocol refuses the body: "<reason>"

      Examples:
        | observers                   | reason                                                           |
        | identity 2, identity 1      | observers are not strictly ascending                             |
        | identity 1, identity 1      | observers are not strictly ascending                             |
        | identity 1 of another suite | creator and observers must use the channel suite and be distinct |
        | the author                  | creator and observers must use the channel suite and be distinct |

  Rule: A channel sets a sub-delegation lifetime from the shortest to the longest lifetime, and the default lifetime is one of them

    Scenario Outline: The protocol accepts a genesis whose sub-delegation lifetime is <lifetime>
      Given a genesis in a group channel
      And its sub-delegation lifetime is <lifetime>
      When the author writes the body
      Then the protocol accepts the body

      Examples:
        | lifetime     |
        | the default  |
        | the shortest |
        | the longest  |

    Scenario Outline: The protocol refuses a genesis whose sub-delegation lifetime is <lifetime>
      Given a genesis in a group channel
      And its sub-delegation lifetime is <lifetime>
      When the author writes the body
      Then the protocol refuses the body: "sub-identity limits out of range"

      Examples:
        | lifetime         |
        | the shortest - 1 |
        | the longest + 1  |

  Rule: A channel allows from no sub-identities to the largest number for each member, and the default number is one of them

    Scenario Outline: The protocol accepts a genesis with <number> sub-identities
      Given a genesis in a group channel
      And it has <number> sub-identities
      When the author writes the body
      Then the protocol accepts the body

      Examples:
        | number                |
        | 0                     |
        | the default number of |
        | the most              |

    Scenario: The protocol refuses a genesis with 1 more than the most sub-identities
      Given a genesis in a group channel
      And it has 1 more than the most sub-identities
      When the author writes the body
      Then the protocol refuses the body: "sub-identity limits out of range"

  Rule: A channel has no more observers than the largest number of observers

    Scenario: The protocol accepts a genesis with the most observers
      Given a genesis in a group channel
      And it has the most observers
      When the author writes the body
      Then the protocol accepts the body

    Scenario: The protocol refuses a genesis with 1 more than the most observers
      Given a genesis in a group channel
      And it has 1 more than the most observers
      When the author writes the body
      Then the protocol refuses the body: the observers are too large

  Rule: The name of a channel has from one byte to the largest name size

    Scenario Outline: The protocol accepts a genesis whose name has <size> bytes
      Given a genesis in a group channel
      And its name has <size> bytes
      When the author writes the body
      Then the protocol accepts the body

      Examples:
        | size     |
        | 1        |
        | the most |

    Scenario: The protocol refuses a genesis without a name
      Given a genesis in a group channel
      And its name is ""
      When the author writes the body
      Then the protocol refuses the body: "empty name"

    Scenario: The protocol refuses a genesis whose name has 1 more than the most bytes
      Given a genesis in a group channel
      And its name has 1 more than the most bytes
      When the author writes the body
      Then the protocol refuses the body: the channel name is too large

  Rule: The first epoch goes to the creator and to every observer, and to no other identity

    Scenario: The protocol accepts a genesis whose first epoch goes to the creator and the observer
      Given a genesis in a group channel
      And its observers are identity 1
      And its first epoch recipients are the author, identity 1
      When the author writes the body
      Then the protocol accepts the body

    Scenario Outline: The protocol refuses a genesis with the observer identity 1 whose first epoch goes to <recipients>
      Given a genesis in a group channel
      And its observers are identity 1
      And its first epoch recipients are <recipients>
      When the author writes the body
      Then the protocol refuses the body: "first epoch must be wrapped to the creator and every observer"

      Examples:
        | recipients                         |
        | the author                         |
        | identity 1                         |
        | the author, identity 2             |
        | the author, identity 1, identity 2 |
