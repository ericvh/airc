@symmetric
Feature: Encryption and hashing

  Rule: Encryption authenticates the message and its associated data

    Scenario Outline: Protect a <suite> message
      Given the <suite> suite
      When I seal plaintext with associated data
      Then opening restores the plaintext
      And changing the associated data prevents opening
      And changing the ciphertext prevents opening

      Examples:
        | suite        |
        | classic      |
        | post-quantum |
        | hybrid       |

  Rule: A digest covers concatenated bytes

    Scenario Outline: Hash chunks with the <suite> suite
      Given the <suite> suite
      Then the digest depends on the bytes and ignores chunk boundaries

      Examples:
        | suite        |
        | classic      |
        | post-quantum |
        | hybrid       |
