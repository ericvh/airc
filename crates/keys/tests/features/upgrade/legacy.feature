@legacy
Feature: Reading historical key files

  Rule: Inspection leaves the original for the first upgrade

    Scenario: An upgrade keeps one private copy
      Given a legacy identity
      Then public inspection finds no peer authentication key
      And the original key file is unchanged
      And there is no upgrade backup
      When I request an upgrade
      Then the current file has a private original backup
      When I open the keys
      Then the opened keys match the original identity
      And reopening preserves all four keys and the file

    Scenario: An interrupted upgrade left the same original
      Given a legacy identity
      And an identical private backup exists
      When I request an upgrade
      Then the current file has a private original backup
      When I open the keys
      Then the opened keys match the original identity

  Rule: All readers preserve an unsupported document

    Scenario Outline: Reject <problem>
      Given a key file with <problem>
      When I inspect the public keys
      Then the failure is <error>
      And the original key file is unchanged
      When I open the keys
      Then the failure is <error>
      And the original key file is unchanged
      When I request an upgrade
      Then the failure is <error>
      And the original key file is unchanged
      And there is no upgrade backup

      Examples:
        | problem              | error          |
        | null version         | malformed      |
        | explicit version one | malformed      |
        | short secrets        | malformed      |
        | future version       | future version |
