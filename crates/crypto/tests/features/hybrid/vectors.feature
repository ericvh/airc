@vectors
Feature: Hybrid interoperability

  Rule: Encapsulation agrees with published records

    Scenario Outline: Verify the <source> vectors
      Then all <count> <source> X-Wing records match

      Examples:
        | source | count |
        | CFRG   | 10    |
        | CIRCL  | 1     |

    Scenario: Refuse invalid encapsulation inputs
      Then X-Wing rejects invalid keys and insufficient entropy

  Rule: Each signature component authenticates the message

    Scenario: Check the published composite signature
      Given the RFC 10073 composite signing example
      Then the published and fresh signatures verify

    Scenario Outline: Refuse a changed <part>
      Given the RFC 10073 composite signing example
      When I change the composite <part>
      Then composite verification reports <error>

      Examples:
        | part             | error             |
        | first component  | invalid signature |
        | second component | invalid signature |
        | message          | invalid signature |
        | suite            | suite mismatch    |
        | length           | invalid signature |
        | component count  | invalid signature |
        | public point     | invalid key       |
