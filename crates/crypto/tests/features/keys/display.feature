@display
Feature: Public key display

  Rule: The suite prefix precedes all bytes

    Scenario Outline: Print <length> bytes
      Given the hybrid suite
      Then a <length> byte public key displays two lowercase hex digits per byte after the suite

      Examples:
        | length |
        | 0      |
        | 1      |
        | 32     |
        | 63     |
        | 64     |
        | 65     |
        | 2049   |
