@rotation
Feature: Rotation of the peer authentication key

  Rule: Rotation preserves the other keys and storage

    Scenario Outline: Rotate a <suite> identity in each storage mode
      Given a <suite> identity in clear
      When I rotate the peer authentication key
      Then the peer authentication key changed
      And storage is clear
      And reopening preserves all four keys and the file
      When I seal the keys
      And I rotate the peer authentication key
      Then the peer authentication key changed
      And storage is sealed
      And reopening preserves all four keys and the file
      And rotation without a passphrase is locked
      When I move the keys to the credential store
      And I rotate the peer authentication key
      Then the peer authentication key changed
      And storage is credentials
      And the new credential replaces the old one after directory sync
      And reopening preserves all four keys and the file

      Examples:
        | suite        |
        | classic      |
        | post-quantum |
        | hybrid       |
