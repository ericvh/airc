@signatures
Feature: Signing with retained keys

  Rule: The signer and verifier must agree on the key, suite and message

    Scenario Outline: Sign with the <suite> suite
      Given the <suite> suite
      When I sign a message with a kept key pair
      Then the signature verifies under the original public key
      And the signature is no longer than the suite's signature length
      And repeated signing and deriving the key give the same signature
      And the signature fails for another message
      And another key cannot verify or sign as the original pair
      And a foreign public key tag gives a suite mismatch

      Examples:
        | suite        |
        | classic      |
        | post-quantum |
        | hybrid       |
