@migration @migration_rosters
Feature: Migration rosters

  A roster gives each owner one seat in the successor channel. A seat has a
  standing: creator, observer, member or party. The terms of a group roster
  set the name and the limits of the successor. The commitment is the hash of
  the roster file, and the migration proposal carries it.

  Rule: A group roster determines its successor

    Background:
      Given the owners draft a post-quantum group roster with Alice as creator, Bob as observer and Charlie as writer

    Scenario: The seats and the terms give the genesis
      Then the successor is the group that the genesis of the roster starts
      And the genesis has the creator Alice, the one observer Bob and no delegations

    Scenario: The roster finds the seat of an owner
      Then the seats are in owner order
      And the seat of Charlie is the drafted seat

    Scenario: The order in which a caller lists the seats has no effect
      When the owners draft the roster with the seats in reverse order
      Then the two rosters are equal

    Scenario: The commitment covers the roster file
      Then the commitment is the post-quantum hash of the file under "airc/channel-migration-roster/v1"

    Scenario: Another name gives another successor
      When the owners draft the roster with another name
      Then the two rosters have different successors

    Scenario: Another role gives another commitment
      When the owners draft the roster with Charlie as admin
      Then the two commitments are different

    Scenario Outline: A replica refuses a file with <change>
      When a replica reads the roster with <change>
      Then the migration check refuses: "<reason>"

      Examples:
        | change                     | reason                                        |
        | its seats in reverse order | duplicate or unsorted migration roster owners |
        | another successor          | successor ID does not follow from the roster  |

  Rule: A group roster has one creator and different keys of one suite

    Scenario Outline: A roster with <seats>
      When the owners draft a post-quantum group roster with <seats>
      Then the migration check refuses: "<reason>"

      Examples:
        | seats                                         | reason                                               |
        | no seats                                      | a group successor roster needs one creator           |
        | Alice as writer                               | a group successor roster needs one creator           |
        | Alice as creator and Bob as creator           | a group successor roster needs one creator           |
        | Alice as creator and Bob as classic writer    | migration roster key uses another suite              |
        | Alice as creator and Bob as writer like Alice | migration roster repeats an identity                 |
        | Alice as creator and Bob as party             | migration roster standing does not fit the successor |

    Scenario: The terms must be valid for a group
      When the owners draft a group roster with a sub-identity lifetime of 0
      Then the migration check refuses: "sub-identity limits out of range"

  Rule: A direct roster seats the two parties

    Scenario: The keys of the parties give the successor
      When the owners draft a classic direct roster with Alice as party and Bob as party
      Then the successor is the direct channel of Alice and Bob
      And the roster has no genesis

    Scenario Outline: A direct roster with <seats>
      When the owners draft a classic direct roster with <seats>
      Then the migration check refuses: "<reason>"

      Examples:
        | seats                             | reason                                               |
        | Alice as party                    | a direct successor roster needs two seats            |
        | Alice as party and Bob as creator | migration roster standing does not fit the successor |
