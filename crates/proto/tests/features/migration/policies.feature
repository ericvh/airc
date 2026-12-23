@migration @migration_policies
Feature: Migration policies

  A migration policy lists the voters of a source channel. Each voter is an
  owner with one voting key. The threshold is the number of votes that a
  certificate needs. The fault bound is the largest number of dishonest
  voters that the policy permits.

  Rule: Any two quorums share more voters than the fault bound

    Scenario Outline: A <kind> policy of <voters> voters with threshold <threshold> and fault bound <faults>
      When <voters> owners propose a <kind> policy with threshold <threshold> and fault bound <faults>
      Then <result>

      Examples:
        | kind   | voters | threshold | faults | result                                                          |
        | group  | 4      | 3         | 1      | the migration check succeeds                                    |
        | group  | 4      | 4         | 1      | the migration check succeeds                                    |
        | group  | 4      | 2         | 1      | the migration check refuses: "invalid channel migration quorum" |
        | group  | 4      | 3         | 2      | the migration check refuses: "invalid channel migration quorum" |
        | group  | 4      | 5         | 1      | the migration check refuses: "invalid channel migration quorum" |
        | direct | 2      | 2         | 1      | the migration check succeeds                                    |
        | direct | 2      | 1         | 0      | the migration check refuses: "invalid channel migration quorum" |
        | direct | 3      | 3         | 0      | the migration check refuses: "invalid channel migration quorum" |

  Rule: Each voter is a different owner with a different voting key

    Scenario Outline: A policy does not repeat <item>
      When 4 owners propose a group policy that repeats <item>
      Then the migration check refuses: "<reason>"

      Examples:
        | item         | reason                                 |
        | an owner     | duplicate or unsorted migration owners |
        | a voting key | duplicate migration authority          |
