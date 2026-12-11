@admission
Feature: Offline admission signatures

  Rae uses the command line to sign a challenge for Rae's public contact.
  Noor uses the command line to verify the signature with public data.

  Rule: The CLI can sign and verify a fresh challenge offline

    Scenario Outline: A version <version> signature for a <suite> identity verifies in <format> mode
      Given Rae has a fresh version <version> challenge for Rae's <suite> contact
      When Rae signs the challenge in <format> mode
      And Noor verifies the signature in <format> mode
      Then the CLI reports a verified signature in <format> mode

      Examples:
        | version | suite        | format |
        | 2       | classic      | JSON   |
        | 2       | post-quantum | JSON   |
        | 2       | hybrid       | JSON   |
        | 2       | classic      | plain  |
        | 2       | classic      | text   |
        | 1       | classic      | JSON   |

  Rule: A signature binds the exact admission context until the challenge expires

    Scenario Outline: A change to the <field> invalidates the signature
      Given Rae has a fresh version 2 challenge for Rae's classic contact
      And Rae has signed the challenge
      When Noor verifies the signature with a different <field>
      Then the CLI refuses verification with "admission signature did not verify"

      Examples:
        | field                |
        | GitLab instance path |
        | forge project        |
        | intake project       |
        | issue                |
        | requester            |
        | channel              |
        | contact token        |
        | role                 |
        | expiry               |
        | nonce                |

    Scenario: The CLI refuses a signature for an expired challenge
      Given Rae has a fresh version 2 challenge for Rae's classic contact
      And Rae has signed the challenge
      When Noor verifies the signature with an expired challenge
      Then the CLI refuses verification with "admission challenge outside its validity period"

  Rule: The CLI requires the selected identity to match the contact

    Scenario: A different identity cannot sign the challenge
      Given Rae has a fresh version 2 challenge for Rae's classic contact
      When Kai tries to sign Rae's challenge
      Then the CLI refuses signing with "admission contact differs from this identity"
