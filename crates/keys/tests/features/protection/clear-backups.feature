@backups
Feature: Protecting upgraded identities

  Rule: Protection removes only clear backups

    Scenario Outline: Move <source> to credential storage
      Given <source>
      When I request an upgrade
      Then the current file has a private original backup
      When I move the keys to the credential store
      Then only the clear backup was reported removed
      And there is no upgrade backup
      And storage is credentials
      When I open the keys
      Then the opened keys match the original identity

      Examples:
        | source                                             |
        | a legacy identity                                  |
        | a version 2 classic identity in clear storage      |
        | a version 2 post-quantum identity in clear storage |
        | a version 2 hybrid identity in clear storage       |

    Scenario: Protect a legacy identity directly
      Given a legacy identity
      When I protect the keys with a new passphrase
      Then only the clear backup was reported removed
      And there is no upgrade backup
      And storage is sealed
      And missing and incorrect passphrases are refused
      When I open the keys
      Then the opened keys match the original identity

    Scenario: A clear backup remains until protection
      Given a version 2 classic identity in clear storage
      When I request an upgrade
      Then the current file has a private original backup
      When I leave the keys in clear
      Then no backup was reported removed
      And the current file has a private original backup
      When I protect the keys with a new passphrase
      Then only the clear backup was reported removed
      And there is no upgrade backup
      And storage is sealed

    Scenario: Changing the passphrase keeps a sealed backup
      Given a version 2 classic identity in sealed storage
      When I open the keys
      Then the current file has a private original backup
      When I protect the keys with a new passphrase
      Then no backup was reported removed
      And the current file has a private original backup
      And storage is sealed
