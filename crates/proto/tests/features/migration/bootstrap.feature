@migration @migration_bootstrap
Feature: Migration bootstrap

  The original anchors of a group are the owner of its creator and its
  original observers. They approve the first migration policy. Bootstrap
  evidence carries the policy and the approval of each anchor. A replica
  knows the anchors and the key that signs for each of them.

  Background:
    Given Alice, Bob, Charlie and Eve are the original anchors of a group
    And each anchor approves the first migration policy

  Rule: Every original anchor approves the policy

    Scenario: Unanimous approval gives the policy ID to pin
      When a replica verifies the bootstrap evidence
      Then the replica gets the ID of the approved policy

    Scenario: The evidence does not verify without one of the approvals
      When a replica verifies the bootstrap evidence without the approval of Alice
      Then the migration check refuses: "migration bootstrap requires every original anchor"

    Scenario: The evidence does not repeat an approval
      When the owners assemble the bootstrap evidence with two approvals of Alice
      Then the migration check refuses: "duplicate or unsorted migration bootstrap anchors"

  Rule: An approval is for one source, one policy and one anchor

    Scenario Outline: Approvals do not verify for <change>
      When a replica verifies the approvals for <change>
      Then the migration check refuses: "invalid signature"

      Examples:
        | change                                  |
        | a policy of another source              |
        | a policy with another threshold         |
        | anchors with the signing keys exchanged |

  Rule: A replica reads a limited number of voters and approvals in one order

    Scenario Outline: A file that claims too many <items>
      When a replica reads bootstrap evidence that claims 1 more than the most <items>
      Then the migration check refuses: the migration bootstrap <items> are too large

      Examples:
        | items     |
        | owners    |
        | approvals |

    Scenario Outline: A file with <change>
      When a replica reads bootstrap evidence with <change>
      Then the migration check refuses: "<reason>"

      Examples:
        | change                      | reason                                 |
        | its voters in reverse order | duplicate or unsorted migration owners |
        | a repeated owner            | duplicate or unsorted migration owners |
        | a repeated voting key       | duplicate migration authority          |
