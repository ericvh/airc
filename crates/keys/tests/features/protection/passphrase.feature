@protection
Feature: Sealed keys

  Rule: Only the passphrase opens the original identity

    Scenario Outline: Seal a <suite> identity
      Given a <suite> identity in clear
      Then storage is clear
      And the original identity cannot be overwritten
      When I seal the keys
      Then storage is sealed
      And missing and incorrect passphrases are refused
      When I open the keys
      Then the opened keys match the original identity

      Examples:
        | suite        |
        | classic      |
        | post-quantum |
        | hybrid       |

    Scenario: Excessive memory cost is refused
      Given a classic identity in clear
      And the keys are sealed
      When I set the requested memory cost above the limit
      And I open the keys
      Then the failure is malformed

    Scenario: Another public identity cannot replace the original
      Given a classic identity in clear
      And the keys are sealed
      When I replace the public identity
      And I open the keys
      Then the failure is wrong passphrase
