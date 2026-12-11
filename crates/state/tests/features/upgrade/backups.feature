@state_backup
Feature: Backups for state file upgrades

  Background:
    Given a state file of version 1

  Rule: An upgrade keeps a private backup of the original bytes

    Scenario: The backup path is vacant
      When the operator upgrades the state file
      Then the state file contains the upgraded bytes
      And a private backup of version 1 contains the original bytes

    @interrupted_upgrade
    Scenario: An earlier attempt left a private copy of the original
      Given the backup path holds a private copy of the original
      When the operator upgrades the state file
      Then the state file contains the upgraded bytes
      And the existing backup stays unchanged

  Rule: An occupied backup path prevents the upgrade unless it holds a private copy of the original

    Scenario Outline: The backup path holds <entry>
      Given the backup path holds <entry>
      When the operator upgrades the state file
      Then the upgrade is refused because the backup path is in use
      And the state file still contains the original bytes
      And the existing backup stays unchanged

      Examples:
        | entry                                            |
        | a private copy with different bytes              |
        | a directory                                      |

      @unix
      Examples:
        | entry                                            |
        | a copy of the original that the group can read   |
        | a symbolic link to a private copy of the original |
