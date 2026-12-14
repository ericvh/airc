@kem
Feature: Encapsulation for one recipient

  Rule: Only the recipient can recover the shared key

    Scenario Outline: Exchange a <suite> key
      Given the <suite> suite
      When a sender encapsulates a key for the recipient
      Then the recipient recovers the same key of the required length
      And another recipient derives a different key

      Examples:
        | suite        |
        | classic      |
        | post-quantum |
        | hybrid       |

  Rule: A low-order share is refused

    Scenario Outline: Refuse <point> for classic encapsulation
      Given the classic suite
      Then the <point> point is refused in the public key

      Examples:
        | point     |
        | zero      |
        | one       |
        | minus one |

    Scenario Outline: Refuse <point> for hybrid decapsulation
      Given the hybrid suite
      When a sender encapsulates a key for the recipient
      Then the <point> point is refused in the ciphertext

      Examples:
        | point     |
        | zero      |
        | one       |
        | minus one |
