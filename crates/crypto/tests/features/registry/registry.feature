@registry
Feature: Suite registration

  Rule: Each suite has one stable identifier

    Scenario: A test suite needs explicit registration
      Then the default registry lists only the production suites in order
      When I register the test suite
      Then a duplicate registration fails and preserves the test suite

    Scenario Outline: Look up <suite>
      Given the <suite> suite
      Then suite <number> is named <name>

      Examples:
        | suite        | number | name                                                 |
        | classic      | 1      | Ed25519/X25519/ChaCha20-Poly1305/BLAKE3              |
        | post-quantum | 2      | ML-DSA-65/ML-KEM-768/ChaCha20-Poly1305/BLAKE3        |
        | hybrid       | 3      | ML-DSA-65+ECDSA-P-384/X-Wing/ChaCha20-Poly1305/BLAKE3 |
