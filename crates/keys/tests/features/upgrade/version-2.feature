@upgrade
Feature: Peer authentication for version 2 identities

  Rule: Opening adds a stable key under the same protection

    Scenario Outline: Open <suite> keys in <mode> storage
      Given a version 2 <suite> identity in <mode> storage
      Then public inspection finds no peer authentication key
      And the original key file is unchanged
      When I open the keys
      Then the current file has a private original backup
      And storage is <mode>
      And the opened keys match the original identity
      And reopening preserves all four keys and the file

      Examples:
        | suite        | mode        |
        | classic      | clear       |
        | classic      | sealed      |
        | classic      | credentials |
        | post-quantum | clear       |
        | post-quantum | sealed      |
        | post-quantum | credentials |
        | hybrid       | clear       |
        | hybrid       | sealed      |
        | hybrid       | credentials |

    Scenario: An explicit upgrade handles clear storage
      Given a version 2 classic identity in clear storage
      When I request an upgrade
      Then the current file has a private original backup
      And storage is clear
      When I open the keys
      Then the opened keys match the original identity
      And reopening preserves all four keys and the file

    Scenario: A sealed document waits for its passphrase
      Given a version 2 classic identity in sealed storage
      When I request an upgrade
      Then the upgrade succeeds
      And missing and incorrect passphrases are refused
      And the original key file is unchanged
      And there is no upgrade backup

    Scenario Outline: Opening replaces the old <suite> credential
      Given a version 2 <suite> identity in credentials storage
      When I open the keys
      Then the new credential replaces the old one after directory sync

      Examples:
        | suite        |
        | classic      |
        | post-quantum |
        | hybrid       |
